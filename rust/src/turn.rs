//! Writes down one turn of an agent as it happens. Both agents report to this in the same words,
//! and it turns those into the events and records that the original stores.

use crate::App;
use crate::db::Failure;
use crate::events::{self, Event, record, records, text};
use crate::streaming::Paragraphs;
use crate::time::{self, part};
use rusqlite::Transaction;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Instant;

/// Changes some fields of a stored record. A name that starts with `-` removes the field.
pub struct Patch {
    pub kind: &'static str,
    pub table: &'static str,
    pub id: String,
    pub fields: Value,
}

pub enum Write {
    Event(Event),
    Patch(Patch),
}

/// Who a turn belongs to. Every event carries some of it.
#[derive(Clone, Debug)]
pub struct Scope {
    pub thread: String,
    pub run: String,
    pub attempt: String,
    pub root: String,
    pub provider_thread: String,
    pub session: String,
    pub driver: &'static str,
    pub instance: String,
}

pub fn merge(target: &mut Value, fields: &Value) {
    let (Some(target), Some(fields)) = (target.as_object_mut(), fields.as_object()) else {
        return;
    };
    for (name, value) in fields {
        match name.strip_prefix('-') {
            Some(name) => {
                target.shift_remove(name);
            }
            None => {
                target.insert(name.clone(), value.clone());
            }
        }
    }
}

impl Scope {
    /// An event of this run. `node` is the step it is about; `None` means the run's own step.
    pub fn event(&self, kind: &'static str, node: Option<&str>, payload: Value) -> Event {
        let of_provider = !matches!(
            kind,
            "run.updated" | "run-attempt.updated" | "node.updated" | "turn-item.updated"
        ) || node.is_some();
        Event {
            run: Some(self.run.clone()),
            node: Some(node.unwrap_or(&self.root).to_owned()),
            driver: of_provider.then(|| self.driver.to_owned()),
            instance: Some(self.instance.clone()),
            ..Event::new(kind, &self.thread, payload)
        }
    }

    /// An event that a command makes, which names no agent.
    pub fn run_only(&self, kind: &'static str, payload: Value) -> Event {
        Event {
            driver: None,
            ..self.event(kind, None, payload)
        }
    }

    /// An event of the account's program rather than of one run.
    pub fn session_event(&self, kind: &'static str, payload: Value) -> Event {
        Event {
            driver: Some(self.driver.to_owned()),
            instance: Some(self.instance.clone()),
            ..Event::new(kind, &self.thread, payload)
        }
    }

    pub fn patch(&self, kind: &'static str, id: &str, fields: Value) -> Write {
        Write::Patch(Patch {
            kind,
            table: match kind {
                "run.updated" => "runs",
                "run-attempt.updated" => "run_attempts",
                "node.updated" => "nodes",
                "provider-session.updated" => "provider_sessions",
                "provider-thread.updated" => "provider_threads",
                "provider-turn.updated" => "provider_turns",
                "runtime-request.updated" => "runtime_requests",
                "message.updated" => "messages",
                "plan.updated" => "plans",
                _ => "turn_items",
            },
            id: id.to_owned(),
            fields,
        })
    }

    pub fn resolve(
        &self,
        transaction: &Transaction,
        writes: Vec<Write>,
    ) -> Result<Vec<Event>, Failure> {
        let mut out: Vec<Event> = Vec::with_capacity(writes.len());
        for write in writes {
            match write {
                Write::Event(event) => out.push(event),
                Write::Patch(patch) => {
                    let (kind, id) = (patch.kind, &patch.id);
                    // An earlier change of the same record in this group is newer than the table.
                    let earlier = out
                        .iter()
                        .rev()
                        .find(|event| {
                            event.kind.split('.').next() == kind.split('.').next()
                                && event.payload["id"] == **id
                        })
                        .map(|event| event.payload.clone());
                    let Some(mut payload) = (match earlier {
                        Some(payload) => Some(payload),
                        None => record(transaction, patch.table, id)?,
                    }) else {
                        continue;
                    };
                    merge(&mut payload, &patch.fields);
                    let session =
                        matches!(kind, "provider-session.updated" | "provider-thread.updated");
                    let node = match kind {
                        "node.updated" if *id != self.root => Some(id.clone()),
                        "node.updated" | "run.updated" | "run-attempt.updated" => None,
                        "provider-turn.updated" => Some(self.root.clone()),
                        _ => payload["nodeId"].as_str().map(str::to_owned),
                    };
                    out.push(if session {
                        self.session_event(kind, payload)
                    } else {
                        self.event(kind, node.as_deref(), payload)
                    });
                }
            }
        }
        Ok(out)
    }
}

/// A step or message that is not finished.
struct Open {
    item: Value,
    /// Its node's kind, or `None` when it belongs to the run's own step.
    node: Option<&'static str>,
    node_stored: bool,
    stream: Option<Paragraphs>,
}

pub struct Turn {
    app: App,
    pub scope: Scope,
    /// The id of the agent's turn, once it has begun.
    pub id: String,
    pub started_at: String,
    /// Not finished yet, by the agent's own id, in the order they came.
    open: Vec<(String, Open)>,
    /// Requests that wait for the person: our id by the agent's.
    pub waiting: HashMap<String, String>,
    pending: Vec<Write>,
    last_plan: Option<(String, Value)>,
    pub finished: bool,
}

#[derive(Default)]
pub struct Outcome {
    /// `completed`, `failed` or `interrupted`.
    pub status: &'static str,
    /// For a failed turn: `class`, `code`, `message` and perhaps `resetAt`.
    pub failure: Option<Value>,
    /// Fields for the agent's turn, such as its use of tokens.
    pub turn: Value,
}

/// Images cannot hide in a long answer: a tool's output is stored up to this size.
const MAX_OUTPUT: usize = 512 * 1024;

pub fn clip(text: &str) -> String {
    if text.len() <= MAX_OUTPUT {
        return text.to_owned();
    }
    let mut start = text.len() - MAX_OUTPUT;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    format!("[earlier output removed]\n{}", &text[start..])
}

impl Turn {
    pub fn new(app: App, scope: Scope) -> Self {
        Turn {
            app,
            scope,
            id: String::new(),
            started_at: time::now(),
            open: Vec::new(),
            waiting: HashMap::new(),
            pending: Vec::new(),
            last_plan: None,
            finished: false,
        }
    }

    pub fn push(&mut self, write: Write) {
        self.pending.push(write);
    }

    pub fn patch(&mut self, kind: &'static str, id: &str, fields: Value) {
        let write = self.scope.patch(kind, id, fields);
        self.pending.push(write);
    }

    /// Stores what was reported since the last time, in one transaction.
    pub async fn commit(&mut self) -> Result<(), Failure> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let (scope, writes) = (self.scope.clone(), std::mem::take(&mut self.pending));
        self.app
            .db
            .write(move |transaction| {
                let events = scope.resolve(transaction, writes)?;
                events::store(transaction, None, events)?;
                Ok(())
            })
            .await
    }

    fn native(&self, id: &str, strength: &str) -> Value {
        json!({ "driver": self.scope.driver, "nativeId": id, "strength": strength })
    }

    fn local(&self, what: &str, native: &str) -> String {
        format!(
            "{what}:provider:{}:native-item:{}",
            self.scope.driver,
            part(native)
        )
    }

    /// The agent's turn began. `native` is its id for it.
    pub fn begin(&mut self, native: &str, strength: &str, ordinal: i64, model: Option<&str>) {
        self.id = format!(
            "provider-turn:provider:{}:native-turn:{}",
            self.scope.driver,
            part(native)
        );
        self.started_at = time::now();
        let mut payload = json!({
            "id": self.id,
            "providerThreadId": self.scope.provider_thread,
            "nodeId": self.scope.root,
            "runAttemptId": self.scope.attempt,
            "nativeTurnRef": self.native(native, strength),
            "ordinal": ordinal,
            "status": "running",
            "startedAt": self.started_at,
            "completedAt": null,
        });
        if let Some(model) = model {
            payload["model"] = model.into();
        }
        let root = self.scope.root.clone();
        let event = self
            .scope
            .event("provider-turn.updated", Some(&root), payload);
        self.push(Write::Event(event));
    }

    fn node(&self, id: &str, kind: &str, native: &Value, status: &str, started: &Value) -> Value {
        json!({
            "id": id,
            "threadId": self.scope.thread,
            "runId": self.scope.run,
            "parentNodeId": self.scope.root,
            "rootNodeId": self.scope.root,
            "kind": kind,
            "status": status,
            "countsForRun": false,
            "providerThreadId": self.scope.provider_thread,
            "providerTurnId": self.id,
            "nativeItemRef": native,
            "runtimeRequestId": null,
            "checkpointScopeId": null,
            "startedAt": started,
            "completedAt": if status == "running" || status == "waiting" { Value::Null } else { time::now().into() },
        })
    }

    fn item(&self, id: String, node: &str, native: Value, kind: &str, fields: Value) -> Value {
        let now = time::now();
        let mut item = json!({
            "id": id,
            "threadId": self.scope.thread,
            "runId": self.scope.run,
            "nodeId": node,
            "providerThreadId": self.scope.provider_thread,
            "providerTurnId": self.id,
            "nativeItemRef": native,
            "parentItemId": null,
            "ordinal": 0,
            "status": "running",
            "title": null,
            "startedAt": now,
            "completedAt": null,
            "updatedAt": now,
            "type": kind,
        });
        merge(&mut item, &fields);
        item
    }

    fn send_item(&mut self, item: Value) {
        let node = text(&item, "nodeId").to_owned();
        let event = self.scope.event("turn-item.updated", Some(&node), item);
        self.push(Write::Event(event));
    }

    fn send_node(&mut self, node: Value) {
        let id = text(&node, "id").to_owned();
        let event = self.scope.event("node.updated", Some(&id), node);
        self.push(Write::Event(event));
    }

    fn position(&self, native: &str) -> Option<usize> {
        self.open.iter().position(|(id, _)| id == native)
    }

    pub fn is_open(&self, native: &str) -> bool {
        self.position(native).is_some()
    }

    /// Text that arrives in pieces, whole so far. `kind` is `assistant_message` or `reasoning`.
    /// Nothing is stored until a paragraph is complete.
    pub fn text(&mut self, native: &str, shown: &str, kind: &'static str, extra: Value, all: &str) {
        let index = match self.position(native) {
            Some(index) => index,
            None => {
                // Codex keeps a step for its thoughts, Claude does not.
                let own_node = kind == "assistant_message" || self.scope.driver == "codex";
                let node = if own_node {
                    self.local("node", native)
                } else {
                    self.scope.root.clone()
                };
                let mut fields = json!({ "text": "", "streaming": true });
                if kind == "assistant_message" {
                    fields["messageId"] = self.local("message", native).into();
                }
                merge(&mut fields, &extra);
                let item = self.item(
                    self.local("turn-item", native),
                    &node,
                    self.native(shown, "strong"),
                    kind,
                    fields,
                );
                self.open.push((
                    native.to_owned(),
                    Open {
                        item,
                        node: own_node.then_some(if kind == "reasoning" {
                            "reasoning"
                        } else {
                            "assistant_message"
                        }),
                        node_stored: false,
                        stream: Some(Paragraphs::default()),
                    },
                ));
                let place = Event {
                    run: Some(self.scope.run.clone()),
                    ..Event::new(
                        events::PLACE,
                        &self.scope.thread,
                        self.open[self.open.len() - 1].1.item.clone(),
                    )
                };
                self.push(Write::Event(place));
                self.open.len() - 1
            }
        };
        let ready = self.open[index]
            .1
            .stream
            .as_mut()
            .and_then(|stream| stream.advance(all, Instant::now()));
        if let Some(ready) = ready {
            self.show(index, &ready);
        }
    }

    fn show(&mut self, index: usize, ready: &str) {
        let open = &mut self.open[index].1;
        open.item["text"] = ready.into();
        open.item["updatedAt"] = time::now().into();
        let item = open.item.clone();
        if item["type"] == "assistant_message" && self.scope.driver != "codex" {
            let message = self.message(&item, true);
            self.push(message);
        }
        self.send_item(item);
    }

    /// When text that was held back should be shown even though its paragraph is not complete.
    pub fn next_flush(&self) -> Option<Instant> {
        self.open
            .iter()
            .filter_map(|(_, open)| open.stream.as_ref()?.due())
            .min()
    }

    pub fn flush(&mut self) {
        let now = Instant::now();
        for index in 0..self.open.len() {
            let stream = self.open[index].1.stream.as_mut();
            if let Some(ready) = stream.and_then(|stream| stream.flush(now)) {
                self.show(index, &ready);
            }
        }
    }

    fn message(&self, item: &Value, streaming: bool) -> Write {
        let node = text(item, "nodeId");
        Write::Event(self.scope.event(
            "message.updated",
            Some(node),
            json!({
                "createdBy": "agent",
                "creationSource": "provider",
                "id": item["messageId"],
                "threadId": self.scope.thread,
                "runId": self.scope.run,
                "nodeId": node,
                "role": "assistant",
                "text": item["text"],
                "attachments": [],
                "streaming": streaming,
                "createdAt": item["startedAt"],
                "updatedAt": item["updatedAt"],
            }),
        ))
    }

    /// The text is complete, or cut off when `status` is `interrupted`.
    pub fn text_done(&mut self, native: &str, status: &str, all: Option<&str>) {
        let Some(index) = self.position(native) else {
            return;
        };
        let mut open = self.open.remove(index).1;
        let now = time::now();
        let whole = all.map_or_else(
            || {
                open.stream
                    .as_ref()
                    .map(|stream| stream.all().to_owned())
                    .unwrap_or_default()
            },
            str::to_owned,
        );
        // An empty message is not worth a row, and the original writes none either.
        if whole.is_empty() {
            return;
        }
        merge(
            &mut open.item,
            &json!({ "text": whole, "streaming": false, "status": status, "completedAt": now, "updatedAt": now }),
        );
        if let Some(kind) = open.node {
            let id = text(&open.item, "nodeId").to_owned();
            let node = self.node(
                &id,
                kind,
                &open.item["nativeItemRef"],
                status,
                &open.item["startedAt"],
            );
            self.send_node(node);
        }
        if open.item["type"] == "assistant_message" {
            let message = self.message(&open.item, false);
            self.push(message);
        }
        self.send_item(open.item);
    }

    /// A tool starts, or more is known about one that runs.
    pub fn tool(&mut self, native: &str, kind: &str, fields: Value) {
        if let Some(index) = self.position(native) {
            let open = &mut self.open[index].1;
            let before = open.item.clone();
            merge(&mut open.item, &fields);
            if before != open.item {
                open.item["updatedAt"] = time::now().into();
                let item = open.item.clone();
                self.send_item(item);
            }
            return;
        }
        let node = self.local("node", native);
        let reference = self.native(native, "strong");
        let item = self.item(
            self.local("turn-item", native),
            &node,
            reference.clone(),
            kind,
            fields,
        );
        let step = self.node(
            &node,
            "tool_call",
            &reference,
            "running",
            &item["startedAt"],
        );
        self.send_node(step);
        self.send_item(item.clone());
        self.open.push((
            native.to_owned(),
            Open {
                item,
                node: Some("tool_call"),
                node_stored: true,
                stream: None,
            },
        ));
    }

    /// Our id of a step, by the agent's.
    pub fn item_id(&self, native: &str) -> String {
        self.local("turn-item", native)
    }

    /// The open tool's record, to build on.
    pub fn tool_item(&self, native: &str) -> Option<&Value> {
        Some(&self.open[self.position(native)?].1.item)
    }

    pub fn tool_done(&mut self, native: &str, status: &str, fields: Value) {
        let Some(index) = self.position(native) else {
            return;
        };
        let mut open = self.open.remove(index).1;
        let now = time::now();
        merge(&mut open.item, &fields);
        crate::queries::printed(&self.app, text(&open.item, "id"));
        merge(
            &mut open.item,
            &json!({ "status": status, "completedAt": now, "updatedAt": now }),
        );
        if open.node_stored {
            let id = text(&open.item, "nodeId").to_owned();
            self.patch(
                "node.updated",
                &id,
                json!({ "status": status, "completedAt": now }),
            );
        }
        self.send_item(open.item);
    }

    /// The agent asks something. `kind` is `user_input` or a kind of approval. The answer comes
    /// back through a command that names the id this returns.
    pub fn ask(&mut self, native: &str, kind: &str, fields: Value, capability: Value) -> String {
        let id = format!(
            "runtime-request:provider:{}:provider-turn:{}:native-request:{}:{}",
            self.scope.driver,
            part(&self.id),
            part(native),
            time::short_id()
        );
        let question = kind == "user_input";
        // Codex asks its questions without a tool, so the question is the step itself.
        let own_step = question && self.scope.driver == "codex";
        let node = if own_step {
            self.local("node", native)
        } else {
            format!("node:runtime-request:{}", part(&id))
        };
        let reference = self.native(native, "strong");
        let now: Value = time::now().into();
        let mut step = self.node(
            &node,
            if question {
                "user_input_request"
            } else {
                "approval_request"
            },
            &reference,
            "waiting",
            &now,
        );
        step["runtimeRequestId"] = id.as_str().into();
        if !own_step && self.is_open(native) {
            step["parentNodeId"] = self.local("node", native).into();
        }
        self.send_node(step);
        let mut more = json!({ "requestId": id, "status": "waiting" });
        if !question {
            more["requestKind"] = kind.into();
        }
        merge(&mut more, &fields);
        let item = self.item(
            if own_step {
                self.local("turn-item", native)
            } else {
                format!("turn-item:runtime-request:{}", part(&id))
            },
            &node,
            reference.clone(),
            if question {
                "user_input_request"
            } else {
                "approval_request"
            },
            more,
        );
        let mut can = json!({ "type": "live", "providerSessionId": self.scope.session });
        merge(&mut can, &capability);
        let request = self.scope.event(
            "runtime-request.updated",
            Some(&node),
            json!({
                "id": id, "nodeId": node, "providerTurnId": self.id, "nativeRequestRef": reference,
                "kind": kind, "status": "pending", "responseCapability": can,
                "createdAt": now, "resolvedAt": null,
            }),
        );
        self.push(Write::Event(request));
        self.send_item(item);
        self.waiting.insert(native.to_owned(), id.clone());
        id
    }

    /// The agent's list of steps. `steps` have `id`, `text` and `status`.
    pub fn plan(&mut self, native: &str, steps: Vec<Value>, replaces: bool) {
        let now = time::now();
        let shown = if replaces {
            format!("todo_list:{native}")
        } else {
            native.to_owned()
        };
        let (node, reference) = (self.local("node", &shown), self.native(native, "strong"));
        let known = self.last_plan.take();
        let id = match &known {
            Some((id, _)) if !replaces => id.clone(),
            _ => {
                if let Some((old, plan)) = &known
                    && plan["status"] == "active"
                {
                    self.patch("plan.updated", old, json!({ "status": "superseded" }));
                }
                format!(
                    "plan:thread:{}:provider:{}:run:{}:{}",
                    self.scope.thread,
                    self.scope.driver,
                    part(&self.scope.run),
                    time::short_id()
                )
            }
        };
        let step = self.node(
            &node,
            "todo_list",
            &reference,
            "completed",
            &now.as_str().into(),
        );
        self.send_node(step);
        // A step that is not done remembers since when, so the app can show how long it takes.
        let before = known
            .filter(|_| !replaces)
            .map(|(_, plan)| plan["steps"].clone())
            .unwrap_or_default();
        let is = |step: &Value, status: &str| step["status"] == status;
        let more_done = steps
            .iter()
            .enumerate()
            .any(|(index, step)| is(step, "completed") && !is(&before[index], "completed"));
        let mut used_waiting = false;
        let timed: Vec<Value> = steps
            .iter()
            .enumerate()
            .map(|(index, step)| {
                let mut step = step.clone();
                let old = &before[index];
                let same = old["status"] == step["status"];
                if step["status"] != "completed" {
                    let keeps = same && (is(&step, "running") || !more_done);
                    step["durationAnchorAt"] = if keeps {
                        old["durationAnchorAt"].clone()
                    } else {
                        now.as_str().into()
                    };
                } else if same {
                    if let Some(took) = old.get("durationMs") {
                        step["durationMs"] = took.clone();
                    }
                } else {
                    // A step nobody saw running took the time since the last one was done.
                    let since = old["durationAnchorAt"]
                        .as_str()
                        .filter(|_| is(old, "running") || !used_waiting)
                        .and_then(time::ms);
                    used_waiting = true;
                    let took = since.map_or(0, |since| time::now_ms() - since);
                    if took > 0 {
                        step["durationMs"] = took.into();
                    }
                }
                step
            })
            .collect();
        let done = steps.iter().all(|step| step["status"] == "completed");
        let plan = json!({
            "id": id, "threadId": self.scope.thread, "runId": self.scope.run, "nodeId": node,
            "kind": "todo_list", "status": if done && replaces { "completed" } else { "active" },
            "steps": timed, "reportedByRunId": self.scope.run,
        });
        let event = self.scope.event("plan.updated", Some(&node), plan.clone());
        self.push(Write::Event(event));
        self.last_plan = Some((id.clone(), plan));
        let item = self.item(
            self.local("turn-item", &shown),
            &node,
            reference,
            "todo_list",
            json!({ "planId": id, "steps": steps, "status": "completed", "completedAt": now }),
        );
        self.send_item(item);
    }

    /// A plan the agent proposes in plan mode, shown as a card.
    pub fn proposed_plan(&mut self, native: &str, markdown: &str) {
        let now = time::now();
        let shown = format!("proposed_plan:{native}");
        let (node, reference) = (self.local("node", &shown), self.native(native, "strong"));
        let id = format!(
            "plan:thread:{}:provider:{}:run:{}:{}",
            self.scope.thread,
            self.scope.driver,
            part(&self.scope.run),
            time::short_id()
        );
        let step = self.node(&node, "plan", &reference, "completed", &now.as_str().into());
        self.send_node(step);
        let plan = json!({
            "id": id, "threadId": self.scope.thread, "runId": self.scope.run, "nodeId": node,
            "kind": "proposed_plan", "status": "active", "markdown": markdown,
        });
        let event = self.scope.event("plan.updated", Some(&node), plan);
        self.push(Write::Event(event));
        let item = self.item(
            self.local("turn-item", &shown),
            &node,
            reference,
            "proposed_plan",
            json!({ "planId": id, "markdown": markdown, "status": "completed", "completedAt": now, "streaming": false }),
        );
        self.send_item(item);
    }

    /// A message the person sent into this turn has reached the agent.
    pub fn steered(&mut self, message: &str) {
        let now = time::now();
        self.patch(
            "turn-item.updated",
            &format!("turn-item:message:{}", part(message)),
            json!({ "status": "completed", "completedAt": now, "updatedAt": now }),
        );
    }

    /// The server stops: shows the text that was held back, and leaves the rest to the clean-up.
    pub async fn leave(&mut self) {
        for index in 0..self.open.len() {
            let stream = self.open[index].1.stream.as_ref();
            let all = stream
                .map(|stream| stream.all().to_owned())
                .unwrap_or_default();
            if !all.is_empty() {
                self.show(index, &all);
            }
        }
        if let Err(error) = self.commit().await {
            eprintln!("The last words of a reply could not be stored: {error}");
        }
    }

    /// The turn is over: everything still open ends with it, and the run's own checkpoint and
    /// the next message in the queue follow from it.
    pub async fn finish(&mut self, outcome: Outcome) -> Result<(), Failure> {
        if std::mem::replace(&mut self.finished, true) {
            return Ok(());
        }
        let cut_off = if outcome.status == "completed" {
            "completed"
        } else {
            "interrupted"
        };
        for native in self
            .open
            .iter()
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>()
        {
            let streams = self
                .position(&native)
                .is_some_and(|index| self.open[index].1.stream.is_some());
            if streams {
                self.text_done(&native, cut_off, None);
            } else {
                self.tool_done(&native, cut_off, json!({}));
            }
        }
        let (scope, writes) = (self.scope.clone(), std::mem::take(&mut self.pending));
        let turn = std::mem::take(&mut self.id);
        self.app
            .db
            .write(move |transaction| {
                let mut events = scope.resolve(transaction, writes)?;
                let more = ending(transaction, &scope, &turn, &outcome)?;
                events.extend(scope.resolve(transaction, more)?);
                events::store(transaction, None, events)?;
                capture_later(transaction, &scope)
            })
            .await?;
        crate::engine::wake(&self.app);
        Ok(())
    }
}

/// Asks for the checkpoint of a finished run. The next message in the queue waits for it.
pub fn capture_later(transaction: &Transaction, scope: &Scope) -> Result<(), Failure> {
    let id = format!("effect:checkpoint.capture:{}", scope.run);
    events::effect(
        transaction,
        &id,
        &format!("command:{id}"),
        &scope.thread,
        "checkpoint.capture",
        json!({
            "runId": scope.run,
            "scopeId": format!("checkpoint-scope:thread:{}:name:root", scope.thread),
        }),
    )
}

/// What changes in the stored records when a run's turn ends, whichever way.
pub fn ending(
    transaction: &Transaction,
    scope: &Scope,
    turn: &str,
    outcome: &Outcome,
) -> Result<Vec<Write>, Failure> {
    let now = time::now();
    let mut writes = Vec::new();
    // A question nobody can answer any more.
    for request in records(
        transaction,
        "runtime_requests",
        &scope.thread,
        "status = 'pending'",
        "",
    )? {
        let id = text(&request, "id");
        let cancelled = json!({ "status": "cancelled", "completedAt": now });
        writes.push(scope.patch(
            "runtime-request.updated",
            id,
            json!({ "status": "cancelled", "resolvedAt": now }),
        ));
        writes.push(scope.patch("node.updated", text(&request, "nodeId"), cancelled.clone()));
        let items = records(
            transaction,
            "turn_items",
            &scope.thread,
            "status = 'waiting' AND json_extract(payload_json, '$.requestId') = ?2",
            id,
        )?;
        for item in items {
            let mut fields = cancelled.clone();
            fields["updatedAt"] = now.as_str().into();
            writes.push(scope.patch("turn-item.updated", text(&item, "id"), fields));
        }
    }
    if !turn.is_empty() {
        let mut fields = json!({ "status": outcome.status, "completedAt": now });
        merge(&mut fields, &outcome.turn);
        // It stays in the row, but the original does not say it again.
        fields["-tokenUsage"] = Value::Null;
        writes.push(scope.patch("provider-turn.updated", turn, fields));
    }
    let item = |suffix: &str, kind: &str, fields: Value| {
        let mut item = json!({
            "id": format!("turn-item:run:{}:signal:{suffix}", part(&scope.run)),
            "threadId": scope.thread, "runId": scope.run, "nodeId": scope.root,
            "providerThreadId": scope.provider_thread, "providerTurnId": null, "nativeItemRef": null,
            "parentItemId": null, "ordinal": 0, "status": outcome.status, "title": null,
            "startedAt": now, "completedAt": now, "updatedAt": now, "type": kind,
        });
        merge(&mut item, &fields);
        Write::Event(scope.event("turn-item.updated", None, item))
    };
    if let Some(failure) = &outcome.failure {
        let limit = failure["class"] == "usage_limit";
        let started = !turn.is_empty();
        let id = if started {
            format!(
                "turn-item:provider:{}:native-item:{}",
                scope.driver,
                part(&format!("terminal-failure:{turn}"))
            )
        } else {
            format!(
                "turn-item:run:{}:signal:provider-thread-load-failure",
                part(&scope.run)
            )
        };
        writes.push(item(
            "",
            "error",
            json!({
                "id": id,
                "title": if limit { "Usage limit reached" } else if started { "Provider error" } else { "Provider turn failed to start" },
                "failure": failure,
                "providerTurnId": if started { turn.into() } else { Value::Null },
            }),
        ));
    }
    let ended = json!({ "status": outcome.status, "completedAt": now });
    writes.push(scope.patch("run-attempt.updated", &scope.attempt, ended.clone()));
    if outcome.status == "interrupted" {
        let asked = record(
            transaction,
            "turn_items",
            &format!(
                "turn-item:run:{}:signal:interrupt-request",
                part(&scope.run)
            ),
        )?;
        let message = asked
            .as_ref()
            .and_then(|asked| asked["message"].as_str())
            .unwrap_or("Stopped by user");
        writes.push(item(
            "interrupt-result",
            "run_interrupt_result",
            json!({
                "title": "Interrupted", "message": message,
                "parentItemId": asked.as_ref().map(|asked| asked["id"].clone()),
            }),
        ));
    }
    writes.push(scope.patch("run.updated", &scope.run, ended.clone()));
    writes.push(scope.patch("node.updated", &scope.root, ended));
    // Messages that were sent into the turn but never reached the agent.
    let missed = records(
        transaction,
        "turn_items",
        &scope.thread,
        "type = 'user_message' AND status = 'pending' AND run_id = ?2",
        &scope.run,
    )?;
    for item in missed {
        writes.push(scope.patch(
            "turn-item.updated",
            text(&item, "id"),
            json!({ "status": "completed", "completedAt": now, "updatedAt": now }),
        ));
    }
    writes.push(scope.patch(
        "provider-thread.updated",
        &scope.provider_thread,
        json!({ "status": "idle", "updatedAt": now }),
    ));
    Ok(writes)
}
