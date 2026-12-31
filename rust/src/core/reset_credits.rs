//! Resets of the usage limits that a plan has saved up: how many Claude has, and spending one. As
//! `claudeResetCredits.ts`, `resetCreditCoordinator.ts` and `consumeResetCredit` of both drivers.
//!
//! The sign-in of Claude is read only with "Usage access". Its token goes to Claude and nowhere else:
//! no error, log or topic repeats it, or what Claude or the system said about it.

use super::accounts::{self, Account, CLAUDE};
use super::runs::text;
use super::{providers, signin};
use crate::App;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::failed;
use crate::time;
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

const SERVICE: &str = "https://api.anthropic.com";
const READ_LIMIT: Duration = Duration::from_secs(10);
const CLAIM_LIMIT: Duration = Duration::from_secs(25);
const CODEX_LIMIT: Duration = Duration::from_secs(20);
/// The new look at the limits after a reset.
const LOOK_LIMIT: Duration = Duration::from_secs(25);
const LONGEST_ANSWER: u64 = 1024 * 1024;

/// Why nothing was reset.
#[derive(Debug, PartialEq)]
struct Refusal {
    words: &'static str,
    /// It is certain that nothing was spent. Otherwise the next try is the same request again.
    settled: bool,
}

const fn settled(words: &'static str) -> Refusal {
    Refusal {
        words,
        settled: true,
    }
}

const fn open(words: &'static str) -> Refusal {
    Refusal {
        words,
        settled: false,
    }
}

const MALFORMED: Refusal = settled("Claude returned a malformed reset credit.");
const LOGIN_UNREADABLE: Refusal = settled("Claude could not read its login.");
const ACCOUNT_UNREADABLE: Refusal = settled("Claude could not read its account.");
const SIGNED_OUT: Refusal = settled("Sign in to Claude again to redeem resets.");
const RATE_LIMITED: Refusal = settled("Claude is rate limiting resets. Try again soon.");
const COOLING_DOWN: Refusal = settled("Claude resets are cooling down. Try again later.");
const UNCONFIRMED: Refusal =
    open("Claude could not confirm the reset. If you are still limited in a moment, try again.");
const FAILED: Refusal = open("Claude could not redeem the reset.");
const BUSY: Refusal = settled("A reset is being used for this sign-in already.");
const CODEX_FAILED: Refusal = open("Codex could not redeem the reset credit.");

type Outcomes = Result<&'static str, Refusal>;

/// The requests that got no clear answer yet, by the credit. Who holds them redeems.
type Pending = Arc<tokio::sync::Mutex<HashMap<String, String>>>;

/// By the folder of a sign-in, because accounts that share one share its credits.
#[derive(Default)]
pub struct Redemptions {
    all: Mutex<HashMap<PathBuf, Pending>>,
}

impl Redemptions {
    async fn redeem(
        &self,
        folder: &Path,
        credit: &str,
        consume: impl AsyncFnOnce(String) -> Outcomes,
    ) -> Result<&'static str, &'static str> {
        let one = {
            let mut all = self.all.lock().unwrap_or_else(|held| held.into_inner());
            all.entry(folder.to_owned()).or_default().clone()
        };
        // A second click, also in another window, must not wait and then spend the next one.
        let Ok(mut pending) = one.try_lock() else {
            return Err(BUSY.words);
        };
        let id = pending
            .entry(credit.to_owned())
            .or_insert_with(time::uuid)
            .clone();
        let outcome = consume(id).await;
        if !matches!(&outcome, Err(refusal) if !refusal.settled) {
            pending.remove(credit);
        }
        outcome.map_err(|refusal| refusal.words)
    }
}

// --- Claude ---

/// As Claude Code groups them, in the order in which they are shown.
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

struct Grant {
    id: String,
    left: u64,
    ends: Option<i64>,
    kind: &'static str,
}

fn is_name(name: &str, longest: usize, capitals: bool) -> bool {
    let fits = |letter: char| {
        letter.is_ascii_digit()
            || letter.is_ascii_lowercase()
            || (capitals && letter.is_ascii_uppercase())
            || matches!(letter, '_' | '-')
    };
    (1..=longest).contains(&name.len()) && name.chars().all(fits)
}

fn is_grant_id(id: &str) -> bool {
    is_name(id, 40, false)
}

/// A reset that can be spent now. What is not as expected is left out.
fn grant(raw: &Value, now: i64) -> Option<Grant> {
    static WHOLE_TIME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2})$")
            .expect("the expression is valid")
    });
    let flag = |name: &str| match raw.get(name) {
        None => Some(false),
        Some(value) => value.as_bool(),
    };
    let id = raw["id"].as_str().filter(|id| is_grant_id(id))?;
    let left = raw["resets_left"].as_u64()?;
    let (paused, usable, weekly) = (
        flag("paused")?,
        flag("usable_now")?,
        flag("gives_back_weekly")?,
    );
    let ends = match &raw["ends_at"] {
        Value::Null => None,
        at => {
            let at = at.as_str().filter(|at| WHOLE_TIME.is_match(at))?;
            let at: jiff::Timestamp = at.parse().ok()?;
            Some(at.as_millisecond()).filter(|at| *at > now)
        }
    };
    if paused || !usable || (ends.is_none() && !raw["ends_at"].is_null()) {
        return None;
    }
    let clears = match raw.get("clears") {
        None => &[][..],
        Some(clears) => clears.as_array()?,
    };
    let session = clears.iter().any(|limit| limit == "five_hour");
    let other = clears.iter().any(|limit| limit != "five_hour");
    let kind = match raw["type"].as_str() {
        _ if weekly => "fable",
        Some("session") => "session",
        Some("weekly") => "weekly",
        Some("full") => "full",
        _ if session && !other => "session",
        _ if other && !session => "weekly",
        _ => "full",
    };
    Some(Grant {
        id: id.to_owned(),
        left,
        ends,
        kind,
    })
}

/// What Claude says about its resets, in the words of the app. `None` for an account without them.
fn credits(block: &Value, now: i64) -> Option<Value> {
    if block["eligible"] != true {
        return None;
    }
    let grants = block["grants"].as_array().into_iter().flatten();
    let grants: Vec<Grant> = grants.filter_map(|raw| grant(raw, now)).collect();
    let next = grants
        .iter()
        .find(|grant| block["next_grant_id"] == grant.id.as_str());
    let Some(next) = next else {
        return Some(json!({ "availableCount": 0 }));
    };
    let mut options = Vec::new();
    for (kind, label, description) in KINDS {
        let mut of_kind = grants.iter().filter(|it| it.kind == kind && it.left > 0);
        let Some(first) = of_kind.next() else {
            continue;
        };
        let left = first.left + of_kind.map(|grant| grant.left).sum::<u64>();
        let mut option = json!({
            "creditId": first.id, "label": label, "description": description, "availableCount": left,
        });
        if let Some(ends) = first.ends {
            option["expiresAt"] = json!(time::iso(ends));
        }
        options.push(option);
    }
    let mut out = json!({ "availableCount": grants.iter().map(|grant| grant.left).sum::<u64>() });
    if let Some(ends) = next.ends {
        out["nextExpiresAt"] = json!(time::iso(ends));
    }
    out["nextCreditId"] = json!(next.id);
    out["options"] = json!(options);
    Some(out)
}

/// A file of Claude. One that is not there is empty.
fn read_json(file: &Path) -> Option<Value> {
    match std::fs::read(file) {
        Ok(bytes) => serde_json::from_slice(&bytes).ok(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(json!({})),
        Err(_) => None,
    }
}

/// Where Claude keeps the sign-in of an account, and what it knows about the account. Without a
/// folder of its own the second one is beside the folder and not inside.
struct Place {
    folder: PathBuf,
    account: PathBuf,
}

impl Place {
    fn of(account: &Account) -> Self {
        let folder = account.home_folder();
        let beside = match account.set_home() {
            Some(_) => folder.clone(),
            None => std::env::home_dir().unwrap_or_default(),
        };
        Place {
            account: beside.join(".claude.json"),
            folder,
        }
    }

    /// On macOS it is in the keychain, unless Claude could not use that.
    fn token(&self) -> Option<Option<String>> {
        let mut saved = read_json(&self.folder.join(".credentials.json"))?;
        if saved["claudeAiOauth"].is_null() && cfg!(all(target_os = "macos", not(test))) {
            let found = crate::keychain::read(&self.keychain_name());
            saved = serde_json::from_str(&found.unwrap_or_default()).unwrap_or_default();
        }
        let token = text(&saved["claudeAiOauth"], "accessToken").trim();
        Some((!token.is_empty()).then(|| token.to_owned()))
    }
}

impl Place {
    /// The name that Claude Code gives its entry: one for the usual folder, and one for each other.
    fn keychain_name(&self) -> String {
        const USUAL: &str = "Claude Code-credentials";
        if self.account.parent() != Some(&*self.folder) {
            return USUAL.to_owned();
        }
        let digest = Sha256::digest(self.folder.to_string_lossy().as_bytes());
        format!("{USUAL}-{}", &crate::assets::hex(&digest)[..8])
    }
}

/// Never follows to another address, so that the token stays with Claude.
fn agent(limit: Duration) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(limit))
        .max_redirects(0)
        .http_status_as_error(false);
    #[cfg(test)]
    let config = config.proxy(None);
    config.build().into()
}

fn signed<B>(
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

fn body(mut answer: ureq::http::Response<ureq::Body>) -> Option<Value> {
    if !answer.status().is_success() {
        return None;
    }
    let body = answer.body_mut().with_config().limit(LONGEST_ANSWER);
    body.read_json().ok()
}

fn read(service: &str, place: &Place, version: &str) -> Option<Value> {
    let token = place.token()??;
    let address = format!("{service}/api/oauth/usage?cedar_ember=1&skip_spend=1");
    let request = signed(agent(READ_LIMIT).get(address), &token, version);
    credits(&body(request.call().ok()?)?["cedar_ember"], time::now_ms())
}

/// `request` is the same for every try of one redemption, so that it is spent only once.
fn claim(service: &str, place: &Place, version: &str, grant: &str, request: &str) -> Outcomes {
    if !is_grant_id(grant) || !is_name(request, 64, true) {
        return Err(MALFORMED);
    }
    let token = place.token().ok_or(LOGIN_UNREADABLE)?;
    let known = read_json(&place.account).ok_or(ACCOUNT_UNREADABLE)?;
    let organization = text(&known["oauthAccount"], "organizationUuid").trim();
    let (Some(token), true) = (token, is_name(organization, 100, true)) else {
        return Err(SIGNED_OUT);
    };
    let address = format!("{service}/api/organizations/{organization}/reset_rate_limits");
    let answer = signed(agent(CLAIM_LIMIT).post(address), &token, version).send_json(json!({
        "program": "cedar_ember", "grant_id": grant, "request_id": request,
    }));
    let answer = answer.map_err(|_| FAILED)?;
    match answer.status().as_u16() {
        429 => return Err(RATE_LIMITED),
        401 | 403 => return Err(SIGNED_OUT),
        _ => {}
    }
    let answer = body(answer).ok_or(FAILED)?;
    match text(&answer, "result") {
        "reset" => Ok("reset"),
        "not_limited" => Ok("nothingToReset"),
        "already_used" => Ok("alreadyRedeemed"),
        "ineligible" => Ok("noCredit"),
        "cooldown" => Err(COOLING_DOWN),
        "unavailable" => Err(UNCONFIRMED),
        _ => Err(FAILED),
    }
}

/// Whether the person let the app read the sign-in of this account.
fn has_access(settings: &Value, account: &Account) -> bool {
    settings["providerInstances"][&account.id]["usageAccess"] == "allowed"
}

/// The resets of a Claude account, for its limits. `None` without the access to its sign-in, and when
/// another sign-in than the saved one is in use.
pub async fn of_claude(app: &App, account: &Account, version: Option<&str>) -> Option<Value> {
    let elsewhere = account
        .variable("CLAUDE_CODE_OAUTH_TOKEN")
        .is_some_and(|token| !token.trim().is_empty());
    if account.driver != CLAUDE || elsewhere || !has_access(&app.settings.get(), account) {
        return None;
    }
    let (place, version) = (Place::of(account), version?.to_owned());
    let read = tokio::task::spawn_blocking(move || read(SERVICE, &place, &version));
    read.await.ok().flatten()
}

// --- Both ---

/// The reset to spend: the wanted one if it is shown, else the next one. `None` when there is none.
fn shown_credit(provider: &Value, wanted: Option<&str>) -> Option<String> {
    let credits = &provider["usageLimits"]["resetCredits"];
    if credits["availableCount"].as_u64().unwrap_or(0) == 0 {
        return None;
    }
    if provider["driver"] != CLAUDE {
        return Some(String::new());
    }
    let Some(wanted) = wanted else {
        return credits["nextCreditId"].as_str().map(str::to_owned);
    };
    let mut options = credits["options"].as_array().into_iter().flatten();
    let shown = options.any(|option| option["creditId"] == wanted);
    shown.then(|| wanted.to_owned())
}

async fn consume(app: &App, id: &str, wanted: Option<&str>) -> Result<&'static str, String> {
    let account = accounts::find(app, id).ok_or("Provider instance not found.")?;
    if !account.enabled {
        return Err("This provider is disabled.".to_owned());
    }
    let is_claude = account.driver == CLAUDE;
    if is_claude && !has_access(&app.settings.get(), &account) {
        return Err("Allow \"Usage access\" for this account in Settings first.".to_owned());
    }
    let provider = providers::one(app, id);
    let Some(credit) = shown_credit(&provider, wanted) else {
        return Ok("noCredit");
    };
    let redemptions = app.shared::<Redemptions>();
    let folder = account.home_folder();
    let outcome = if is_claude {
        let Some(version) = provider["version"].as_str().map(str::to_owned) else {
            return Ok("noCredit");
        };
        let place = Place::of(&account);
        let grant = credit.clone();
        let consume = async |request: String| {
            let claim = move || claim(SERVICE, &place, &version, &grant, &request);
            tokio::task::spawn_blocking(claim)
                .await
                .unwrap_or(Err(FAILED))
        };
        redemptions.redeem(&folder, &credit, consume).await?
    } else {
        let consume = async |request: String| {
            let work = signin::ask_codex(
                &account,
                "account/rateLimitResetCredit/consume",
                json!({ "idempotencyKey": request }),
            );
            let answer = tokio::time::timeout(CODEX_LIMIT, work).await;
            let answer = answer.ok().and_then(Result::ok).ok_or(CODEX_FAILED)?;
            let known = ["reset", "nothingToReset", "noCredit", "alreadyRedeemed"];
            let outcome = known.into_iter().find(|known| answer["outcome"] == *known);
            outcome.ok_or(CODEX_FAILED)
        };
        redemptions.redeem(&folder, &credit, consume).await?
    };
    let look = look_afterwards(app, &account, outcome);
    let sees = tokio::time::timeout(LOOK_LIMIT, look).await;
    if sees.unwrap_or(outcome != "reset") {
        return Ok(outcome);
    }
    let name = if is_claude { "Claude" } else { "Codex" };
    Err(format!(
        "The reset was applied, but {name} could not confirm the new limits. Refresh to check."
    ))
}

/// Looks at the limits of all accounts with this sign-in. After a reset the old ones are surely wrong,
/// so it tries again for some seconds. Gives whether the new ones are there.
async fn look_afterwards(app: &App, account: &Account, outcome: &str) -> bool {
    let checked = || providers::one(app, &account.id)["usageLimits"]["checkedAt"].take();
    let before = checked();
    let mut wait = Duration::from_secs(1);
    for last in [false, false, false, true] {
        providers::look_at_limits(app, account.driver, &account.home_folder()).await;
        if outcome != "reset" || checked() != before {
            return true;
        }
        if !last {
            tokio::time::sleep(wait).await;
            wait *= 2;
        }
    }
    false
}

pub fn register(registry: &mut Registry) {
    registry.share(Arc::new(Redemptions::default()));
    // It goes to its end when the window closes, because a reset may be spent by then.
    registry.lasting(
        "provider.consumeResetCredit",
        "providers:manage",
        |call| async move { answer(&call).await },
    );
}

async fn answer(call: &Call) -> Outcome {
    let id = call.text("instanceId");
    let outcome = consume(&call.app, &id, call.payload["creditId"].as_str()).await;
    Ok(outcome
        .map(|outcome| json!({ "outcome": outcome }).to_string())
        .map_err(|detail| {
            failed(json!({
                "_tag": "ProviderSetupError", "instanceId": id,
                "operation": "consume-reset-credit", "detail": detail,
            }))
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    /// A stand-in for the service of Claude, with these answers in this order. Gives its address and,
    /// at the end, what it was asked.
    fn service(
        answers: Vec<(u16, Value)>,
    ) -> (String, std::thread::JoinHandle<Vec<(String, Value)>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let work = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for (status, answer) in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut head, mut size) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(length) = line.to_lowercase().strip_prefix("content-length:") {
                        size = length.trim().parse().unwrap();
                    }
                    head += &line;
                }
                let mut body = vec![0; size];
                reader.read_exact(&mut body).unwrap();
                asked.push((head, serde_json::from_slice(&body).unwrap_or_default()));
                let answer = answer.to_string();
                let length = answer.len();
                write!(stream, "HTTP/1.1 {status} X\r\nlocation: http://127.0.0.1:1/\r\ncontent-type: application/json\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{answer}").unwrap();
            }
            asked
        });
        (address, work)
    }

    struct Home(PathBuf);

    impl Home {
        fn new() -> (Self, Place) {
            let folder = std::env::temp_dir().join(format!("slop-reset-{}", time::uuid()));
            std::fs::create_dir(&folder).unwrap();
            let write = |name: &str, text: Value| {
                std::fs::write(folder.join(name), text.to_string()).unwrap();
            };
            write(
                ".credentials.json",
                json!({ "claudeAiOauth": { "accessToken": "s3cret" } }),
            );
            write(
                ".claude.json",
                json!({ "oauthAccount": { "organizationUuid": "org-1" } }),
            );
            let account = folder.join(".claude.json");
            let place = Place {
                folder: folder.clone(),
                account,
            };
            (Home(folder), place)
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const NOW: i64 = 1_790_000_000_000;

    #[test]
    fn each_kind_of_reset_is_offered_by_its_own_grant() {
        let grant = |more: Value| {
            let mut grant = json!({ "id": "a", "resets_left": 1, "usable_now": true });
            super::super::merge_fields(&mut grant, &more);
            grant
        };
        let block = json!({ "eligible": true, "next_grant_id": "weekly_a", "grants": [
            grant(json!({ "id": "weekly_a", "clears": ["seven_day"], "ends_at": "2026-12-10T22:00:00Z" })),
            grant(json!({ "id": "fable_a", "gives_back_weekly": true, "ends_at": "2027-03-09T07:59:00Z" })),
            grant(json!({ "id": "fable_b", "gives_back_weekly": true, "type": "weekly" })),
            grant(json!({ "id": "session_a", "type": "session" })),
            grant(json!({ "id": "spent", "clears": ["seven_day"], "resets_left": 0 })),
            // None of these can be spent.
            grant(json!({ "id": "over", "ends_at": "2020-01-01T00:00:00Z" })),
            grant(json!({ "id": "no_such_day", "ends_at": "2027-02-30T00:00:00Z" })),
            grant(json!({ "id": "paused", "paused": true })),
            grant(json!({ "id": "later", "usable_now": false })),
            grant(json!({ "id": "../x" })),
            grant(json!({ "id": "odd", "paused": "no" })),
        ]});
        let shown = credits(&block, NOW).unwrap();
        let options = shown["options"].as_array().unwrap();
        let options: Vec<_> = options
            .iter()
            .map(|it| {
                (
                    text(it, "creditId"),
                    text(it, "label"),
                    it["availableCount"].as_u64().unwrap(),
                )
            })
            .collect();
        let wanted = [
            ("session_a", "5-hour reset", 1),
            ("weekly_a", "Weekly reset", 1),
            ("fable_a", "Fable reset", 2),
        ];
        assert_eq!(options, wanted);
        assert_eq!(
            (&shown["availableCount"], &shown["nextExpiresAt"]),
            (&json!(4), &json!("2026-12-10T22:00:00.000Z"))
        );
        assert_eq!(credits(&json!({ "eligible": false }), NOW), None);
        let none = json!({ "eligible": true, "grants": [grant(json!({}))] });
        assert_eq!(credits(&none, NOW), Some(json!({ "availableCount": 0 })));

        let provider = json!({ "driver": CLAUDE, "version": "2.1.0", "usageLimits": { "resetCredits": shown } });
        let chosen = |wanted| shown_credit(&provider, wanted);
        assert_eq!(chosen(None).as_deref(), Some("weekly_a"));
        assert_eq!(chosen(Some("fable_a")).as_deref(), Some("fable_a"));
        assert_eq!(chosen(Some("fable_b")), None, "only what was shown");
        let codex = |count| json!({ "driver": "codex", "usageLimits": { "resetCredits": { "availableCount": count } } });
        assert!(shown_credit(&codex(1), None).is_some() && shown_credit(&codex(0), None).is_none());
    }

    #[test]
    fn claude_is_asked_as_its_own_program_asks() {
        let (_home, place) = Home::new();
        let grant = json!({ "id": "a", "resets_left": 2, "usable_now": true });
        let block = json!({ "eligible": true, "next_grant_id": "a", "grants": [grant] });
        let (address, asked) = service(vec![
            (200, json!({ "cedar_ember": block })),
            (200, json!({ "result": "reset" })),
        ]);
        assert_eq!(
            read(&address, &place, "2.1.0").unwrap()["availableCount"],
            2
        );
        assert_eq!(claim(&address, &place, "2.1.0", "a", "r-1"), Ok("reset"));
        let asked = asked.join().unwrap();
        for (head, _) in &asked {
            let head = head.to_lowercase();
            assert!(head.contains("authorization: bearer s3cret\r\n"));
            assert!(head.contains("anthropic-beta: oauth-2025-04-20\r\n"));
            assert!(head.contains("user-agent: claude-cli/2.1.0 (external, cli)\r\n"));
        }
        assert!(
            asked[0]
                .0
                .starts_with("GET /api/oauth/usage?cedar_ember=1&skip_spend=1 ")
        );
        assert!(
            asked[1]
                .0
                .starts_with("POST /api/organizations/org-1/reset_rate_limits ")
        );
        let body = json!({ "program": "cedar_ember", "grant_id": "a", "request_id": "r-1" });
        assert_eq!(asked[1].1, body);
    }

    #[test]
    fn every_answer_of_claude_is_an_outcome_or_a_reason() {
        let (_home, place) = Home::new();
        let result = |result: &str| (200, json!({ "result": result }));
        for (answer, wanted) in [
            (result("not_limited"), Ok("nothingToReset")),
            (result("already_used"), Ok("alreadyRedeemed")),
            (result("ineligible"), Ok("noCredit")),
            (result("cooldown"), Err(COOLING_DOWN)),
            (result("unavailable"), Err(UNCONFIRMED)),
            (result("something new"), Err(FAILED)),
            ((429, json!({})), Err(RATE_LIMITED)),
            ((401, json!({})), Err(SIGNED_OUT)),
            ((500, json!({})), Err(FAILED)),
            // The token does not go along to another address.
            ((302, json!({})), Err(FAILED)),
        ] {
            let (address, _asked) = service(vec![answer]);
            assert_eq!(claim(&address, &place, "2", "a", "r"), wanted);
        }
        let nowhere = "http://127.0.0.1:1";
        assert_eq!(claim(nowhere, &place, "2", "a", "r"), Err(FAILED));
        assert_eq!(claim(nowhere, &place, "2", "A/b", "r"), Err(MALFORMED));
        std::fs::remove_file(&place.account).unwrap();
        assert_eq!(claim(nowhere, &place, "2", "a", "r"), Err(SIGNED_OUT));
        std::fs::write(place.folder.join(".credentials.json"), "{ s3cret").unwrap();
        assert_eq!(claim(nowhere, &place, "2", "a", "r"), Err(LOGIN_UNREADABLE));
        assert_eq!(read(nowhere, &place, "2"), None);
    }

    #[test]
    fn each_folder_of_claude_has_its_own_entry_in_the_keychain() {
        let place = |folder: &str, account: &str| Place {
            folder: folder.into(),
            account: account.into(),
        };
        let usual = place("/Users/me/.claude", "/Users/me/.claude.json");
        assert_eq!(usual.keychain_name(), "Claude Code-credentials");
        let own = place("/tmp/work", "/tmp/work/.claude.json").keychain_name();
        let end = own.strip_prefix("Claude Code-credentials-").unwrap();
        assert!(end.len() == 8 && end.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }

    #[tokio::test]
    async fn a_reset_without_a_clear_answer_is_the_same_request_again() {
        let redemptions = Redemptions::default();
        let seen = Mutex::new(Vec::new());
        let ask = async |folder: &str, outcome: Outcomes| {
            let consume = async |id: String| {
                seen.lock().unwrap().push(id);
                outcome
            };
            redemptions.redeem(Path::new(folder), "w", consume).await
        };
        assert_eq!(ask("a", Err(FAILED)).await, Err(FAILED.words));
        assert_eq!(ask("a", Err(UNCONFIRMED)).await, Err(UNCONFIRMED.words));
        assert_eq!(ask("b", Ok("reset")).await, Ok("reset"));
        assert_eq!(ask("a", Ok("alreadyRedeemed")).await, Ok("alreadyRedeemed"));
        assert_eq!(ask("a", Err(COOLING_DOWN)).await, Err(COOLING_DOWN.words));
        assert_eq!(ask("a", Ok("reset")).await, Ok("reset"));
        let seen = seen.lock().unwrap();
        assert!(seen[0] == seen[1] && seen[1] == seen[3], "no clear answer");
        assert!(seen[0] != seen[2] && seen[3] != seen[4] && seen[4] != seen[5]);
    }

    #[tokio::test]
    async fn a_second_click_spends_nothing() {
        let redemptions = Redemptions::default();
        let seen = Mutex::new(Vec::new());
        let consume = async |id: String| {
            seen.lock().unwrap().push(id);
            tokio::time::sleep(Duration::from_millis(20)).await;
            Err(FAILED)
        };
        let folder = Path::new("a");
        let both = tokio::join!(
            redemptions.redeem(folder, "w", consume),
            redemptions.redeem(folder, "w", consume)
        );
        assert_eq!(both, (Err(FAILED.words), Err(BUSY.words)));
        // Another credit is another request, and the first one is still the same.
        for credit in ["f", "w"] {
            let _ = redemptions.redeem(folder, credit, consume).await;
        }
        let seen = seen.lock().unwrap();
        assert!(seen.len() == 3 && seen[0] == seen[2] && seen[0] != seen[1]);
    }
}
