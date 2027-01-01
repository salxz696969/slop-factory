//! Agents use the whole screen of the laptop: they see it, click, type and press keys. No official CLI can do this everywhere,
//! so every agent gets the same tools from here, whatever its account.
//!
//! The mouse and the keyboard are one, so one thread at a time holds the screen. The person says yes once for each
//! thread, in a card of the window, and takes the screen back with Esc on the keyboard or Stop in the window.

use super::access::calling_thread;
use super::tools::{Answer, IMAGE, Refusal, ToolCall, refuse};
use crate::previews::Tabs;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// So long after its last step a thread lets go of the screen by itself.
const IDLE: Duration = Duration::from_secs(60);
/// How long the person has to answer the card.
const ASKING: Duration = Duration::from_secs(120);
#[derive(Default)]
pub struct Screen {
    holder: Mutex<Option<Holder>>,
    /// The threads that the person allowed.
    allowed: Mutex<HashSet<String>>,
    /// The scale of the last picture of each thread: its pixels per pixel of the screen, and where the screen starts.
    scales: Mutex<std::collections::HashMap<String, Frame>>,
}

#[derive(Clone)]
struct Holder {
    thread: String,
    last: Instant,
}

/// How the pixels of a picture lie on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub left: i32,
    pub top: i32,
    pub scale: f64,
}

impl Frame {
    /// The point of the screen at a point of the picture.
    pub fn to_screen(self, x: f64, y: f64) -> (i32, i32) {
        let at = |start: i32, value: f64| start + (value / self.scale).round() as i32;
        (at(self.left, x), at(self.top, y))
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

impl Screen {
    /// The thread that holds the screen now, if it still does.
    pub fn holder(&self) -> Option<String> {
        let mut holder = locked(&self.holder);
        if holder.as_ref().is_some_and(|it| it.last.elapsed() > IDLE) {
            *holder = None;
        }
        holder.as_ref().map(|it| it.thread.clone())
    }

    /// The person took the screen back. The thread asks again before it may go on.
    pub fn stop(&self) -> Option<String> {
        let thread = locked(&self.holder).take().map(|it| it.thread);
        if let Some(thread) = &thread {
            locked(&self.allowed).remove(thread);
        }
        thread
    }

    fn hold(&self, thread: &str) -> Result<(), Refusal> {
        match self.holder() {
            Some(other) if other != thread => Err(refuse(
                "screen_busy",
                "Another thread is using the screen now. Wait for it, or tell the user that you need the screen.",
            )),
            _ => {
                *locked(&self.holder) = Some(Holder {
                    thread: thread.to_owned(),
                    last: Instant::now(),
                });
                Ok(())
            }
        }
    }
}

fn shared(call: &ToolCall) -> std::sync::Arc<Screen> {
    call.app.shared::<Screen>()
}

/// Whether the person turned screen control off in the settings.
fn is_off(call: &ToolCall) -> bool {
    call.app.settings.get()["agentScreenControl"] == "off"
}

/// The screen is this thread's from here on, once the person said yes.
async fn take(call: &ToolCall) -> Result<(), Refusal> {
    if !slop_factory_screen::WORKS {
        return Err(refuse(
            "screen_unavailable",
            "Screen control works only on Windows and on a Mac.",
        ));
    }
    if is_off(call) {
        return Err(refuse(
            "screen_off",
            "The user turned off screen control in the settings of Slop Factory.",
        ));
    }
    let screen = shared(call);
    let thread = call.caller.thread_id.clone();
    if slop_factory_screen::stop_asked() {
        screen.stop();
    }
    if let Some(other) = screen.holder().filter(|other| *other != thread) {
        let _ = other;
        return Err(refuse(
            "screen_busy",
            "Another thread is using the screen now. Wait for it, or tell the user that you need the screen.",
        ));
    }
    if !locked(&screen.allowed).contains(&thread) {
        let tabs = call.app.shared::<Tabs>();
        let account = account_name(call);
        let question = json!({ "do": "screen-ask", "threadId": thread, "account": account });
        let answer = tabs.ask_window(question, ASKING).await.map_err(|why| {
            refuse(
                "screen_unavailable",
                format!("Nobody could be asked for the screen: {why}"),
            )
        })?;
        if answer["allowed"] != true {
            return Err(refuse(
                "screen_denied",
                "The user did not allow screen control for this thread. Do the task another way, or ask them.",
            ));
        }
        locked(&screen.allowed).insert(thread.clone());
    }
    screen.hold(&thread)?;
    slop_factory_screen::watch_for_escape();
    Ok(())
}

/// Tells the window what the agent does, for the bar that shows who has the screen. Nobody waits for it.
fn tell_window(call: &ToolCall, step: &str) {
    let tabs = call.app.shared::<Tabs>();
    let question = json!({
        "do": "screen-step", "threadId": call.caller.thread_id, "account": account_name(call), "step": step,
    });
    tokio::spawn(async move {
        let _ = tabs.ask_window(question, Duration::from_secs(5)).await;
    });
}

fn account_name(call: &ToolCall) -> String {
    let id = &call.caller.provider_instance_id;
    let accounts = crate::core::accounts::all(&call.app.settings.get());
    accounts
        .into_iter()
        .find(|account| account.id == *id)
        .map_or_else(|| "An agent".to_owned(), |it| it.name)
}

macro_rules! or_refuse {
    ($result:expr) => {
        match $result {
            Ok(value) => value,
            Err(refusal) => return Ok(Err(refusal)),
        }
    };
}

fn number(arguments: &Value, name: &str) -> Result<f64, Refusal> {
    arguments[name]
        .as_f64()
        .ok_or_else(|| refuse("invalid_request", format!("Give {name} as a number.")))
}

/// Where a point of the last picture is on the screen. Without a picture there is nothing to point at.
fn point(call: &ToolCall) -> Result<(i32, i32), Refusal> {
    let frame = locked(&shared(call).scales)
        .get(&call.caller.thread_id)
        .copied();
    let frame = frame.ok_or_else(|| {
        refuse(
            "invalid_request",
            "Take a screenshot with screen_view first.",
        )
    })?;
    Ok(frame.to_screen(number(&call.arguments, "x")?, number(&call.arguments, "y")?))
}

fn os(result: Result<(), String>) -> Result<(), Refusal> {
    result.map_err(|why| refuse("screen_failed", why))
}

pub async fn view(call: ToolCall) -> Answer {
    or_refuse!(calling_thread(&call).await?);
    or_refuse!(take(&call).await);
    let picture = tokio::task::spawn_blocking(slop_factory_screen::picture).await;
    let picture = or_refuse!(
        picture
            .map_err(|_| refuse("screen_failed", "The screenshot failed."))
            .and_then(|it| it.map_err(|why| refuse("screen_failed", why)))
    );
    let frame = Frame {
        left: picture.left,
        top: picture.top,
        scale: picture.scale,
    };
    locked(&shared(&call).scales).insert(call.caller.thread_id.clone(), frame);
    tell_window(&call, "looks at the screen");
    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD.encode(&picture.png);
    let windows = slop_factory_screen::windows().unwrap_or_default();
    Ok(Ok(json!({
        "width": picture.width,
        "height": picture.height,
        "note": "Coordinates for screen_click and screen_scroll are pixels of this picture.",
        "windows": windows,
        IMAGE: data,
    })))
}

pub async fn click(call: ToolCall) -> Answer {
    or_refuse!(calling_thread(&call).await?);
    or_refuse!(take(&call).await);
    let at = or_refuse!(point(&call));
    let button = call.arguments["button"]
        .as_str()
        .unwrap_or("left")
        .to_owned();
    let times = if call.arguments["double"] == true {
        2
    } else {
        1
    };
    tell_window(&call, "clicks");
    or_refuse!(os(slop_factory_screen::click(at, &button, times)));
    Ok(Ok(json!({ "clicked": true })))
}

pub async fn scroll(call: ToolCall) -> Answer {
    or_refuse!(calling_thread(&call).await?);
    or_refuse!(take(&call).await);
    let at = or_refuse!(point(&call));
    let lines = call.arguments["down"].as_i64().unwrap_or(3).clamp(-50, 50);
    tell_window(&call, "scrolls");
    or_refuse!(os(slop_factory_screen::scroll(at, lines as i32)));
    Ok(Ok(json!({ "scrolled": true })))
}

pub async fn type_text(call: ToolCall) -> Answer {
    or_refuse!(calling_thread(&call).await?);
    or_refuse!(take(&call).await);
    let text = call.arguments["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    if text.chars().count() > 4000 {
        return Ok(Err(refuse(
            "invalid_request",
            "Type at most 4000 characters at a time.",
        )));
    }
    tell_window(&call, "types");
    or_refuse!(os(slop_factory_screen::type_text(&text)));
    Ok(Ok(json!({ "typed": true })))
}

pub async fn press(call: ToolCall) -> Answer {
    or_refuse!(calling_thread(&call).await?);
    or_refuse!(take(&call).await);
    let keys = call.arguments["keys"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let chord = or_refuse!(
        slop_factory_screen::parse_keys(&keys).map_err(|why| refuse("invalid_request", why))
    );
    tell_window(&call, "presses keys");
    or_refuse!(os(slop_factory_screen::press(&chord)));
    Ok(Ok(json!({ "pressed": keys })))
}

pub async fn focus(call: ToolCall) -> Answer {
    or_refuse!(calling_thread(&call).await?);
    or_refuse!(take(&call).await);
    let Some(window) = call.arguments["windowId"].as_i64() else {
        return Ok(Err(refuse(
            "invalid_request",
            "Give windowId from screen_view.",
        )));
    };
    tell_window(&call, "brings a window forward");
    or_refuse!(os(slop_factory_screen::focus(window as isize)));
    Ok(Ok(json!({ "focused": window })))
}

pub async fn release(call: ToolCall) -> Answer {
    or_refuse!(calling_thread(&call).await?);
    let screen = shared(&call);
    if screen.holder().as_deref() == Some(&*call.caller.thread_id) {
        *locked(&screen.holder) = None;
    }
    tell_window(&call, "is done");
    Ok(Ok(json!({ "released": true })))
}

/// `slop screen status` and `slop screen stop`: who has the screen, and taking it back.
pub(super) fn register_cli(registry: &mut crate::registry::Registry) {
    registry.method("slop.screen", "preview:operate", |call| async move {
        let screen = call.app.shared::<Screen>();
        let answer = match call.payload["command"].as_str() {
            Some("stop") => json!({ "stopped": screen.stop() }),
            _ => json!({ "holder": screen.holder(), "on": call.app.settings.get()["agentScreenControl"] != "off" }),
        };
        Ok(Ok(answer.to_string()))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_of_a_smaller_picture_is_found_on_the_screen() {
        let frame = Frame {
            left: -1920,
            top: 0,
            scale: 0.5,
        };
        assert_eq!(frame.to_screen(100.0, 50.0), (-1720, 100));
        assert_eq!(
            Frame {
                left: 0,
                top: 0,
                scale: 1.0
            }
            .to_screen(3.4, 7.6),
            (3, 8)
        );
    }

    #[test]
    fn one_thread_at_a_time_holds_the_screen() {
        let screen = Screen::default();
        assert!(screen.hold("a").is_ok());
        assert!(screen.hold("a").is_ok());
        assert_eq!(screen.hold("b").unwrap_err().code, "screen_busy");
        locked(&screen.allowed).insert("a".into());
        assert_eq!(screen.stop().as_deref(), Some("a"));
        assert!(
            !locked(&screen.allowed).contains("a"),
            "after a stop the thread asks again"
        );
        assert!(screen.hold("b").is_ok());
    }

    #[test]
    fn a_thread_that_did_nothing_for_a_while_lets_go() {
        let screen = Screen::default();
        *locked(&screen.holder) = Some(Holder {
            thread: "a".into(),
            last: Instant::now() - IDLE * 2,
        });
        assert_eq!(screen.holder(), None);
        assert!(screen.hold("b").is_ok());
    }
}
