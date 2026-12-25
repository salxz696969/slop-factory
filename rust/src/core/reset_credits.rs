//! Resets of the plan that were saved up: how many an account has, and spending one. As
//! `claudeResetCredits.ts`, `resetCreditCoordinator.ts` and `consumeResetCredit` of both drivers.
//!
//! The sign-in of Claude is read only when "Usage access" of its account is allowed. It never goes into an error, a
//! log or a file. **Tests must never reach the real service: they give another address.**

use super::accounts::{self, Account};
use super::program::{self, Program};
use super::providers;
use crate::App;
use crate::db::Failure;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::failed;
use crate::time;
use regex::Regex;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

const SERVICE: &str = "https://api.anthropic.com";
const PROGRAM: &str = "cedar_ember";
/// How long Claude's service and Codex may take to spend one.
const SPENDING: Duration = Duration::from_secs(25);
/// The window waits a minute for its answer, so the new look at the limits ends before that.
const LOOKING: Duration = Duration::from_secs(25);

const MALFORMED: &str = "Claude returned a malformed reset credit.";
const NO_LOGIN: &str = "Claude could not read its login.";
const NO_ACCOUNT: &str = "Claude could not read its account.";
const SIGNED_OUT: &str = "Sign in to Claude again to redeem resets.";
const TOO_MANY: &str = "Claude is rate limiting resets. Try again soon.";
const COOLING_DOWN: &str = "Claude resets are cooling down. Try again later.";
const UNCONFIRMED: &str =
    "Claude could not confirm the reset. If you are still limited in a moment, try again.";
const NOT_REDEEMED: &str = "Claude could not redeem the reset.";
const BUSY: &str = "A reset is being used for this sign-in already.";
const NOT_REDEEMED_CODEX: &str = "Codex could not redeem the reset credit.";

/// Why a reset was not spent. When it is not `settled`, nobody knows whether it was, and the next try is the same
/// request again.
#[derive(Debug, PartialEq)]
struct Refusal {
    detail: &'static str,
    settled: bool,
}

const fn settled(detail: &'static str) -> Refusal {
    Refusal {
        detail,
        settled: true,
    }
}

const fn open(detail: &'static str) -> Refusal {
    Refusal {
        detail,
        settled: false,
    }
}

/// The requests of each credit that got no clear answer yet, by the credit.
type Requests = Arc<tokio::sync::Mutex<HashMap<String, String>>>;

/// Accounts with the same sign-in share their credits, so one is spent at a time for each folder with a sign-in.
#[derive(Default)]
pub struct Resets(Mutex<HashMap<PathBuf, Requests>>);

impl Resets {
    fn of(&self, folder: PathBuf) -> Requests {
        let mut all = self.0.lock().unwrap_or_else(|held| held.into_inner());
        all.entry(folder).or_default().clone()
    }

    async fn redeem<F: Future<Output = Result<&'static str, Refusal>>>(
        &self,
        folder: PathBuf,
        credit: &str,
        spend: impl FnOnce(String) -> F,
    ) -> Result<&'static str, Refusal> {
        let requests = self.of(folder);
        // A second click, also in another window, must not spend the next one.
        let Ok(mut requests) = requests.try_lock() else {
            return Err(settled(BUSY));
        };
        let request = requests
            .entry(credit.to_owned())
            .or_insert_with(time::uuid)
            .clone();
        let outcome = spend(request).await;
        if outcome
            .as_ref()
            .map_or_else(|error| error.settled, |_| true)
        {
            requests.remove(credit);
        }
        outcome
    }
}

// --- What Claude has ---

const KINDS: [(&str, &str, &str); 4] = [
    ("session", "5-hour reset", "Refills your 5-hour limit."),
    ("weekly", "Weekly reset", "Refills your weekly limit."),
    (
        "fable",
        "Fable reset",
        "Refills your Fable allowance and gives back what Fable used on your weekly limit. It doesn't reset your whole week.",
    ),
    (
        "full",
        "Full reset",
        "Refills your 5-hour and weekly limits.",
    ),
];

fn is_name(text: &str, most: usize, letters: &str) -> bool {
    let fits =
        |sign: char| sign.is_ascii_digit() || sign.is_ascii_lowercase() || letters.contains(sign);
    (1..=most).contains(&text.len()) && text.chars().all(fits)
}

fn is_grant(id: &str) -> bool {
    is_name(id, 40, "_-")
}

/// A grant as far as it is needed. One with something else in a known place is left out.
struct Grant<'a> {
    id: &'a str,
    left: u64,
    ends: Option<i64>,
    kind: &'static str,
}

fn grant(raw: &Value, now: i64) -> Option<Grant<'_>> {
    static WHOLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2})$")
            .expect("the expression is valid")
    });
    let flag = |name: &str| match &raw[name] {
        Value::Null => Some(false),
        Value::Bool(flag) => Some(*flag),
        _ => None,
    };
    let id = raw["id"].as_str().filter(|id| is_grant(id))?;
    let left = raw["resets_left"].as_u64()?;
    if flag("paused")? || !flag("usable_now")? {
        return None;
    }
    let ends = match &raw["ends_at"] {
        Value::Null => None,
        ends => {
            let ends = ends.as_str().filter(|ends| WHOLE.is_match(ends))?;
            let ends: jiff::Timestamp = ends.parse().ok()?;
            Some(ends.as_millisecond())
                .filter(|ends| *ends > now)?
                .into()
        }
    };
    let clears = raw["clears"].as_array().map_or(&[][..], Vec::as_slice);
    let session = clears.iter().any(|limit| limit == "five_hour");
    let other = clears.iter().any(|limit| limit != "five_hour");
    let kind = match raw["type"].as_str() {
        _ if flag("gives_back_weekly")? => "fable",
        Some("session") => "session",
        Some("weekly") => "weekly",
        Some("full") => "full",
        _ if session && !other => "session",
        _ if other && !session => "weekly",
        _ => "full",
    };
    Some(Grant {
        id,
        left,
        ends,
        kind,
    })
}

/// What the app gets of the credits of Claude. `None` when this account has none to speak of.
fn of_claude(block: &Value, now: i64) -> Option<Value> {
    if block["eligible"] != true {
        return None;
    }
    let grants = block["grants"].as_array().map_or(&[][..], Vec::as_slice);
    let live: Vec<Grant> = grants.iter().filter_map(|raw| grant(raw, now)).collect();
    let Some(next) = live.iter().find(|grant| block["next_grant_id"] == grant.id) else {
        return Some(json!({ "availableCount": 0 }));
    };
    let count =
        |grants: &mut dyn Iterator<Item = &Grant>| grants.map(|grant| grant.left).sum::<u64>();
    let mut options = Vec::new();
    for (kind, label, description) in KINDS {
        let of_kind = || {
            live.iter()
                .filter(|grant| grant.kind == kind && grant.left > 0)
        };
        let Some(first) = of_kind().next() else {
            continue;
        };
        let mut option = json!({
            "creditId": first.id, "label": label, "description": description,
            "availableCount": count(&mut of_kind()),
        });
        if let Some(ends) = first.ends {
            option["expiresAt"] = json!(time::iso(ends));
        }
        options.push(option);
    }
    let mut out = json!({
        "availableCount": count(&mut live.iter()), "nextCreditId": next.id, "options": options,
    });
    if let Some(ends) = next.ends {
        out["nextExpiresAt"] = json!(time::iso(ends));
    }
    Some(out)
}

/// A file of Claude. One that is not there is an empty one.
fn read(file: &Path) -> Option<Value> {
    match std::fs::read_to_string(file) {
        Ok(text) => serde_json::from_str(&text).ok(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(json!({})),
        Err(_) => None,
    }
}

/// The part of the sign-in that the service wants to see. On a Mac it is not in a file.
fn token(folder: &Path) -> Option<Option<String>> {
    if cfg!(target_os = "macos") {
        return Some(None);
    }
    let sign_in = read(&folder.join(".credentials.json"))?;
    let token = sign_in["claudeAiOauth"]["accessToken"]
        .as_str()
        .map(str::trim);
    Some(token.filter(|token| !token.is_empty()).map(str::to_owned))
}

/// The file that names the account. Without a folder of its own it is beside `.claude`, not in it.
fn account_file(account: &Account) -> PathBuf {
    let folder = account.set_home().or_else(std::env::home_dir);
    folder.unwrap_or_default().join(".claude.json")
}

fn agent(time: Duration) -> ureq::Agent {
    let config = ureq::Agent::config_builder().timeout_global(Some(time));
    config
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .into()
}

fn with_headers<B>(
    request: ureq::RequestBuilder<B>,
    token: &str,
    version: &str,
) -> ureq::RequestBuilder<B> {
    request
        .header("authorization", format!("Bearer {token}"))
        .header("anthropic-beta", "oauth-2025-04-20")
        .header(
            "user-agent",
            format!("claude-cli/{version} (external, cli)"),
        )
}

fn ask_claude(service: &str, folder: &Path, version: &str) -> Option<Value> {
    let token = token(folder)??;
    let address = format!("{service}/api/oauth/usage?cedar_ember=1&skip_spend=1");
    let request = agent(Duration::from_secs(10)).get(address);
    let mut answer = with_headers(request, &token, version).call().ok()?;
    let body: Value = answer
        .status()
        .is_success()
        .then(|| answer.body_mut().read_json().ok())??;
    of_claude(&body["cedar_ember"], time::now_ms())
}

/// Whether the person allowed that the sign-in of this account is used for its limits.
fn is_allowed(app: &App, account: &Account) -> bool {
    app.settings.get()["providerInstances"][&account.id]["usageAccess"] == "allowed"
}

/// The credits of a Claude account whose limits were just read, if they may be asked for.
pub async fn look(app: &App, account: &Account, found: &Value) -> Option<Value> {
    let own_token = account.variable("CLAUDE_CODE_OAUTH_TOKEN");
    let own_token = own_token.is_some_and(|token| !token.trim().is_empty());
    let version = found["version"].as_str()?.to_owned();
    let has_limits =
        found["usageLimits"].is_object() && found["usageLimits"]["unavailable"].is_null();
    if own_token || !has_limits || !is_allowed(app, account) {
        return None;
    }
    let folder = account.home_folder();
    let ask = tokio::task::spawn_blocking(move || ask_claude(SERVICE, &folder, &version));
    ask.await.ok()?
}

// --- Spending one ---

struct Claim {
    folder: PathBuf,
    account_file: PathBuf,
    version: String,
    credit: String,
    request: String,
}

fn spend_claude(service: &str, claim: &Claim) -> Result<&'static str, Refusal> {
    if !is_grant(&claim.credit) {
        return Err(settled(MALFORMED));
    }
    let token = token(&claim.folder).ok_or(settled(NO_LOGIN))?;
    let account = read(&claim.account_file).ok_or(settled(NO_ACCOUNT))?;
    let organization = account["oauthAccount"]["organizationUuid"]
        .as_str()
        .map(str::trim);
    // It becomes a part of the address.
    let organization = organization.filter(|id| is_name(&id.to_lowercase(), 64, "-_"));
    let (Some(token), Some(organization)) = (token, organization) else {
        return Err(settled(SIGNED_OUT));
    };
    let address = format!("{service}/api/organizations/{organization}/reset_rate_limits");
    let body = json!({ "program": PROGRAM, "grant_id": claim.credit, "request_id": claim.request });
    let request = with_headers(agent(SPENDING).post(address), &token, &claim.version);
    let mut answer = request.send_json(body).map_err(|_| open(NOT_REDEEMED))?;
    match answer.status().as_u16() {
        429 => return Err(settled(TOO_MANY)),
        401 | 403 => return Err(settled(SIGNED_OUT)),
        200..300 => {}
        _ => return Err(open(NOT_REDEEMED)),
    }
    let answer: Value = answer
        .body_mut()
        .read_json()
        .map_err(|_| open(NOT_REDEEMED))?;
    match answer["result"].as_str() {
        Some("reset") => Ok("reset"),
        Some("not_limited") => Ok("nothingToReset"),
        Some("already_used") => Ok("alreadyRedeemed"),
        Some("ineligible") => Ok("noCredit"),
        Some("cooldown") => Err(settled(COOLING_DOWN)),
        Some("unavailable") => Err(open(UNCONFIRMED)),
        _ => Err(open(NOT_REDEEMED)),
    }
}

async fn ask_codex(account: &Account, request: &str) -> Result<&'static str, Failure> {
    let mut command = program::command(&account.program()?);
    command.args(["app-server", "-c", "thread_unload_delay_secs=0"]);
    account.prepare(&mut command);
    let (running, mut output) = Program::start(command)?;
    let answer = async {
        running.send(&providers::hello());
        providers::wait_for(&mut output, |message| message["id"] == 1).await?;
        running.send(&json!({ "method": "initialized" }));
        let params = json!({ "idempotencyKey": request });
        running.send(
            &json!({ "id": 2, "method": "account/rateLimitResetCredit/consume", "params": params }),
        );
        providers::wait_for(&mut output, |message| message["id"] == 2).await
    };
    let answer = tokio::time::timeout(SPENDING, answer).await;
    running.kill().await;
    let known = ["reset", "nothingToReset", "noCredit", "alreadyRedeemed"];
    let answer = answer??;
    let outcome = known
        .into_iter()
        .find(|outcome| answer["result"]["outcome"] == *outcome);
    outcome.ok_or_else(|| "Codex gave no outcome.".into())
}

/// The credit to spend, if it is one that the app showed.
fn shown(credits: &Value, wanted: Option<&str>, driver: &str) -> Option<String> {
    if credits["availableCount"].as_u64().unwrap_or(0) == 0 {
        return None;
    }
    if driver == accounts::CODEX {
        // Codex takes the next one itself.
        return Some(String::new());
    }
    let Some(wanted) = wanted else {
        return credits["nextCreditId"].as_str().map(str::to_owned);
    };
    let mut options = credits["options"].as_array().into_iter().flatten();
    options
        .find(|option| option["creditId"] == wanted)
        .map(|_| wanted.to_owned())
}

/// Looks at the limits until they are new ones. After a reset the old ones are known to be wrong.
async fn sees_new_limits(app: &App, id: &str, outcome: &str) -> bool {
    let limits = || {
        let seen = app.shared::<super::Core>().providers.all();
        let mut seen = seen
            .into_iter()
            .find(|one| one["instanceId"] == id)
            .unwrap_or_default();
        seen["usageLimits"].take()
    };
    let before = limits()["checkedAt"].take();
    let look = async {
        for pause in [0, 1, 2, 4] {
            tokio::time::sleep(Duration::from_secs(pause)).await;
            providers::look_at_limits(app, id).await;
            let now = limits();
            let is_new =
                now["checkedAt"] != before && now["unavailable"]["reason"] != "probeFailed";
            if outcome != "reset" || is_new {
                return;
            }
        }
        std::future::pending::<()>().await;
    };
    tokio::time::timeout(LOOKING, look).await.is_ok()
}

async fn consume(call: &Call) -> Result<Value, String> {
    let app = &call.app;
    let id = call.text("instanceId");
    let account = accounts::find(app, &id).ok_or("Provider instance not found.")?;
    if !account.enabled {
        return Err("This provider is disabled.".into());
    }
    let core = app.shared::<super::Core>();
    let seen = core
        .providers
        .all()
        .into_iter()
        .find(|one| one["instanceId"] == id.as_str());
    let seen = seen.unwrap_or_default();
    let credits = &seen["usageLimits"]["resetCredits"];
    let nothing = || Ok(json!({ "outcome": "noCredit" }));
    let Some(credit) = shown(credits, call.payload["creditId"].as_str(), account.driver) else {
        return nothing();
    };
    let folder = account.home_folder();
    let outcome = if account.driver == accounts::CLAUDE {
        let Some(version) = seen["version"].as_str().map(str::to_owned) else {
            return nothing();
        };
        if !is_allowed(app, &account) {
            return Err("Allow usage access for this account first.".into());
        }
        let claim = |request| Claim {
            folder: folder.clone(),
            account_file: account_file(&account),
            version,
            credit: credit.clone(),
            request,
        };
        let spend = |request| async {
            let claim = claim(request);
            let spent = tokio::task::spawn_blocking(move || spend_claude(SERVICE, &claim));
            spent.await.unwrap_or(Err(open(NOT_REDEEMED)))
        };
        core.resets.redeem(folder.clone(), &credit, spend).await
    } else {
        let spend = |request: String| async move {
            ask_codex(&account, &request)
                .await
                .map_err(|_| open(NOT_REDEEMED_CODEX))
        };
        core.resets.redeem(folder, &credit, spend).await
    };
    let outcome = outcome.map_err(|refusal| refusal.detail.to_owned())?;
    let mut answer = json!({ "outcome": outcome });
    if !sees_new_limits(app, &id, outcome).await && outcome == "reset" {
        answer["warning"] = json!(
            "The reset was applied, but the new limits could not be read yet. Refresh to check."
        );
    }
    Ok(answer)
}

pub fn register(registry: &mut Registry) {
    // It goes to its end also when the window closes, so that the answer is known.
    registry.lasting(
        "provider.consumeResetCredit",
        "providers:manage",
        |call| async move {
            let outcome: Outcome = Ok(consume(&call)
                .await
                .map(|answer| answer.to_string())
                .map_err(|detail| {
                    failed(json!({
                        "_tag": "ProviderSetupError", "instanceId": call.payload["instanceId"],
                        "operation": "consume-reset-credit", "detail": detail,
                    }))
                }));
            outcome
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    const NOW: i64 = 1_800_000_000_000;

    #[test]
    fn grants_are_grouped_by_what_they_refill() {
        let grant = |id: &str, more: Value| {
            let mut grant = json!({ "id": id, "resets_left": 1, "usable_now": true });
            super::super::turn::merge(&mut grant, &more);
            grant
        };
        let block = json!({ "eligible": true, "next_grant_id": "b", "grants": [
            grant("a", json!({ "clears": ["five_hour"], "ends_at": "2027-02-01T00:00:00Z", "resets_left": 2 })),
            grant("b", json!({ "type": "weekly", "ends_at": "2027-03-01T00:00:00+01:00" })),
            grant("c", json!({ "type": "session" })),
            grant("d", json!({ "gives_back_weekly": true })),
            grant("old", json!({ "ends_at": "2020-01-01T00:00:00Z" })),
            grant("paused", json!({ "paused": true })),
            grant("later", json!({ "usable_now": false })),
            grant("odd", json!({ "resets_left": "3" })),
            grant("no such day", json!({})),
            grant("day", json!({ "ends_at": "2027-02-31T00:00:00Z" })),
        ]});
        let credits = of_claude(&block, NOW).unwrap();
        assert_eq!(credits["availableCount"], 5);
        assert_eq!(credits["nextCreditId"], "b");
        assert_eq!(credits["nextExpiresAt"], "2027-02-28T23:00:00.000Z");
        let of = |option: &Value| {
            (
                option["label"].as_str().unwrap().to_owned(),
                option["availableCount"].as_u64().unwrap(),
            )
        };
        let options: Vec<_> = credits["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(of)
            .collect();
        let wanted = [("5-hour reset", 3), ("Weekly reset", 1), ("Fable reset", 1)];
        assert_eq!(
            options,
            wanted.map(|(name, count)| (name.to_owned(), count))
        );
        assert_eq!(of_claude(&json!({ "eligible": false }), NOW), None);
        assert_eq!(
            of_claude(&json!({ "eligible": true }), NOW).unwrap()["availableCount"],
            0
        );
        assert_eq!(
            shown(&credits, Some("a"), "claudeAgent").as_deref(),
            Some("a")
        );
        assert_eq!(shown(&credits, None, "claudeAgent").as_deref(), Some("b"));
        assert_eq!(
            shown(&credits, Some("c"), "claudeAgent"),
            None,
            "it was not shown"
        );
        assert_eq!(shown(&json!({ "availableCount": 0 }), None, "codex"), None);
    }

    /// Stands in for the service of Claude: gives these answers, one after another, and says what it was asked.
    fn service(
        answers: Vec<(u16, &'static str)>,
    ) -> (String, std::thread::JoinHandle<Vec<(String, String)>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for (status, body) in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut head, mut length) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(size) = line.to_lowercase().strip_prefix("content-length:") {
                        length = size.trim().parse().unwrap();
                    }
                    head.push_str(&line);
                }
                let mut said = vec![0; length];
                reader.read_exact(&mut said).unwrap();
                asked.push((head, String::from_utf8(said).unwrap()));
                // Status 0 stands for a connection that ends without an answer.
                if status > 0 {
                    let head = format!(
                        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\nconnection: close"
                    );
                    write!(
                        stream,
                        "{head}\r\ncontent-length: {}\r\n\r\n{body}",
                        body.len()
                    )
                    .unwrap();
                }
            }
            asked
        });
        (address, handle)
    }

    fn signed_in(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("slop-factory-resets-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let write = |file: &str, value: Value| {
            std::fs::write(folder.join(file), value.to_string()).unwrap()
        };
        write(
            ".credentials.json",
            json!({ "claudeAiOauth": { "accessToken": " secret-token " } }),
        );
        write(
            ".claude.json",
            json!({ "oauthAccount": { "organizationUuid": "0a1b-2c" } }),
        );
        folder
    }

    #[tokio::test]
    async fn an_unclear_answer_is_asked_again_with_the_same_request_and_a_clear_one_is_not() {
        let folder = signed_in("requests");
        let answers = vec![
            (0, ""),
            (200, r#"{"result":"unavailable"}"#),
            (500, "{}"),
            (200, r#"{"result":"reset"}"#),
            (200, r#"{"result":"cooldown"}"#),
            (429, "{}"),
            (401, "{}"),
            (200, r#"{"result":"already_used"}"#),
        ];
        let (address, handle) = service(answers);
        let resets = Resets::default();
        let mut said = Vec::new();
        for _ in 0..8 {
            let claim = |request| Claim {
                folder: folder.clone(),
                account_file: folder.join(".claude.json"),
                version: "2.1.301".into(),
                credit: "weekly_1".into(),
                request,
            };
            let address = &address;
            let spend = |request| async move { spend_claude(address, &claim(request)) };
            said.push(resets.redeem(folder.clone(), "weekly_1", spend).await);
        }
        let wanted = [
            Err(open(NOT_REDEEMED)),
            Err(open(UNCONFIRMED)),
            Err(open(NOT_REDEEMED)),
            Ok("reset"),
            Err(settled(COOLING_DOWN)),
            Err(settled(TOO_MANY)),
            Err(settled(SIGNED_OUT)),
            Ok("alreadyRedeemed"),
        ];
        assert_eq!(said, wanted);
        assert!(!format!("{said:?}").contains("secret"));
        let asked = handle.join().unwrap();
        let request = |place: usize| {
            let body: Value = serde_json::from_str(&asked[place].1).unwrap();
            assert_eq!(
                (&body["program"], &body["grant_id"]),
                (&json!(PROGRAM), &json!("weekly_1"))
            );
            body["request_id"].as_str().unwrap().to_owned()
        };
        let all: Vec<String> = (0..8).map(request).collect();
        assert!(all[..4].iter().all(|id| *id == all[0]), "{all:?}");
        let later: std::collections::HashSet<_> = all[3..].iter().collect();
        assert_eq!(later.len(), 5, "each clear answer ends its request");
        let head = asked[0].0.to_lowercase();
        assert!(
            head.starts_with("post /api/organizations/0a1b-2c/reset_rate_limits "),
            "{head}"
        );
        assert!(head.contains("authorization: bearer secret-token\r\n"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_credits_are_read_with_the_sign_in_of_the_folder() {
        let folder = signed_in("read");
        let body = r#"{"cedar_ember":{"eligible":true,"next_grant_id":"g","grants":[{"id":"g","resets_left":1,"usable_now":true}]}}"#;
        let (address, handle) = service(vec![(200, body), (403, "{}")]);
        assert_eq!(
            ask_claude(&address, &folder, "2").unwrap()["availableCount"],
            1
        );
        assert_eq!(ask_claude(&address, &folder, "2"), None);
        assert!(
            handle.join().unwrap()[0]
                .0
                .starts_with("GET /api/oauth/usage?cedar_ember=1&skip_spend=1 ")
        );
        // Without a sign-in nothing is asked at all.
        std::fs::remove_file(folder.join(".credentials.json")).unwrap();
        assert_eq!(ask_claude("http://127.0.0.1:1", &folder, "2"), None);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[tokio::test]
    async fn one_at_a_time_is_spent_for_a_folder() {
        let resets = Resets::default();
        let spend = |_| async {
            tokio::task::yield_now().await;
            Ok("reset")
        };
        let one = |folder: &str| resets.redeem(PathBuf::from(folder), "x", spend);
        let (first, second, other) = tokio::join!(one("a"), one("a"), one("b"));
        assert_eq!(
            (first, second, other),
            (Ok("reset"), Err(settled(BUSY)), Ok("reset"))
        );
        assert_eq!(one("a").await, Ok("reset"));
    }
}
