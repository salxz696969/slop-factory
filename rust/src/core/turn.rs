//! One turn of an agent, and the records of what happens in it. Both agents use these, so that
//! their threads are stored alike.

use super::events::Event;
use super::ids;
use crate::time;
use serde_json::{Map, Value, json};

#[derive(Clone)]
pub struct Turn {
    pub thread: String,
    pub run: String,
    pub run_ordinal: i64,
    pub attempt: String,
    /// The step that stands for the whole run.
    pub node: String,
    pub driver: &'static str,
    pub instance: String,
    pub provider_thread: String,
    pub session: String,
    pub cwd: String,
    pub started_at: String,
    /// How many turns this conversation had, with this one.
    pub ordinal: i64,
    /// What the agent calls this turn. Codex names it a moment after the start.
    pub native: String,
}

/// Something in a turn: a message, a tool call, a thought.
pub struct Item<'a> {
    pub native: &'a str,
    /// What the agent calls it, if that is not `native`.
    pub reference: Option<&'a str>,
    pub node: &'a str,
    pub kind: &'a str,
    pub status: &'a str,
    pub started: &'a str,
    pub title: Value,
    pub fields: Value,
}

pub fn ended(status: &str) -> bool {
    matches!(status, "completed" | "failed" | "interrupted" | "cancelled")
}

pub fn merge(into: &mut Value, fields: &Value) {
    if let (Some(into), Some(fields)) = (into.as_object_mut(), fields.as_object()) {
        for (name, value) in fields {
            into.insert(name.clone(), value.clone());
        }
    }
}

impl Turn {
    pub fn id(&self) -> String {
        ids::provider_turn(self.driver, &self.native)
    }

    pub fn meta(&self, node: &str) -> Value {
        json!({ "driver": self.driver, "providerInstanceId": self.instance, "runId": self.run, "nodeId": node })
    }

    /// For records of the run itself, which belong to this server and not to the agent.
    pub fn run_meta(&self) -> Value {
        json!({ "providerInstanceId": self.instance, "runId": self.run, "nodeId": self.node })
    }

    pub fn reference(&self, native: &str) -> Value {
        json!({ "driver": self.driver, "nativeId": native, "strength": "strong" })
    }

    /// The turn itself. `fields` replaces what differs from a turn that just started.
    pub fn record(&self, fields: &Value) -> Event {
        let mut payload = json!({
            "id": self.id(),
            "providerThreadId": self.provider_thread,
            "nodeId": self.node,
            "runAttemptId": self.attempt,
            "nativeTurnRef": self.reference(&self.native),
            "ordinal": self.ordinal,
            "status": "running",
            "startedAt": self.started_at,
            "completedAt": null,
        });
        merge(&mut payload, fields);
        Event::new("provider-turn.updated", payload, self.meta(&self.node))
    }

    /// A step of the run. The app shows running ones as work in progress.
    pub fn step(&self, item: &Item, kind: &str, parent: &str, request: Option<&str>) -> Event {
        let payload = json!({
            "id": item.node,
            "threadId": self.thread,
            "runId": self.run,
            "parentNodeId": parent,
            "rootNodeId": self.node,
            "kind": kind,
            "status": item.status,
            "countsForRun": false,
            "providerThreadId": self.provider_thread,
            "providerTurnId": self.id(),
            "nativeItemRef": self.reference(item.reference.unwrap_or(item.native)),
            "runtimeRequestId": request,
            "checkpointScopeId": null,
            "startedAt": item.started,
            "completedAt": ended(item.status).then(time::now),
        });
        Event::new("node.updated", payload, self.meta(item.node))
    }

    pub fn item(&self, id: &str, item: &Item) -> Event {
        let mut payload = json!({
            "id": id,
            "threadId": self.thread,
            "runId": self.run,
            "nodeId": item.node,
            "providerThreadId": self.provider_thread,
            "providerTurnId": self.id(),
            "nativeItemRef": self.reference(item.reference.unwrap_or(item.native)),
            "parentItemId": null,
            "ordinal": 0,
            "status": item.status,
            "title": item.title,
            "startedAt": item.started,
            "completedAt": ended(item.status).then(time::now),
            "updatedAt": time::now(),
            "type": item.kind,
        });
        merge(&mut payload, &item.fields);
        Event::new("turn-item.updated", payload, self.meta(item.node))
    }

    /// A tool call: its step and its row in the timeline.
    pub fn tool(&self, item: &Item) -> Vec<Event> {
        let id = ids::item("turn-item", self.driver, item.native);
        vec![
            self.step(item, "tool_call", &self.node, None),
            self.item(&id, item),
        ]
    }

    /// A reply of the agent, while it is written (`status` is `running`) or whole.
    pub fn reply(
        &self,
        native: &str,
        text: &str,
        status: &str,
        started: &str,
        more: &Value,
    ) -> Vec<Event> {
        let node = ids::item("node", self.driver, native);
        let message = ids::item("message", self.driver, native);
        let streaming = !ended(status);
        let mut fields = json!({ "messageId": message, "text": text, "streaming": streaming });
        merge(&mut fields, more);
        let item = Item {
            native,
            reference: None,
            node: &node,
            kind: "assistant_message",
            status,
            started,
            title: Value::Null,
            fields,
        };
        let mut events = Vec::with_capacity(3);
        if !streaming {
            events.push(self.step(&item, "assistant_message", &self.node, None));
        }
        events.push(Event::new(
            "message.updated",
            json!({
                "id": message,
                "threadId": self.thread,
                "runId": self.run,
                "nodeId": node,
                "role": "assistant",
                "text": text,
                "attachments": [],
                "streaming": streaming,
                "createdBy": "agent",
                "creationSource": "provider",
                "createdAt": started,
                "updatedAt": time::now(),
            }),
            self.meta(&node),
        ));
        events.push(self.item(&ids::item("turn-item", self.driver, native), &item));
        events
    }

    /// Something the agent asks a person: an approval or a question. `parent` is the step it is for.
    pub fn request(&self, asked: &Asked, session_can: &Value) -> Vec<Event> {
        let question = asked.kind == "user_input";
        let node = asked.node(self);
        let (step, row) = if question {
            ("user_input_request", "user_input_request")
        } else {
            ("approval_request", "approval_request")
        };
        let mut fields = json!({ "requestId": asked.id });
        if !question {
            fields["requestKind"] = json!(asked.kind);
        }
        merge(&mut fields, &asked.fields);
        let item = Item {
            native: &asked.native,
            reference: None,
            node: &node,
            kind: row,
            status: "waiting",
            started: &asked.created,
            title: Value::Null,
            fields,
        };
        let parent = asked.parent.as_deref().unwrap_or(&self.node);
        let mut capability = json!({ "type": "live", "providerSessionId": self.session });
        merge(&mut capability, session_can);
        vec![
            self.step(&item, step, parent, Some(&asked.id)),
            self.item(&asked.item(self), &item),
            Event::new(
                "runtime-request.updated",
                json!({
                    "id": asked.id,
                    "nodeId": node,
                    "providerTurnId": self.id(),
                    "nativeRequestRef": self.reference(&asked.native),
                    "kind": asked.kind,
                    "status": "pending",
                    "responseCapability": capability,
                    "createdAt": asked.created,
                    "resolvedAt": null,
                }),
                self.meta(&node),
            ),
        ]
    }

    /// The list of steps an agent works through. `before` is the same plan as it was, for how long
    /// its steps took.
    pub fn todo(
        &self,
        (native, reference): (&str, Option<&str>),
        plan: &str,
        started: &str,
        steps: &[(String, String, String)],
        before: Option<&Value>,
    ) -> Vec<Event> {
        let node = ids::item("node", self.driver, native);
        let now = time::now_ms();
        let shown: Vec<_> = steps
            .iter()
            .map(|(id, text, status)| json!({ "id": id, "text": text, "status": status }))
            .collect();
        let kept: Vec<_> = shown
            .iter()
            .map(|step| {
                let old = before
                    .and_then(|plan| plan["steps"].as_array())
                    .and_then(|steps| steps.iter().find(|old| old["id"] == step["id"]));
                let anchor = old.and_then(|old| old["durationAnchorAt"].as_str());
                let mut kept = step.clone();
                if step["status"] != "completed" {
                    let same = old.is_some_and(|old| old["status"] == step["status"]);
                    kept["durationAnchorAt"] = json!(
                        anchor
                            .filter(|_| same)
                            .map_or_else(|| time::iso(now), str::to_owned)
                    );
                } else if let Some(took) = old
                    .map(|old| &old["durationMs"])
                    .filter(|took| took.is_number())
                {
                    kept["durationMs"] = took.clone();
                } else if let Some(anchor) = anchor.and_then(time::millis) {
                    kept["durationMs"] = json!((now - anchor).max(0));
                }
                kept
            })
            .collect();
        let item = Item {
            native,
            reference,
            node: &node,
            kind: "todo_list",
            status: "completed",
            started,
            title: Value::Null,
            fields: json!({ "planId": plan, "steps": shown }),
        };
        // Codex changes one plan for the whole turn, so that one stays open.
        let all_done = steps.iter().all(|(_, _, status)| status == "completed");
        let status = if all_done && self.driver != "codex" {
            "completed"
        } else {
            "active"
        };
        vec![
            self.step(&item, "todo_list", &self.node, None),
            self.plan(plan, &node, "todo_list", status, &json!({ "steps": kept })),
            self.item(&ids::item("turn-item", self.driver, native), &item),
        ]
    }

    pub fn plan(&self, id: &str, node: &str, kind: &str, status: &str, fields: &Value) -> Event {
        let mut payload = json!({
            "id": id,
            "threadId": self.thread,
            "runId": self.run,
            "reportedByRunId": self.run,
            "nodeId": node,
            "kind": kind,
            "status": status,
        });
        merge(&mut payload, fields);
        Event::new("plan.updated", payload, self.meta(node))
    }

    pub fn plan_id(&self) -> String {
        format!(
            "plan:thread:{}:provider:{}:run:{}:{}",
            ids::part(&self.thread),
            self.driver,
            ids::part(&self.run),
            time::uuid()
        )
    }

    /// The plan an agent proposes in plan mode, which a person can accept.
    pub fn proposal(&self, native: &str, markdown: &str, started: &str) -> Vec<Event> {
        let key = format!("proposed_plan:{native}");
        let node = ids::item("node", self.driver, &key);
        let plan = self.plan_id();
        let item = Item {
            native: &key,
            reference: Some(native),
            node: &node,
            kind: "proposed_plan",
            status: "completed",
            started,
            title: Value::Null,
            fields: json!({ "planId": plan, "markdown": markdown, "streaming": false }),
        };
        vec![
            self.step(&item, "proposed_plan", &self.node, None),
            self.plan(
                &plan,
                &node,
                "proposed_plan",
                "active",
                &json!({ "markdown": markdown }),
            ),
            self.item(&ids::item("turn-item", self.driver, &key), &item),
        ]
    }

    /// Keeps the place of a reply that begins now.
    pub fn place(&self, native: &str) -> Event {
        let id = ids::item("turn-item", self.driver, native);
        let payload = json!({ "id": id, "runId": self.run, "nodeId": self.node, "type": "assistant_message" });
        Event::new(super::events::PLACE, payload, Value::Null)
    }

    pub fn failure(&self, failure: &Value) -> Event {
        let native = format!("terminal-failure:{}", self.id());
        let now = time::now();
        let title = if failure["class"] == "usage_limit" {
            "Usage limit reached"
        } else {
            "Provider error"
        };
        let mut event = self.item(
            &ids::item("turn-item", self.driver, &native),
            &Item {
                native: &native,
                reference: None,
                node: &self.node,
                kind: "error",
                status: "failed",
                started: &now,
                title: json!(title),
                fields: json!({ "failure": failure }),
            },
        );
        event.payload["nativeItemRef"] = Value::Null;
        event
    }
}

#[derive(Clone)]
pub struct Asked {
    pub id: String,
    /// The tool call or item that asks.
    pub native: String,
    /// `command`, `file-read`, `file-change`, or `user_input` for questions.
    pub kind: String,
    pub created: String,
    /// The step it hangs under; nothing for the run itself.
    pub parent: Option<String>,
    /// Whether the question is an item of its own, as in Codex, or belongs to a tool call.
    pub own_item: bool,
    pub fields: Value,
}

impl Asked {
    pub fn new(turn: &Turn, native: &str, kind: &str, fields: Value) -> Self {
        Asked {
            id: format!(
                "runtime-request:provider:{}:provider-turn:{}:native-request:{}:{}",
                turn.driver,
                ids::part(&turn.id()),
                ids::part(native),
                time::uuid()
            ),
            native: native.to_owned(),
            kind: kind.to_owned(),
            created: time::now(),
            parent: Some(ids::item("node", turn.driver, native)),
            own_item: false,
            fields,
        }
    }

    fn node(&self, turn: &Turn) -> String {
        if self.own_item {
            ids::item("node", turn.driver, &self.native)
        } else {
            format!("node:runtime-request:{}", ids::part(&self.id))
        }
    }

    fn item(&self, turn: &Turn) -> String {
        if self.own_item {
            ids::item("turn-item", turn.driver, &self.native)
        } else {
            format!("turn-item:runtime-request:{}", ids::part(&self.id))
        }
    }
}

/// How far a reply can be shown while it is still written: up to its last finished paragraph,
/// list entry or block of code. The original is `assistantStreaming.ts`.
pub fn paragraphs(text: &str) -> usize {
    let mut fence: Option<(char, usize)> = None;
    let (mut shown, mut start) = (0, 0);
    while let Some(length) = text[start..].find('\n') {
        let end = start + length + 1;
        let line = text[start..end].trim_end();
        let bare = line.trim_start();
        let mark = bare.chars().next().unwrap_or(' ');
        let run = bare.chars().take_while(|letter| *letter == mark).count();
        if matches!(mark, '`' | '~') && run >= 3 {
            match fence {
                None if mark == '~' || !bare[run..].contains('`') => fence = Some((mark, run)),
                Some((open, count)) if open == mark && run >= count && bare.len() == run => {
                    fence = None;
                    shown = end;
                }
                _ => {}
            }
        } else if fence.is_none() && start > 0 {
            if line.is_empty() {
                shown = end;
            } else if starts_entry(bare) {
                shown = start;
            }
        }
        start = end;
    }
    if fence.is_none() && start > 0 && starts_entry(text[start..].trim_start()) {
        shown = start;
    }
    shown
}

fn starts_entry(line: &str) -> bool {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let rest = if digits > 0 && digits < 10 {
        line[digits..].strip_prefix(['.', ')'])
    } else {
        line.strip_prefix(['-', '*', '+'])
    };
    rest.is_some_and(|rest| rest.starts_with([' ', '\t']) && !rest.trim().is_empty())
}

/// A failure as the app knows it.
pub fn failure(class: &str, code: Option<&str>, message: &str) -> Value {
    let mut failure = Map::from_iter([
        ("class".to_owned(), json!(class)),
        ("code".to_owned(), json!(code)),
        ("message".to_owned(), json!(message)),
        ("retryable".to_owned(), Value::Null),
    ]);
    if class == "usage_limit" {
        failure.insert("resetAt".to_owned(), Value::Null);
    }
    Value::Object(failure)
}

#[cfg(test)]
mod tests {
    use super::paragraphs;

    #[test]
    fn shows_whole_paragraphs() {
        let shown = |text: &str| text[..paragraphs(text)].to_owned();
        assert_eq!(shown("one two"), "");
        assert_eq!(shown("one\ntwo"), "");
        assert_eq!(shown("one\n\ntwo"), "one\n\n");
        assert_eq!(shown("- a\n- b\n- c"), "- a\n- b\n");
        assert_eq!(shown("```\na\n\nb"), "");
        assert_eq!(shown("```\na\n```\nb"), "```\na\n```\n");
    }
}
