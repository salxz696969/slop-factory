//! What agents do with a page on a Mac. The server asks in the words of the protocol for developers that Chromium has.
//! WebKit has no such thing, so each command that the server uses is done here in another way: the mouse with events
//! that only the page gets, and so without the pointer of the person, and the rest with scripts.

use super::{ns, view_of};
use crate::wire::{Event, PageId, tell};
use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType, NSImage};
use objc2_core_foundation::CGPoint;
use objc2_foundation::{
    NSArray, NSData, NSDataBase64EncodingOptions, NSError, NSJSONSerialization, NSJSONWritingOptions, NSNumber,
    NSProcessInfo, NSString,
};
use objc2_web_kit::{WKContentWorld, WKSnapshotConfiguration, WKWebView};
use serde_json::{Value, json};

const SCRIPT: &str = include_str!("webkit_agent.js");
/// The most that is given to a page at once, in bytes.
const LARGEST: u64 = 64 * 1024 * 1024;

/// Why a script gave nothing.
enum Wrong {
    /// It is not a script, so none of it ran.
    Written(String),
    Failed(String),
}

/// Does a command and tells its answer.
pub(super) fn act(id: PageId, number: u64, method: &str, parameters: &str) {
    let answer = move |outcome: Result<Value, String>| {
        tell(id, Event::Answer { number, outcome: outcome.map(|value| value.to_string()) });
    };
    let asked: Value = serde_json::from_str(parameters).unwrap_or_default();
    let (Some(view), Some(main)) = (view_of(id), MainThreadMarker::new()) else {
        return answer(Err("The page is gone.".into()));
    };
    let given = move |outcome: Result<String, Wrong>| {
        answer(match outcome {
            Ok(_) => Ok(json!({})),
            Err(Wrong::Written(why) | Wrong::Failed(why)) => Err(why),
        });
    };
    match method {
        "Page.getFrameTree" => answer(Ok(json!({ "frameTree": { "frame": { "id": "main" } } }))),
        "Page.createIsolatedWorld" => answer(Ok(json!({ "executionContextId": 1 }))),
        "Page.captureScreenshot" => picture(&view, main, answer),
        "Runtime.evaluate" => evaluate(&view, main, &asked, answer),
        "Input.dispatchMouseEvent" => mouse(&view, main, asked, given),
        "Input.insertText" => own(&view, main, "words", &asked, given),
        "Input.dispatchKeyEvent" => own(&view, main, "key", &asked, given),
        "DOM.setFileInputFiles" => match read_all(&asked["files"]) {
            Ok(files) => own(&view, main, "files", &json!({ "files": files }), given),
            Err(why) => answer(Err(why)),
        },
        _ => answer(Err(format!("A page on a Mac does not know {method}."))),
    }
}

/// The world beside the page in which the scripts of agents run. WebKit forgets it, with all that the scripts keep
/// there, as soon as nobody holds it.
fn beside(main: MainThreadMarker) -> Retained<WKContentWorld> {
    thread_local! {
        static WORLD: std::cell::OnceCell<Retained<WKContentWorld>> = const { std::cell::OnceCell::new() };
    }
    // SAFETY: called on the main thread.
    let made = || unsafe { WKContentWorld::worldWithName(&ns("slop-factory"), main) };
    WORLD.with(|world| world.get_or_init(made).clone())
}

fn why(error: &NSError) -> Wrong {
    let said = error.userInfo().objectForKey(&*ns("WKJavaScriptExceptionMessage"));
    let said = said.and_then(|said| Some(said.downcast_ref::<NSString>()?.to_string()));
    match said {
        Some(said) if said.starts_with("SyntaxError") => Wrong::Written(said),
        Some(said) => Wrong::Failed(said),
        None => Wrong::Failed(error.localizedDescription().to_string()),
    }
}

/// Runs the body of a function, which may wait, and gives the text that it returns.
fn body(view: &WKWebView, world: &WKContentWorld, body: &str, then: impl Fn(Result<String, Wrong>) + 'static) {
    let done = RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
        // SAFETY: both are there or null for as long as this runs.
        let (value, error) = unsafe { (value.as_ref(), error.as_ref()) };
        let words = value.and_then(|value| value.downcast_ref::<NSString>());
        then(match error {
            Some(error) => Err(why(error)),
            None => Ok(words.map(|words| words.to_string()).unwrap_or_default()),
        });
    });
    // SAFETY: called on the main thread, and there are no arguments whose type could be wrong.
    unsafe {
        view.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
            &ns(body),
            None,
            None,
            world,
            Some(&done),
        );
    }
}

/// Runs one of the functions in `webkit_agent.js`.
fn own(
    view: &WKWebView,
    main: MainThreadMarker,
    name: &str,
    with: &Value,
    then: impl Fn(Result<String, Wrong>) + 'static,
) {
    body(view, &beside(main), &format!("const slop = {}, it = {with};\n{SCRIPT}", json!(name)), then);
}

/// The answer of Chromium to a script that threw something.
fn thrown(words: &str) -> Value {
    json!({ "exceptionDetails": { "exception": { "description": words } } })
}

fn evaluate(
    view: &Retained<WKWebView>,
    main: MainThreadMarker,
    asked: &Value,
    answer: impl Fn(Result<Value, String>) + Clone + 'static,
) {
    let world = match asked["contextId"].is_null() {
        // SAFETY: called on the main thread.
        true => unsafe { WKContentWorld::pageWorld(main) },
        false => beside(main),
    };
    let script = asked["expression"].as_str().unwrap_or_default().trim().trim_end_matches(';').to_owned();
    let waits = if asked["awaitPromise"] == true { "it = await it;" } else { "" };
    let by_value = asked["returnByValue"] == true;
    let gives = match by_value {
        true => "return 'v' + (JSON.stringify([it]) ?? '[null]')",
        false => "globalThis.slopChosen = it; return 'o'",
    };
    let words = format!("try {{ let it = (\n{script}\n); {waits} {gives} }} catch (error) {{ return 'x' + error }}");
    let (page, place) = (view.clone(), world.clone());
    body(view, &world, &words, move |outcome| {
        let outcome = match outcome {
            // More than one expression: that is run as a script, and its last value counts.
            Err(Wrong::Written(_)) if by_value => return whole(&page, &place, &script, answer.clone()),
            Err(Wrong::Written(words)) => Ok(thrown(&words)),
            Err(Wrong::Failed(why)) => Err(why),
            Ok(text) => Ok(match text.split_at_checked(1) {
                Some(("v", value)) => {
                    let value: Value = serde_json::from_str(value).unwrap_or_default();
                    json!({ "result": { "value": value[0] } })
                }
                Some(("o", _)) => json!({ "result": { "objectId": "chosen" } }),
                Some((_, words)) => thrown(words),
                None => json!({ "result": {} }),
            }),
        };
        answer(outcome);
    });
}

fn whole(view: &WKWebView, world: &WKContentWorld, script: &str, answer: impl Fn(Result<Value, String>) + 'static) {
    let done = RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
        // SAFETY: both are there or null for as long as this runs.
        let (value, error) = unsafe { (value.as_ref(), error.as_ref()) };
        answer(Ok(match error.map(why) {
            Some(Wrong::Written(words) | Wrong::Failed(words)) => thrown(&words),
            None => json!({ "result": { "value": value.and_then(json_of) } }),
        }));
    });
    // SAFETY: called on the main thread.
    unsafe {
        view.evaluateJavaScript_inFrame_inContentWorld_completionHandler(&ns(script), None, world, Some(&done));
    }
}

/// A value of a script as JSON. `None` for what JSON has no words for.
fn json_of(value: &AnyObject) -> Option<Value> {
    let list = NSArray::from_slice(&[value]);
    // SAFETY: only what can be JSON is made into it.
    let data = unsafe {
        if !NSJSONSerialization::isValidJSONObject(&list) {
            return None;
        }
        NSJSONSerialization::dataWithJSONObject_options_error(&list, NSJSONWritingOptions::empty()).ok()?
    };
    let mut list: Value = serde_json::from_slice(&data.to_vec()).ok()?;
    Some(list[0].take())
}

/// A picture of what the page shows, with a dot for each of its own points, so that places in it are places to click.
fn picture(view: &WKWebView, main: MainThreadMarker, answer: impl Fn(Result<Value, String>) + 'static) {
    let done = RcBlock::new(move |picture: *mut NSImage, _: *mut NSError| {
        // SAFETY: it is there or null for as long as this runs.
        let png = unsafe { picture.as_ref() }.and_then(super::png_of);
        let data = png.map(|png| NSData::with_bytes(&png));
        let words = data.map(|data| data.base64EncodedStringWithOptions(NSDataBase64EncodingOptions::empty()));
        answer(words.map(|words| json!({ "data": words.to_string() })).ok_or("The page could not be drawn.".into()));
    });
    let dots = view.window().map_or(1.0, |window| window.backingScaleFactor());
    // SAFETY: called on the main thread.
    unsafe {
        let how = WKSnapshotConfiguration::new(main);
        how.setSnapshotWidth(Some(&NSNumber::new_f64(view.bounds().size.width / dots)));
        view.takeSnapshotWithConfiguration_completionHandler(Some(&how), &done);
    }
}

fn mouse(
    view: &Retained<WKWebView>,
    main: MainThreadMarker,
    mut asked: Value,
    then: impl Fn(Result<String, Wrong>) + Clone + 'static,
) {
    let number = |name: &str| asked[name].as_f64().unwrap_or(0.0);
    let at = CGPoint::new(number("x"), number("y"));
    let (kind, clicks) = (asked["type"].as_str().unwrap_or_default().to_owned(), number("clickCount") as isize);
    let held = asked["buttons"].as_u64().unwrap_or(0) != 0;
    let other = !matches!(asked["button"].as_str(), None | Some("left" | "none"));
    // The scripts count in points of the page.
    // SAFETY: called on the main thread.
    let zoom = unsafe { view.pageZoom() }.max(0.01);
    (asked["x"], asked["y"]) = ((at.x / zoom).into(), (at.y / zoom).into());
    let event = match kind.as_str() {
        "mouseWheel" => return own(view, main, "wheel", &asked, then),
        "mousePressed" | "mouseReleased" if other => return own(view, main, "button", &asked, then),
        "mousePressed" => NSEventType::LeftMouseDown,
        "mouseReleased" => NSEventType::LeftMouseUp,
        // WebKit asks the real mouse which buttons are down, and would have it carry what is dragged.
        _ if held => return own(view, main, "drag", &asked, then),
        _ => {
            give(view, NSEventType::MouseMoved, at, clicks);
            return then(Ok(String::new()));
        }
    };
    let first = if event == NSEventType::LeftMouseDown { "before" } else { "drop" };
    let page = view.clone();
    own(view, main, first, &asked, move |outcome| {
        if outcome.is_ok() {
            give(&page, event, at, clicks);
        }
        then(outcome);
    });
}

/// Gives the page an event of the mouse at a place in its view. Nobody else hears of it.
fn give(view: &WKWebView, kind: NSEventType, at: CGPoint, clicks: isize) {
    let window = view.window();
    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        kind,
        view.convertPoint_toView(at, None),
        NSEventModifierFlags::empty(),
        NSProcessInfo::processInfo().systemUptime(),
        window.map_or(0, |window| window.windowNumber()),
        None,
        0,
        clicks,
        if kind == NSEventType::LeftMouseDown { 1.0 } else { 0.0 },
    );
    let Some(event) = event else { return };
    match kind {
        NSEventType::LeftMouseDown => view.mouseDown(&event),
        NSEventType::LeftMouseUp => view.mouseUp(&event),
        _ => view.mouseMoved(&event),
    }
}

/// The files for a field, as the script wants them.
fn read_all(paths: &Value) -> Result<Vec<Value>, String> {
    let mut left = LARGEST;
    let mut files = Vec::new();
    for path in paths.as_array().into_iter().flatten().filter_map(Value::as_str) {
        let place = std::path::Path::new(path);
        let size = std::fs::metadata(place).ok().filter(|about| about.is_file()).map(|about| about.len());
        let size = size.ok_or_else(|| format!("There is no file {path}."))?;
        left = left.checked_sub(size).ok_or("The files are larger than 64 MB together.")?;
        let bytes = std::fs::read(place).map_err(|error| format!("{path} could not be read: {error}"))?;
        let data = NSData::with_bytes(&bytes).base64EncodedStringWithOptions(NSDataBase64EncodingOptions::empty());
        let name = place.file_name().unwrap_or_default().to_string_lossy();
        files.push(json!({ "name": name, "type": kind_of(&name), "data": data.to_string() }));
    }
    Ok(files)
}

fn kind_of(name: &str) -> &'static str {
    let ending = name.rsplit_once('.').map(|(_, ending)| ending.to_ascii_lowercase()).unwrap_or_default();
    match ending.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" => "application/json",
        "xml" => "text/xml",
        "zip" => "application/zip",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_read_for_the_page() {
        let folder = std::env::temp_dir().join(format!("slop-files-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("Cake.TXT");
        std::fs::write(&file, "moon").unwrap();
        let read = read_all(&json!([file])).unwrap();
        assert_eq!(read, [json!({ "name": "Cake.TXT", "type": "text/plain", "data": "bW9vbg==" })]);
        assert!(read_all(&json!([folder])).is_err() && read_all(&json!([folder.join("none")])).is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn values_become_json() {
        let value = NSArray::from_retained_slice(&[ns("a"), ns("b")]);
        assert_eq!(json_of(&value), Some(json!(["a", "b"])));
        assert_eq!(json_of(&NSNumber::new_bool(true)), Some(json!(true)));
        assert_eq!(json_of(&NSNumber::new_f64(f64::NAN)), None);
    }
}
