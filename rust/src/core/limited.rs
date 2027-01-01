//! What happens to threads whose account has nothing left: they go on with the next account of the
//! list in the settings, before or after the limit stopped them, or with the same one after its
//! reset when the person asked for that. As `UsageLimitRecoveryWorker.ts` and `nextPriorityAccount`
//! in `usageLimits.ts`.

use super::Core;
use super::accounts::{self, Account};
use super::commands::{carry_out, run_command};
use super::context_size;
use super::runs::text;
use crate::App;
use crate::db::Failure;
use crate::time;
use rusqlite::{Connection, Row, params};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;

/// Older failures wait for the person, so that a new list does not wake every limited thread.
const WINDOW_MS: i64 = 10 * 60 * 1000;
/// Without a known reset the account is tried again after this long.
const UNKNOWN_RESET_MS: i64 = 30 * 60 * 1000;
/// With a list an account counts as used up here, so that work moves before it is cut off.
pub const NEARLY_USED: f64 = 95.0;
const PAUSE: Duration = Duration::from_secs(3);

/// The run of a thread that ended last.
struct Ended {
    thread: String,
    project: String,
    run: String,
    instance: String,
    model: String,
    /// The whole choice of model and options.
    selection: Value,
    at: i64,
    /// When the limit ends, for a run that it stopped.
    reset: Option<i64>,
    /// `limitRecovery` of the thread: whether the person wants it to go on after the reset.
    recovery: Value,
}

/// Accounts with the model that they refused, and until when. A refusal can come before the numbers of
/// an account show it, and its thread is with another one by then. Without this two limited accounts
/// would hand a thread to and fro.
type Refused = HashMap<(String, String), i64>;

pub async fn follow_limited_threads(app: App) {
    let mut refused = Refused::new();
    loop {
        tokio::time::sleep(PAUSE).await;
        if let Err(error) = sweep(&app, &mut refused, time::now_ms()).await {
            eprintln!("limited threads could not go on: {error}");
        }
    }
}

/// The owner ranks accounts only to see them in order (30 December 2026): chats do not move to another account by
/// themselves. A thread that hit a limit still goes on with its own account after the reset.
const MOVES_CHATS: bool = false;

async fn sweep(app: &App, refused: &mut Refused, now: i64) -> Result<(), Failure> {
    let settings = app.settings.get();
    let list = settings["accountPriority"].as_array().cloned();
    let list = list.unwrap_or_default();
    let has_list = MOVES_CHATS && !list.is_empty();
    let (limited, finished) = app
        .db
        .read(move |tx| {
            let finished = if has_list {
                finished(tx, now)?
            } else {
                Vec::new()
            };
            Ok((limited(tx, now)?, finished))
        })
        .await?;
    refused.retain(|_, until| *until > now);
    for it in &limited {
        let until = refused
            .entry((it.instance.clone(), it.model.clone()))
            .or_default();
        *until = it.until().max(*until);
    }
    if limited.is_empty() && finished.is_empty() {
        return Ok(());
    }
    let providers = app.shared::<Core>().providers.all();
    let choice = Choice {
        list: &list,
        providers: &providers,
        accounts: accounts::all(&settings),
        refused,
        now,
    };
    for it in &limited {
        let next = (MOVES_CHATS && now - it.at <= WINDOW_MS)
            .then(|| choice.next(it, false))
            .flatten();
        if let Some(next) = next {
            go_on_with(app, it, &next, &choice.accounts).await?;
        } else if it.is_due(now) {
            go_on(app, it, &choice.accounts).await?;
        }
    }
    for it in &finished {
        let provider = choice.provider(&it.instance);
        if !provider.is_some_and(|one| is_used(one, &it.model, NEARLY_USED, now)) {
            continue;
        }
        if let Some(next) = choice.next(it, true) {
            let command = json!({
                "type": "thread.model-selection.set", "threadId": it.thread, "modelSelection": next,
                "commandId": format!("limit-near-switch:{}:{}", it.thread, it.run),
            });
            dispatch(app, &it.thread, command, &choice.accounts).await?;
        }
    }
    Ok(())
}

/// What a new thread takes instead of `wanted`, when that account is used up, or nearly and another one
/// is not. Only with a list in the settings.
pub fn for_new_thread(
    settings: &Value,
    providers: &[Value],
    project: &str,
    wanted: &Value,
) -> Option<Value> {
    let list = settings["accountPriority"]
        .as_array()
        .filter(|list| !list.is_empty())?;
    let (now, model) = (time::now_ms(), text(wanted, "model"));
    let instance = text(wanted, "instanceId");
    let provider = providers.iter().find(|one| one["instanceId"] == instance)?;
    if !is_used(provider, model, NEARLY_USED, now) {
        return None;
    }
    let choice = Choice {
        list,
        providers,
        accounts: accounts::all(settings),
        refused: &Refused::new(),
        now,
    };
    let spare = !is_used(provider, model, 100.0, now);
    let mut next = choice.first(instance, project, spare)?;
    context_size::carry(wanted, &mut next);
    Some(next)
}

impl Ended {
    /// How long its account does not work for this model.
    fn until(&self) -> i64 {
        self.reset.unwrap_or(self.at + UNKNOWN_RESET_MS)
    }

    /// The person asked for "Resume at reset", and that moment has come.
    fn is_due(&self, now: i64) -> bool {
        let known = self.recovery["resetAt"].as_str().and_then(time::millis);
        self.recovery["autoResume"] == true
            && self.recovery["runId"] == *self.run
            // A limit that was over before it was reported would come back at once.
            && self.reset.is_some_and(|reset| reset > self.at && reset <= now && known == Some(reset))
    }
}

/// Goes on with another account, as if the person had chosen it and pressed Resume.
async fn go_on_with(
    app: &App,
    it: &Ended,
    next: &Value,
    accounts: &[Account],
) -> Result<(), Failure> {
    let name = format!("limit-switch:{}:{}", it.thread, it.run);
    let command = json!({
        "type": "message.dispatch", "commandId": name, "messageId": name, "threadId": it.thread,
        "manualContinuationOfRunId": it.run, "modelSelection": next, "text": "", "attachments": [],
        "dispatchMode": { "type": "start_immediately" }, "createdBy": "agent", "creationSource": "server",
    });
    dispatch(app, &it.thread, command, accounts).await?;
    release(app, it, accounts).await
}

async fn go_on(app: &App, it: &Ended, accounts: &[Account]) -> Result<(), Failure> {
    let request = it.recovery["requestId"].as_str().unwrap_or("legacy");
    let name = format!(
        "limit-resume:{}:{}:{}:{request}",
        it.thread,
        it.run,
        it.until()
    );
    let command = json!({
        "type": "message.dispatch", "commandId": name, "messageId": name, "threadId": it.thread,
        "usageLimitContinuationOfRunId": it.run, "text": "Continue where you left off.",
        "attachments": [], "dispatchMode": { "type": "start_immediately" }, "createdBy": "agent",
        "creationSource": "server",
    });
    dispatch(app, &it.thread, command, accounts).await
}

/// The limit held the messages that waited. Going on lets them go too, as Resume does.
async fn release(app: &App, it: &Ended, accounts: &[Account]) -> Result<(), Failure> {
    let thread = it.thread.clone();
    let held = app
        .db
        .read(move |tx| {
            Ok(tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM orchestration_v2_projection_runs WHERE thread_id = ?1
                   AND status = 'queued' AND json_extract(payload_json, '$.queueHeld') = 1)",
                [&thread],
                |row| row.get::<_, bool>(0),
            )?)
        })
        .await?;
    if !held {
        return Ok(());
    }
    let command = json!({
        "type": "queue.resume", "threadId": it.thread,
        "commandId": format!("limit-switch-queue:{}:{}", it.thread, it.run),
    });
    dispatch(app, &it.thread, command, accounts).await
}

/// The number of a command makes sure that it is carried out only once.
async fn dispatch(
    app: &App,
    thread: &str,
    command: Value,
    accounts: &[Account],
) -> Result<(), Failure> {
    let accounts = accounts.to_vec();
    let stored = app
        .db
        .write(move |tx| run_command(tx, &command, &accounts))
        .await?;
    if let Ok((_, then)) = stored {
        let _ = carry_out(app, thread, then).await;
    }
    Ok(())
}

struct Choice<'a> {
    list: &'a [Value],
    providers: &'a [Value],
    accounts: Vec<Account>,
    refused: &'a Refused,
    now: i64,
}

impl Choice<'_> {
    fn provider(&self, instance: &str) -> Option<&Value> {
        self.providers
            .iter()
            .find(|one| one["instanceId"] == instance)
    }

    /// The first account of the list that can take over. One that is nearly used comes last, and
    /// never when the thread could go on where it is.
    fn next(&self, it: &Ended, spare: bool) -> Option<Value> {
        // A thread leaves an account that is nearly used only when that one is in the list.
        let listed = |choice: &Value| choice["instanceId"] == *it.instance;
        if spare && !self.list.iter().any(listed) {
            return None;
        }
        let mut next = self.first(&it.instance, &it.project, spare)?;
        context_size::carry(&it.selection, &mut next);
        Some(next)
    }

    fn first(&self, limited: &str, project: &str, spare: bool) -> Option<Value> {
        let below = |most: f64| {
            self.list.iter().find(|choice| {
                let (instance, model) = (text(choice, "instanceId"), text(choice, "model"));
                let refused = self.refused.get(&(instance.to_owned(), model.to_owned()));
                instance != limited
                    && refused.is_none_or(|until| *until <= self.now)
                    && accounts::is_on(&self.accounts, project, instance)
                    && self.provider(instance).is_some_and(|one| {
                        one["enabled"] == true
                            && one["installed"] == true
                            && one["auth"]["status"] != "unauthenticated"
                            && one["availability"] != "unavailable"
                            && !is_used(one, model, most, self.now)
                    })
            })
        };
        let last = |found: Option<_>| found.or_else(|| (!spare).then(|| below(100.0)).flatten());
        last(below(NEARLY_USED)).cloned()
    }
}

/// Whether so much of a limit that counts for this model is used.
pub fn is_used(provider: &Value, model: &str, most: f64, now: i64) -> bool {
    let windows = provider["usageLimits"]["windows"].as_array();
    let windows = windows.map(Vec::as_slice).unwrap_or_default();
    let has = |ids: [&str; 2]| windows.iter().any(|it| ids.contains(&text(it, "id")));
    let claude = provider["driver"] == "claudeAgent";
    let codex = provider["driver"] == "codex";
    let google = provider["driver"] == accounts::GOOGLE;
    // The money of an account counts only when it has no plan.
    let (money, plan) = if claude {
        ("monthly_spend", has(["five_hour", "seven_day"]))
    } else {
        ("individual", codex && has(["primary", "secondary"]))
    };
    let mut token = String::new();
    for letter in model.to_lowercase().chars() {
        match letter {
            'a'..='z' | '0'..='9' => token.push(letter),
            _ if token.ends_with('_') => {}
            _ => token.push('_'),
        }
    }
    let google_gemini = model.to_ascii_lowercase().starts_with("gemini");
    windows.iter().any(|window| {
        let id = text(window, "id");
        let of_model = id.strip_prefix("seven_day_").filter(|_| claude);
        let over = window["resetsAt"].as_str().and_then(time::millis);
        let google_match = if google && !model.is_empty() {
            let group = text(window, "group").to_ascii_lowercase();
            let id_lower = id.to_ascii_lowercase();
            let is_gemini_window = group.contains("gemini") || id_lower.starts_with("gemini");
            let is_other_window =
                (!group.is_empty() && !group.contains("gemini")) || id_lower.starts_with("3p");
            if google_gemini {
                !is_other_window
            } else {
                !is_gemini_window
            }
        } else {
            true
        };
        window["usedPercent"].as_f64().unwrap_or(0.0) >= most
            && !(plan && id == money)
            && of_model.is_none_or(|name| token.contains(name))
            && google_match
            && over.is_none_or(|over| over > now)
    })
}

/// The last run of each thread that is not in the Archive, waits for no person and is no helper.
/// `{of}` narrows it down.
fn ended(of: &str, reset: &str) -> String {
    format!(
        "SELECT t.thread_id, t.project_id, r.run_id, r.provider_instance_id,
           json_extract(r.payload_json, '$.modelSelection.model'), r.completed_at, {reset},
           json_extract(t.payload_json, '$.limitRecovery'), json_extract(r.payload_json, '$.modelSelection')
         FROM orchestration_v2_projection_threads t
         JOIN orchestration_v2_projection_runs r ON r.run_id = (
           SELECT latest.run_id FROM orchestration_v2_projection_runs latest
           WHERE latest.thread_id = t.thread_id AND latest.status <> 'queued'
             AND NOT (latest.status = 'cancelled' AND json_extract(latest.payload_json, '$.startedAt') IS NULL)
           ORDER BY latest.completed_at IS NULL DESC, latest.completed_at DESC, latest.ordinal DESC LIMIT 1)
         {of}
           AND t.provider_instance_id = r.provider_instance_id
           AND t.deleted_at IS NULL AND t.archived_at IS NULL
           AND coalesce(json_extract(t.payload_json, '$.settledOverride'), '') <> 'settled'
           AND coalesce(json_extract(t.payload_json, '$.lineage.relationshipToParent'), '') <> 'subagent'
           AND coalesce(json_extract(t.payload_json, '$.snoozedUntil'), '') <= ?1
           AND NOT EXISTS (SELECT 1 FROM orchestration_v2_projection_runtime_requests request
             WHERE request.thread_id = t.thread_id AND request.status = 'pending')"
    )
}

fn read(row: &Row) -> rusqlite::Result<Ended> {
    let moment = |place: usize| -> rusqlite::Result<Option<i64>> {
        Ok(row
            .get::<_, Option<String>>(place)?
            .and_then(|text| time::millis(&text)))
    };
    let json = |place: usize| -> rusqlite::Result<Value> {
        let text: Option<String> = row.get(place)?;
        Ok(text
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default())
    };
    Ok(Ended {
        thread: row.get(0)?,
        project: row.get(1)?,
        run: row.get(2)?,
        instance: row.get(3)?,
        model: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
        at: moment(5)?.unwrap_or(0),
        reset: moment(6)?,
        recovery: json(7)?,
        selection: json(8)?,
    })
}

/// Threads that a limit stopped. The condition about the class is spelled as in the index for it.
fn limited(tx: &Connection, now: i64) -> Result<Vec<Ended>, Failure> {
    const FAILURE: &str = "(SELECT json_extract(item.payload_json, '$.failure') FROM orchestration_v2_projection_turn_items item
        WHERE item.thread_id = t.thread_id AND item.run_id = r.run_id AND item.type = 'error' AND item.status = 'failed'
        ORDER BY item.updated_at DESC, item.ordinal DESC LIMIT 1)";
    let sql = ended(
        &format!(
            "WHERE r.status = 'failed' AND t.thread_id IN (
               SELECT failure.thread_id FROM orchestration_v2_projection_turn_items failure
               WHERE failure.type = 'error' AND failure.status = 'failed'
                 AND CASE WHEN json_valid(failure.payload_json) THEN
                   json_extract(failure.payload_json, '$.failure.class') = 'usage_limit'
                   ELSE 0 END)
             AND r.completed_at > ?2 AND json_extract({FAILURE}, '$.class') = 'usage_limit'"
        ),
        &format!("json_extract({FAILURE}, '$.resetAt')"),
    );
    // A limit lasts a month at most.
    let oldest = time::iso(now - 32 * 24 * 60 * 60 * 1000);
    let mut statement = tx.prepare_cached(&sql)?;
    let found = statement.query_map(params![time::iso(now), oldest], read)?;
    Ok(found.collect::<Result<_, _>>()?)
}

/// Threads that got their answer a moment ago. The numbers of their account can come later, so they
/// are looked at for a while.
fn finished(tx: &Connection, now: i64) -> Result<Vec<Ended>, Failure> {
    let sql = ended(
        "WHERE r.status = 'completed' AND r.completed_at > ?2
           AND NOT EXISTS (SELECT 1 FROM orchestration_v2_projection_runs other
             WHERE other.thread_id = t.thread_id AND other.status = 'queued')",
        "NULL",
    );
    let mut statement = tx.prepare_cached(&sql)?;
    let found = statement.query_map(params![time::iso(now), time::iso(now - WINDOW_MS)], read)?;
    Ok(found.collect::<Result<_, _>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(id: &str, windows: Value) -> Value {
        json!({ "instanceId": id, "driver": "claudeAgent", "enabled": true, "installed": true,
            "auth": { "status": "authenticated" }, "usageLimits": { "windows": windows } })
    }

    fn ended(instance: &str) -> Ended {
        Ended {
            thread: "t".into(),
            project: "p".into(),
            run: "r".into(),
            instance: instance.into(),
            model: "claude-sonnet-5-6".into(),
            selection: Value::Null,
            at: 1000,
            reset: None,
            recovery: Value::Null,
        }
    }

    #[test]
    fn only_limits_of_the_model_that_are_not_over_count() {
        let used = |window: Value, most| {
            let one = provider(
                "a",
                json!([{ "id": "five_hour", "usedPercent": 1 }, window]),
            );
            is_used(&one, "claude-sonnet-5-6", most, 5000)
        };
        assert!(used(json!({ "id": "seven_day", "usedPercent": 96 }), 95.0));
        assert!(!used(
            json!({ "id": "seven_day", "usedPercent": 96 }),
            100.0
        ));
        assert!(!used(
            json!({ "id": "seven_day_opus", "usedPercent": 100 }),
            95.0
        ));
        assert!(used(
            json!({ "id": "seven_day_sonnet", "usedPercent": 100 }),
            95.0
        ));
        assert!(!used(
            json!({ "id": "monthly_spend", "usedPercent": 100 }),
            95.0
        ));
        let over = json!({ "id": "seven_day", "usedPercent": 100, "resetsAt": "1970-01-01T00:00:04.000Z" });
        assert!(!used(over, 95.0));

        let google = json!({
            "instanceId": "antigravity",
            "driver": accounts::GOOGLE,
            "enabled": true,
            "installed": true,
            "auth": { "status": "authenticated" },
            "usageLimits": {
                "windows": [
                    { "id": "gemini-5h", "group": "Gemini Models", "usedPercent": 10 },
                    { "id": "3p-5h", "group": "Claude and GPT models", "usedPercent": 100 }
                ]
            }
        });
        assert!(!is_used(&google, "gemini-4-neon-high", 95.0, 5000));
        assert!(is_used(&google, "claude-opus-5-5-high", 95.0, 5000));
    }

    #[test]
    fn the_first_account_with_enough_left_takes_over() {
        let model = |id: &str| json!({ "instanceId": id, "model": "claude-sonnet-5-6" });
        let list = [
            model("a"),
            model("nearly"),
            model("out"),
            model("b"),
            model("c"),
        ];
        let share = |used: u32| json!([{ "id": "five_hour", "usedPercent": used }]);
        let a = ended("a");
        let name = |id: &str| (id.to_owned(), "claude-sonnet-5-6".to_owned());
        let (none, refused) = (
            Refused::new(),
            Refused::from([(name("b"), 6000), (name("c"), 5000)]),
        );
        let all = vec![
            provider("a", share(100)),
            provider("nearly", share(97)),
            provider("out", share(100)),
            provider("b", share(10)),
            provider("c", share(10)),
        ];
        let mut fewer = all.clone();
        fewer[4]["installed"] = json!(false);
        let mut choice = Choice {
            list: &list,
            providers: &all,
            accounts: Vec::new(),
            refused: &none,
            now: 5000,
        };
        let next = |choice: &Choice, of: &Ended, spare| {
            choice
                .next(of, spare)
                .map(|it| text(&it, "instanceId").to_owned())
        };
        assert_eq!(next(&choice, &a, false).as_deref(), Some("b"));
        choice.refused = &refused;
        assert_eq!(
            next(&choice, &a, false).as_deref(),
            Some("c"),
            "b refused a moment ago"
        );
        choice.providers = &fewer;
        assert_eq!(
            next(&choice, &a, false).as_deref(),
            Some("nearly"),
            "better than nothing"
        );
        assert_eq!(next(&choice, &a, true), None);
        choice.providers = &all;
        assert_eq!(
            next(&choice, &ended("other"), true),
            None,
            "not in the list"
        );
    }

    #[test]
    fn a_new_thread_skips_an_account_that_is_nearly_used() {
        let model = |id: &str| json!({ "instanceId": id, "model": "claude-sonnet-5-6" });
        let share = |used: u32| json!([{ "id": "five_hour", "usedPercent": used }]);
        let settings = json!({ "accountPriority": [model("a"), model("b")] });
        let taken = |a: u32, b: u32, settings: &Value| {
            let all = [provider("a", share(a)), provider("b", share(b))];
            let next = for_new_thread(settings, &all, "p", &model("a"))?;
            Some(text(&next, "instanceId").to_owned())
        };
        assert_eq!(taken(50, 10, &settings), None);
        assert_eq!(taken(96, 10, &settings).as_deref(), Some("b"));
        assert_eq!(taken(96, 97, &settings), None, "no better one");
        assert_eq!(taken(100, 97, &settings).as_deref(), Some("b"));
        assert_eq!(taken(100, 10, &json!({})), None, "without a list");
    }

    #[test]
    fn a_thread_goes_on_after_its_reset_only_when_asked() {
        let mut it = ended("a");
        it.reset = Some(9000);
        assert!(!it.is_due(9000));
        it.recovery = json!({ "runId": "r", "resetAt": time::iso(9000), "autoResume": true });
        assert!(it.is_due(9000) && !it.is_due(8999));
        it.at = 9000;
        assert!(!it.is_due(9000));
    }
}
