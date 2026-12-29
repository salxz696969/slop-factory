//! What agents do with the in-app browser. The page is in a window of the app; this decides the steps, and
//! the window passes each one on to the page (`previews.rs`). The original drives a browser of its own.

use super::access::calling_thread;
use super::tools::{Answer, Refusal, ToolCall, refuse};
use crate::previews::Tabs;
use crate::registry::{Call, Registry};
use crate::time;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};

const USUAL: Duration = Duration::from_secs(15);
const STEP: Duration = Duration::from_millis(100);
const MOST_VALUE: usize = 64 * 1024;
const PAGE: &str = include_str!("page.js");

struct Page {
    tabs: Arc<Tabs>,
    id: String,
    end: Instant,
    /// The account of the agent, so that the window can say who uses the tab. Null for the command line.
    account: Value,
}

pub(super) fn register_cli(registry: &mut Registry) {
    registry.method("slop.browser", "preview:operate", |call| async move {
        match cli_browser(&call).await {
            Ok(result) => Ok(Ok(result.to_string())),
            Err(problem) => Ok(Err(crate::rpc::failed(json!({
                "_tag": problem.code, "message": problem.message
            })))),
        }
    });
}

async fn cli_browser(call: &Call) -> Result<Value, Refusal> {
    let tabs = call.app.shared::<Tabs>();
    let args = &call.payload["arguments"];
    if call.payload["command"] == "open" {
        let url = address(args)?.ok_or_else(|| failed("Enter the URL to open."))?;
        let thread = call.text("threadId");
        if thread.is_empty() {
            return Err(failed("A thread ID is required."));
        }
        let question = json!({ "url": url, "show": true, "profileId": args["profileId"] });
        return tabs.open_page(&thread, question).await.map_err(failed);
    }
    let id = call.text("tabId");
    if id.is_empty() {
        return Err(failed("A browser tab ID is required."));
    }
    let page = Page {
        tabs,
        id,
        end: Instant::now() + USUAL,
        // The command line can name an account, to see how the window shows the agent of a page.
        account: Some(&args["account"])
            .filter(|it| it.is_object())
            .cloned()
            .unwrap_or(Value::Null),
    };
    match call.payload["command"].as_str() {
        Some("status") => page.state().await,
        Some("snapshot") => page.run("snapshot()").await,
        Some("screen") => {
            page.protocol("Page.captureScreenshot", json!({ "format": "png" }))
                .await
        }
        Some("navigate") => {
            let url = address(args)?.ok_or_else(|| failed("Enter the URL to open."))?;
            navigate_to(&page, &url).await?;
            page.loaded().await?;
            page.state().await
        }
        Some("act") => act_on(&page, args).await,
        Some("eval") => eval_on(&page, args).await,
        _ => Err(failed(
            "Use status, snapshot, screen, navigate, act, or eval.",
        )),
    }
}

fn failed(problem: impl Into<String>) -> Refusal {
    refuse("preview_failed", problem)
}

fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value[name].as_str().unwrap_or_default()
}

impl Page {
    fn left(&self) -> Duration {
        self.end.saturating_duration_since(Instant::now())
    }

    async fn ask(&self, mut question: Value) -> Result<Value, Refusal> {
        let limit = self.left().max(STEP);
        if !self.account.is_null() {
            question["account"] = self.account.clone();
        }
        self.tabs
            .ask_page(&self.id, question, limit)
            .await
            .map_err(failed)
    }

    async fn state(&self) -> Result<Value, Refusal> {
        self.ask(json!({ "do": "state" })).await
    }

    /// A command of the protocol for developers that every Chromium has.
    async fn protocol(&self, method: &str, parameters: Value) -> Result<Value, Refusal> {
        self.ask(json!({ "do": "protocol", "method": method, "parameters": parameters }))
            .await
    }

    /// Runs one of the functions in `page.js`, out of sight of the page.
    async fn run_raw(&self, call: &str, by_value: bool) -> Result<Value, Refusal> {
        let tree = self.protocol("Page.getFrameTree", json!({})).await?;
        let frame = &tree["frameTree"]["frame"]["id"];
        let world = json!({ "frameId": frame, "worldName": "slop-factory" });
        let world = self.protocol("Page.createIsolatedWorld", world).await?;
        let script = json!({
            "expression": format!("({}).{call}", PAGE.trim()),
            "contextId": world["executionContextId"],
            "returnByValue": by_value,
        });
        self.protocol("Runtime.evaluate", script).await
    }

    /// Runs one of the functions in `page.js`, out of sight of the page.
    async fn run(&self, call: &str) -> Result<Value, Refusal> {
        value_of(self.run_raw(call, true).await?)
    }

    /// Shows a visible agent cursor and click ring on the page without stealing the real mouse.
    async fn show_cursor(&self, at: (f64, f64), zoom: f64, kind: &str) {
        let scale = if zoom > 0.0 { zoom } else { 1.0 };
        let call = format!("mark({}, {}, {})", at.0 / scale, at.1 / scale, json!(kind));
        let _ = self.run(&call).await;
    }

    async fn loaded(&self) -> Result<(), Refusal> {
        while self.state().await?["loading"] == true {
            if self.left().is_zero() {
                return Err(failed("The page is still loading."));
            }
            tokio::time::sleep(STEP).await;
        }
        Ok(())
    }

    /// Nobody takes the mouse out of the hand of a person.
    async fn is_free(&self) -> Result<Value, Refusal> {
        let state = self.state().await?;
        if state["person"] == true {
            let words = "The user is using this tab now. Open your own with reuseExistingTab=false, or wait.";
            return Err(refuse("preview_controlled_by_user", words));
        }
        Ok(state)
    }

    async fn mouse(&self, kind: &str, at: (f64, f64), more: Value) -> Result<(), Refusal> {
        let mut event = json!({ "type": kind, "x": at.0, "y": at.1 });
        if let (Some(event), Value::Object(more)) = (event.as_object_mut(), more) {
            event.extend(more);
        }
        self.protocol("Input.dispatchMouseEvent", event)
            .await
            .map(drop)
    }

    async fn status(&self, call: &ToolCall) -> Result<Value, Refusal> {
        let state = self.state().await?;
        let mut status = json!({
            "available": true,
            "visible": state["visible"],
            "tabId": self.id,
            "url": state["url"],
            "title": state["title"],
            "loading": state["loading"],
            "profiles": state["profiles"],
            "defaultProfileId": account_profile(&call.caller.provider_instance_id),
            "tabs": tabs_of(&self.tabs, &call.caller.thread_id),
        });
        if state["visible"] != true {
            status["notVisibleReason"] = "Another tab or thread is in front.".into();
        }
        if let Some(reason) = state["failed"].as_str() {
            status["loadError"] = json!({ "url": state["url"], "code": -2, "description": reason });
        }
        Ok(status)
    }
}

/// Each account of an agent has a browser profile of its own, so that the sign-ins of two accounts never mix. The
/// window makes it the first time, named as the account.
fn add_account(call: &ToolCall, question: &mut Value) {
    let account = account_of(call);
    if !account.is_null() {
        question["account"] = account;
    }
}

/// The account of the agent that calls, by id and name, or null.
fn account_of(call: &ToolCall) -> Value {
    let id = &call.caller.provider_instance_id;
    if id.is_empty() {
        return Value::Null;
    }
    let accounts = crate::core::accounts::all(&call.app.settings.get());
    let name = accounts
        .iter()
        .find(|account| account.id == *id)
        .map_or_else(|| id.clone(), |account| account.name.clone());
    json!({ "id": id, "name": name })
}

/// The profile that the tabs of this account get when no other is named. The window names it so too.
fn account_profile(account: &str) -> String {
    if account.is_empty() {
        "default".to_owned()
    } else {
        format!("account-{account}")
    }
}

fn tabs_of(tabs: &Tabs, thread: &str) -> Value {
    let own = tabs.of_thread(thread).into_iter().map(|tab| {
        json!({
            "tabId": tab["tabId"],
            "url": tab["navStatus"]["url"],
            "profileId": tab["profileId"].as_str().unwrap_or("default"),
        })
    });
    own.collect()
}

/// What a script gave, or what it threw.
fn value_of(answer: Value) -> Result<Value, Refusal> {
    let thrown = &answer["exceptionDetails"];
    if thrown.is_object() {
        let words = thrown["exception"]["description"]
            .as_str()
            .or(thrown["text"].as_str());
        let words = words.unwrap_or("The script failed.");
        let first = words.split("\n    at ").next().unwrap_or(words);
        return Err(failed(first.trim_start_matches("Error: ")));
    }
    Ok(answer["result"]["value"].clone())
}

fn limit(call: &ToolCall) -> Duration {
    let asked = call.arguments["timeoutMs"].as_u64();
    asked.map_or(USUAL, |asked| Duration::from_millis(asked.min(60_000)))
}

/// The tab that the call names, or the last one that an agent of this thread used, or the newest.
fn chosen(call: &ToolCall) -> Result<Option<Page>, Refusal> {
    let tabs = call.app.shared::<Tabs>();
    let all = tabs.of_thread(&call.caller.thread_id);
    let known = |id: &str| all.iter().any(|tab| tab["tabId"] == id);
    let id = match call.arguments["tabId"].as_str() {
        Some(id) if known(id) => Some(id.to_owned()),
        Some(id) => {
            let words = format!("This thread has no tab {id}. See preview_status.");
            return Err(refuse("preview_tab_not_found", words));
        }
        None => {
            let used = tabs.used(&call.caller.thread_id).filter(|id| known(id));
            used.or(all.last().map(|tab| text(tab, "tabId").to_owned()))
        }
    };
    let end = Instant::now() + limit(call);
    let account = account_of(call);
    Ok(id.map(|id| Page {
        tabs,
        id,
        end,
        account,
    }))
}

/// The tab to act on. From now on it is the one that this thread means.
fn needed(call: &ToolCall) -> Result<Page, Refusal> {
    let none = || {
        refuse(
            "preview_tab_not_found",
            "This thread has no browser tab. Call preview_open first.",
        )
    };
    let page = chosen(call)?.ok_or_else(none)?;
    page.tabs.use_tab(&call.caller.thread_id, &page.id);
    Ok(page)
}

/// The address of `url` or `target`, or none.
fn address(arguments: &Value) -> Result<Option<String>, Refusal> {
    let target = &arguments["target"];
    let (url, port) = (arguments["url"].as_str(), target["port"].as_u64());
    match (url.or(target["url"].as_str()), port) {
        (Some(url), None) => Ok(Some(url.to_owned())),
        (None, Some(port)) => {
            let protocol = target["protocol"].as_str().unwrap_or("http");
            let path = text(target, "path").trim_start_matches('/');
            Ok(Some(format!("{protocol}://localhost:{port}/{path}")))
        }
        (None, None) => Ok(None),
        _ => Err(refuse(
            "invalid_request",
            "Provide exactly one of url or target.",
        )),
    }
}

async fn navigate_to(page: &Page, url: &str) -> Result<(), Refusal> {
    page.is_free().await?;
    page.ask(json!({ "do": "navigate", "url": url }))
        .await
        .map(drop)
}

macro_rules! or_refuse {
    ($result:expr) => {
        match $result {
            Ok(value) => value,
            Err(refusal) => return Ok(Err(refusal)),
        }
    };
}

pub async fn status(call: ToolCall) -> Answer {
    or_refuse!(calling_thread(&call).await?);
    let Some(page) = or_refuse!(chosen(&call)) else {
        let tabs = call.app.shared::<Tabs>();
        return Ok(Ok(json!({
            "available": tabs.has_host(),
            "visible": false,
            "tabId": null,
            "url": null,
            "title": null,
            "loading": false,
            "tabs": [],
        })));
    };
    Ok(page.status(&call).await)
}

pub async fn open(call: ToolCall) -> Answer {
    or_refuse!(calling_thread(&call).await?);
    let url = or_refuse!(address(&call.arguments));
    let shows = call.arguments["open"].as_bool() != Some(false)
        && call.arguments["show"].as_bool() != Some(false);
    let reuses = call.arguments["reuseExistingTab"].as_bool() != Some(false)
        && call.arguments["profileId"].is_null();
    let old = if reuses {
        or_refuse!(chosen(&call))
    } else {
        None
    };
    let page = match old {
        Some(page) => {
            if let Some(url) = &url {
                or_refuse!(navigate_to(&page, url).await);
            }
            if shows {
                or_refuse!(page.ask(json!({ "do": "show" })).await);
            }
            page
        }
        None => {
            let tabs = call.app.shared::<Tabs>();
            let mut question =
                json!({ "url": url, "profileId": call.arguments["profileId"], "show": shows });
            add_account(&call, &mut question);
            let opened = tabs.open_page(&call.caller.thread_id, question).await;
            let opened = or_refuse!(opened.map_err(failed));
            Page {
                tabs,
                id: text(&opened, "tabId").to_owned(),
                end: Instant::now() + USUAL,
                account: account_of(&call),
            }
        }
    };
    page.tabs.use_tab(&call.caller.thread_id, &page.id);
    if url.is_some() {
        or_refuse!(page.loaded().await);
    }
    Ok(page.status(&call).await)
}

pub async fn navigate(call: ToolCall) -> Answer {
    or_refuse!(calling_thread(&call).await?);
    let page = or_refuse!(needed(&call));
    let Some(url) = or_refuse!(address(&call.arguments)) else {
        return Ok(Err(refuse(
            "invalid_request",
            "Provide exactly one of url or target.",
        )));
    };
    or_refuse!(navigate_to(&page, &url).await);
    if call.arguments["readiness"] != "none" {
        or_refuse!(page.loaded().await);
    }
    Ok(page.status(&call).await)
}

pub async fn snapshot(call: ToolCall) -> Answer {
    or_refuse!(calling_thread(&call).await?);
    let page = or_refuse!(needed(&call));
    let state = or_refuse!(page.state().await);
    let mut seen = or_refuse!(page.run("snapshot()").await);
    let size = json!({ "width": seen["width"], "height": seen["height"] });
    seen["loading"] = state["loading"].clone();
    seen["screenshot"] = size;
    if let Some(seen) = seen.as_object_mut() {
        seen.remove("width");
        seen.remove("height");
    }
    let (image, save) = (&call.arguments["includeImage"], &call.arguments["save"]);
    if *image == true || *save == true {
        let format = json!({ "format": "png" });
        let picture = page.protocol("Page.captureScreenshot", format).await;
        let picture = or_refuse!(picture);
        let data = text(&picture, "data").to_owned();
        if *save == true {
            let path = or_refuse!(write_picture(&call, &data).await);
            seen["screenshotPath"] = path.into();
        }
        if *image == true {
            seen[super::tools::IMAGE] = data.into();
        }
    }
    Ok(Ok(seen))
}

async fn write_picture(call: &ToolCall, data: &str) -> Result<String, Refusal> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data);
    let bytes = bytes.map_err(|_| failed("The picture could not be read."))?;
    let settings = call.app.settings.path();
    let folder = settings
        .parent()
        .unwrap_or(settings)
        .join("preview-pictures");
    let file = folder.join(format!("{}.png", time::uuid()));
    let write = async {
        tokio::fs::create_dir_all(&folder).await?;
        tokio::fs::write(&file, bytes).await
    };
    write
        .await
        .map_err(|_| failed("The picture could not be saved."))?;
    Ok(file.display().to_string())
}

/// `Enter`, `a` or `ArrowDown` as the protocol wants it: name, place on the keyboard, number and text.
fn key(name: &str) -> Option<(String, String, u32, Option<String>)> {
    let named = [
        ("Enter", 13, Some("\r")),
        ("Tab", 9, None),
        ("Escape", 27, None),
        ("Backspace", 8, None),
        ("Delete", 46, None),
        ("ArrowLeft", 37, None),
        ("ArrowUp", 38, None),
        ("ArrowRight", 39, None),
        ("ArrowDown", 40, None),
        ("PageUp", 33, None),
        ("PageDown", 34, None),
        ("End", 35, None),
        ("Home", 36, None),
        ("Insert", 45, None),
    ];
    if let Some((name, number, text)) = named.into_iter().find(|(known, ..)| *known == name) {
        return Some((name.into(), name.into(), number, text.map(str::to_owned)));
    }
    if matches!(name, " " | "Space") {
        return Some((" ".into(), "Space".into(), 32, Some(" ".into())));
    }
    let function = name.strip_prefix('F').and_then(|it| it.parse::<u32>().ok());
    if let Some(number) = function.filter(|number| (1..=12).contains(number)) {
        return Some((name.into(), name.into(), 111 + number, None));
    }
    let mut signs = name.chars();
    let sign = signs.next().filter(|_| signs.next().is_none())?;
    let upper = sign.to_ascii_uppercase();
    let (code, number) = match upper {
        'A'..='Z' => (format!("Key{upper}"), u32::from(upper)),
        '0'..='9' => (format!("Digit{upper}"), u32::from(upper)),
        _ => (String::new(), 0),
    };
    Some((name.into(), code, number, Some(name.into())))
}

pub async fn act(call: ToolCall) -> Answer {
    or_refuse!(calling_thread(&call).await?);
    let page = or_refuse!(needed(&call));
    let done = act_on(&page, &call.arguments).await;
    Ok(done.map(|value| json!({ "ok": true, "tabId": page.id, "result": value })))
}

async fn act_on(page: &Page, arguments: &Value) -> Result<Value, Refusal> {
    let state = page.is_free().await?;
    // The mouse counts in points of the panel, and elements in those of the page.
    let zoom = state["zoom"].as_f64().unwrap_or(1.0);
    let locator = match (
        arguments["locator"].as_str(),
        arguments["selector"].as_str(),
    ) {
        (Some(locator), _) => Some(locator.to_owned()),
        (None, Some(selector)) => Some(format!("css={selector}")),
        _ => None,
    };
    let place = async |locator: Option<&str>| -> Result<(f64, f64), Refusal> {
        let at = match locator {
            Some(locator) => page.run(&format!("point({})", json!(locator))).await?,
            None => arguments.clone(),
        };
        match (at["x"].as_f64(), at["y"].as_f64()) {
            (Some(x), Some(y)) => Ok((x * zoom, y * zoom)),
            _ => Err(refuse(
                "invalid_request",
                "Name a locator, a selector, or x and y.",
            )),
        }
    };
    match text(arguments, "action") {
        "hover" => {
            let at = place(locator.as_deref()).await?;
            page.show_cursor(at, zoom, "move").await;
            page.mouse("mouseMoved", at, json!({})).await?;
        }
        "click" => {
            let at = place(locator.as_deref()).await?;
            let button = arguments["button"].as_str().unwrap_or("left");
            page.show_cursor(at, zoom, "click").await;
            page.mouse("mouseMoved", at, json!({})).await?;
            for count in 1..=arguments["clickCount"].as_u64().unwrap_or(1).clamp(1, 3) {
                let how = json!({ "button": button, "clickCount": count });
                page.mouse("mousePressed", at, how.clone()).await?;
                page.mouse("mouseReleased", at, how).await?;
            }
        }
        "drag" => {
            let from = place(arguments["source"].as_str().or(locator.as_deref())).await?;
            let to = match arguments["target"].as_str() {
                Some(target) => place(Some(target)).await?,
                None => drag_to(arguments, zoom).ok_or_else(|| {
                    refuse("invalid_request", "Name a target locator, or toX and toY.")
                })?,
            };
            let hold = json!({ "button": "left", "clickCount": 1 });
            page.show_cursor(from, zoom, "down").await;
            page.mouse("mouseMoved", from, json!({})).await?;
            page.mouse("mousePressed", from, hold.clone()).await?;
            for step in 1..=5 {
                let share = f64::from(step) / 5.0;
                let at = (
                    from.0 + (to.0 - from.0) * share,
                    from.1 + (to.1 - from.1) * share,
                );
                let moves = json!({ "button": "left", "buttons": 1 });
                page.mouse("mouseMoved", at, moves).await?;
            }
            page.show_cursor(to, zoom, "move").await;
            page.mouse("mouseReleased", to, hold).await?;
        }
        "type" => {
            if let Some(locator) = &locator {
                let clear = arguments["clear"] == true;
                page.run(&format!("focus({}, {clear})", json!(locator)))
                    .await?;
            }
            let words = json!({ "text": text(arguments, "text") });
            page.protocol("Input.insertText", words).await?;
        }
        "press" => {
            let name = text(arguments, "key");
            let unknown = || refuse("invalid_request", format!("There is no key {name:?}."));
            let (name, code, number, text) = key(name).ok_or_else(unknown)?;
            let held = arguments["modifiers"].as_array().into_iter().flatten();
            let held = held.fold(0, |sum, name| {
                sum | match name.as_str() {
                    Some("Alt") => 1,
                    Some("Control") => 2,
                    Some("Meta") => 4,
                    Some("Shift") => 8,
                    _ => 0,
                }
            });
            // With Ctrl or Alt a key writes nothing.
            let text = text.filter(|_| held & 7 == 0);
            let mut event = json!({
                "type": if text.is_some() { "keyDown" } else { "rawKeyDown" },
                "key": name, "code": code, "windowsVirtualKeyCode": number, "modifiers": held,
            });
            if let Some(text) = text {
                event["text"] = text.into();
            }
            page.protocol("Input.dispatchKeyEvent", event.clone())
                .await?;
            event["type"] = "keyUp".into();
            page.protocol("Input.dispatchKeyEvent", event).await?;
        }
        "scroll" => {
            let by = |name: &str| arguments[name].as_f64().unwrap_or(0.0);
            if locator.is_none()
                && let (Some(x), Some(y)) = (arguments["x"].as_f64(), arguments["y"].as_f64())
            {
                let wheel = json!({ "deltaX": by("deltaX"), "deltaY": by("deltaY") });
                page.mouse("mouseWheel", (x * zoom, y * zoom), wheel)
                    .await?;
            } else {
                let call = format!(
                    "scroll({}, {}, {})",
                    json!(locator),
                    by("deltaX"),
                    by("deltaY")
                );
                page.run(&call).await?;
            }
        }
        "select" => {
            let Some(locator) = locator else {
                return Err(refuse("invalid_request", "Name a locator or a selector."));
            };
            let call = format!("choose({}, {})", json!(locator), arguments["values"]);
            return page.run(&call).await;
        }
        "upload" => {
            let Some(locator) = locator else {
                return Err(refuse("invalid_request", "Name a locator or a selector."));
            };
            let paths = upload_paths(arguments)?;
            let call = format!("fileInput({})", json!(locator));
            let object_id = object_id_of(page.run_raw(&call, false).await?)?;
            page.protocol(
                "DOM.setFileInputFiles",
                json!({ "objectId": object_id, "files": paths }),
            )
            .await?;
        }
        other => return Err(failed(format!("This version cannot do {other:?} yet."))),
    }
    Ok(Value::Null)
}

fn drag_to(arguments: &Value, zoom: f64) -> Option<(f64, f64)> {
    Some((
        arguments["toX"].as_f64()? * zoom,
        arguments["toY"].as_f64()? * zoom,
    ))
}

fn upload_paths(arguments: &Value) -> Result<Vec<String>, Refusal> {
    let Some(paths) = arguments["paths"].as_array() else {
        return Err(refuse(
            "invalid_request",
            "Provide a paths array of file paths.",
        ));
    };
    paths
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_owned)
                .ok_or_else(|| refuse("invalid_request", "Each upload path must be a string."))
        })
        .collect()
}

fn object_id_of(answer: Value) -> Result<String, Refusal> {
    let _ = value_of(answer.clone())?;
    answer["result"]["objectId"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| failed("The element could not be addressed."))
}

async fn eval_on(page: &Page, arguments: &Value) -> Result<Value, Refusal> {
    page.is_free().await?;
    let script = json!({
        "expression": arguments["expression"],
        "awaitPromise": arguments["awaitPromise"].as_bool() != Some(false),
        "returnByValue": true,
        "userGesture": true,
    });
    let answer = page.protocol("Runtime.evaluate", script).await;
    let value = answer.and_then(value_of)?;
    if value.to_string().len() > MOST_VALUE {
        return Err(failed("The value is larger than 64 KB. Return less of it."));
    }
    Ok(json!({ "value": value }))
}

pub async fn evaluate(call: ToolCall) -> Answer {
    or_refuse!(calling_thread(&call).await?);
    let page = or_refuse!(needed(&call));
    Ok(eval_on(&page, &call.arguments).await)
}

pub async fn wait_for(call: ToolCall) -> Answer {
    or_refuse!(calling_thread(&call).await?);
    let page = or_refuse!(needed(&call));
    let test = format!("holds({})", call.arguments);
    let mut last;
    loop {
        // While the page changes there is no place to run this in, so a failure counts as "not yet".
        last = page.run(&test).await;
        if matches!(last, Ok(Value::Bool(true))) {
            return Ok(page.status(&call).await);
        }
        if page.left().is_zero() {
            break;
        }
        tokio::time::sleep(STEP).await;
    }
    Ok(Err(last.err().unwrap_or_else(|| {
        refuse(
            "preview_timeout",
            "The page did not become like this in time.",
        )
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_come_from_either_field() {
        let of = |arguments: Value| address(&arguments);
        let port = json!({ "kind": "environment-port", "port": 5173, "path": "/a?b" });
        assert_eq!(
            of(json!({ "target": port })).unwrap().unwrap(),
            "http://localhost:5173/a?b"
        );
        assert_eq!(of(json!({ "url": "a.b" })).unwrap().unwrap(), "a.b");
        assert!(of(json!({})).unwrap().is_none());
        assert!(of(json!({ "url": "a.b", "target": port })).is_err());
    }

    #[test]
    fn keys_have_a_number_and_only_signs_write() {
        assert_eq!(
            key("a").unwrap(),
            ("a".into(), "KeyA".into(), 65, Some("a".into()))
        );
        assert_eq!(key("F5").unwrap().2, 116);
        assert_eq!(key("ArrowDown").unwrap().3, None);
        assert!(key("Banana").is_none() && key("").is_none());
    }

    #[test]
    fn what_a_script_throws_is_said_without_where() {
        let thrown = json!({ "exceptionDetails": {
            "exception": { "description": "Error: Nothing matches\n    at one (<anonymous>:1:1)" },
        } });
        assert!(format!("{:?}", value_of(thrown).unwrap_err()).contains("\"Nothing matches\""));
        let given = json!({ "result": { "value": 3 } });
        assert_eq!(value_of(given).unwrap(), 3);
    }

    #[test]
    fn drag_and_upload_helpers_validate_arguments() {
        assert_eq!(
            drag_to(&json!({ "toX": 100.0, "toY": 50.0 }), 1.5),
            Some((150.0, 75.0))
        );
        assert_eq!(drag_to(&json!({ "toX": 100.0 }), 1.0), None);
        assert_eq!(
            upload_paths(&json!({ "paths": ["C:\\a.txt"] })).unwrap(),
            vec!["C:\\a.txt".to_owned()]
        );
        assert!(upload_paths(&json!({})).is_err());
        assert_eq!(
            object_id_of(json!({ "result": { "objectId": "obj-1" } })).unwrap(),
            "obj-1"
        );
        assert!(object_id_of(json!({ "result": {} })).is_err());
    }
}
