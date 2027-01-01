//! The screen of a Mac. Places are in its own points, over all screens, from the top left of the main one. macOS lets a
//! program see the screen and use the mouse only when the person allowed it in the System Settings.

use crate::{Picture, WIDEST, encode};
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication};
use objc2_application_services::{AXError, AXUIElement};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGPoint, CGRect,
};
use objc2_core_graphics::{
    CGDirectDisplayID, CGDisplayBounds, CGError, CGEvent, CGEventField, CGEventFlags,
    CGEventSource, CGEventSourceStateID, CGEventTapLocation, CGEventType, CGGetActiveDisplayList,
    CGMouseButton, CGPreflightPostEventAccess, CGPreflightScreenCaptureAccess,
    CGRequestPostEventAccess, CGRequestScreenCaptureAccess, CGScrollEventUnit,
    CGWindowListCopyWindowInfo, CGWindowListOption,
};
use serde_json::{Value, json};
use std::path::Path;
use std::ptr::NonNull;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const ESCAPE: u16 = 53;
const RETURN: u16 = 36;
/// Between two events, so that programs keep up.
const STEP: Duration = Duration::from_millis(8);

fn may_look() -> Result<(), String> {
    if CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess() {
        return Ok(());
    }
    Err("macOS does not let Slop Factory see the screen yet. Ask the user to allow it in System Settings, Privacy & Security, Screen & System Audio Recording, and to open Slop Factory again.".into())
}

fn may_act() -> Result<(), String> {
    if CGPreflightPostEventAccess() || CGRequestPostEventAccess() {
        return Ok(());
    }
    Err("macOS does not let Slop Factory use the mouse and the keyboard yet. Ask the user to allow it in System Settings, Privacy & Security, Accessibility.".into())
}

/// The places of all screens.
fn screens() -> Vec<CGRect> {
    let (mut ids, mut count) = ([0 as CGDirectDisplayID; 16], 0_u32);
    // SAFETY: there is room for as many as it is told.
    let asked =
        unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &raw mut count) };
    if asked != CGError::Success {
        return Vec::new();
    }
    ids[..count as usize]
        .iter()
        .map(|id| CGDisplayBounds(*id))
        .collect()
}

struct Pixels {
    /// Blue, green, red and one more.
    bgra: Vec<u8>,
    width: usize,
    height: usize,
}

/// A picture of one screen, `width` by `height` large. Each of its dots is the middle of those that it stands for.
fn picture_of(screen: CGRect, width: usize, height: usize, file: &Path) -> Result<Pixels, String> {
    let (at, size) = (screen.origin, screen.size);
    let place = format!("-R{},{},{},{}", at.x, at.y, size.width, size.height);
    let taken = std::process::Command::new("/usr/sbin/screencapture")
        .args(["-x", "-C", "-t", "png", &place])
        .arg(file)
        .output()
        .map_err(|error| format!("The screenshot failed: {error}"))?;
    let failed = || {
        let words = String::from_utf8_lossy(&taken.stderr);
        format!("The screenshot failed. {}", words.trim())
    };
    let image = std::fs::File::open(file).map_err(|_| failed())?;
    let mut reader = png::Decoder::new(std::io::BufReader::new(image));
    reader.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = reader.read_info().map_err(|error| error.to_string())?;
    let mut bytes = vec![
        0;
        reader
            .output_buffer_size()
            .ok_or("The screenshot is too large.")?
    ];
    let about = reader
        .next_frame(&mut bytes)
        .map_err(|error| error.to_string())?;
    let each = match about.color_type {
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        _ => return Err("The screenshot has no colors.".into()),
    };
    Ok(smaller(
        &bytes,
        each,
        about.line_size,
        (about.width as usize, about.height as usize),
        (width, height),
    ))
}

fn smaller(
    bytes: &[u8],
    each: usize,
    line: usize,
    from: (usize, usize),
    to: (usize, usize),
) -> Pixels {
    let part = |at: usize, from: usize, to: usize| {
        let start = (at * from / to).min(from - 1);
        start..((at + 1) * from / to).clamp(start + 1, from)
    };
    let mut bgra = Vec::with_capacity(to.0 * to.1 * 4);
    for y in 0..to.1 {
        let rows = part(y, from.1, to.1);
        for x in 0..to.0 {
            let (mut sum, mut count) = ([0_u32; 3], 0);
            for row in rows.clone() {
                for column in part(x, from.0, to.0) {
                    let dot = &bytes[row * line + column * each..][..3];
                    (0..3).for_each(|color| sum[color] += u32::from(dot[color]));
                    count += 1;
                }
            }
            let [red, green, blue] = sum.map(|sum| (sum / count) as u8);
            bgra.extend_from_slice(&[blue, green, red, 0]);
        }
    }
    Pixels {
        bgra,
        width: to.0,
        height: to.1,
    }
}

pub fn picture() -> Result<Picture, String> {
    may_look()?;
    let screens = screens();
    let edge = |of: fn(&CGRect) -> f64, pick: fn(f64, f64) -> f64| {
        screens
            .iter()
            .map(of)
            .reduce(pick)
            .ok_or("macOS reports no screen.")
    };
    let (left, top) = (
        edge(|it| it.origin.x, f64::min)?,
        edge(|it| it.origin.y, f64::min)?,
    );
    let right = edge(|it| it.origin.x + it.size.width, f64::max)?;
    let bottom = edge(|it| it.origin.y + it.size.height, f64::max)?;
    let scale = (f64::from(WIDEST) / (right - left)).min(1.0);
    let dots = |points: f64| (points * scale).round().max(1.0) as usize;
    let (width, height) = (dots(right - left), dots(bottom - top));
    let mut all = vec![0_u8; width * height * 4];
    static NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let file =
        std::env::temp_dir().join(format!("slop-screen-{}-{number}.png", std::process::id()));
    for screen in &screens {
        let (x, y) = (
            dots_at(screen.origin.x - left, scale),
            dots_at(screen.origin.y - top, scale),
        );
        let room = (
            dots(screen.size.width).min(width - x),
            dots(screen.size.height).min(height - y),
        );
        let part = picture_of(*screen, room.0, room.1, &file);
        let _ = std::fs::remove_file(&file);
        let part = part?;
        for row in 0..part.height {
            let from = &part.bgra[row * part.width * 4..][..part.width * 4];
            all[((y + row) * width + x) * 4..][..part.width * 4].copy_from_slice(from);
        }
    }
    let (png, width, height, _) = encode(&all, width as u32, height as u32, u32::MAX)?;
    Ok(Picture {
        png,
        width,
        height,
        left: left as i32,
        top: top as i32,
        scale,
    })
}

fn dots_at(points: f64, scale: f64) -> usize {
    (points * scale).round() as usize
}

/// One window as macOS lists it.
fn about(entry: &CFDictionary<CFString, CFType>) -> Option<(Value, i32)> {
    let get = |name: &str| entry.get(&CFString::from_str(name));
    let number = |name: &str| get(name)?.downcast_ref::<CFNumber>()?.as_i64();
    let words = |name: &str| Some(get(name)?.downcast_ref::<CFString>()?.to_string());
    // Only the usual windows: no menus, no Dock and nothing that floats over all.
    if number("kCGWindowLayer")? != 0 {
        return None;
    }
    let bounds = get("kCGWindowBounds")?;
    let bounds = bounds.downcast_ref::<CFDictionary>()?;
    // SAFETY: the list of windows has the bounds as numbers by name.
    let bounds = unsafe { bounds.cast_unchecked::<CFString, CFNumber>() };
    let side = |name: &str| bounds.get(&CFString::from_str(name))?.as_f64();
    let (width, height) = (side("Width")?, side("Height")?);
    if width < 40.0 || height < 40.0 {
        return None;
    }
    let program = words("kCGWindowOwnerName").unwrap_or_default();
    let title = words("kCGWindowName").filter(|title| !title.is_empty());
    let row = json!({
        "windowId": number("kCGWindowNumber")?,
        "title": title.unwrap_or_else(|| program.clone()),
        "program": program,
        "x": side("X")? as i64, "y": side("Y")? as i64, "width": width as i64, "height": height as i64,
    });
    Some((row, i32::try_from(number("kCGWindowOwnerPID")?).ok()?))
}

fn listed() -> Vec<(Value, i32)> {
    let which = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(list) = CGWindowListCopyWindowInfo(which, 0) else {
        return Vec::new();
    };
    // SAFETY: the list holds a dictionary by name for each window.
    let list = unsafe { list.cast_unchecked::<CFDictionary<CFString, CFType>>() };
    list.iter().filter_map(|entry| about(&entry)).collect()
}

/// The windows that a person sees, the front one first, with their places in points of the screen.
pub fn windows() -> Result<Vec<Value>, String> {
    Ok(listed().into_iter().take(40).map(|(row, _)| row).collect())
}

fn source() -> Option<CFRetained<CGEventSource>> {
    CGEventSource::new(CGEventSourceStateID::CombinedSessionState)
}

/// Gives an event to the session, and not to the keyboard itself, so that the Esc of an agent is not that of a person.
fn post(event: Option<CFRetained<CGEvent>>) -> Result<(), String> {
    let event = event.ok_or("macOS did not take the input.")?;
    CGEvent::post(CGEventTapLocation::SessionEventTap, Some(&event));
    std::thread::sleep(STEP);
    Ok(())
}

fn point((x, y): (i32, i32)) -> CGPoint {
    CGPoint::new(f64::from(x), f64::from(y))
}

pub fn click(at: (i32, i32), button: &str, times: u32) -> Result<(), String> {
    may_act()?;
    let (down, up, button) = match button {
        "right" => (
            CGEventType::RightMouseDown,
            CGEventType::RightMouseUp,
            CGMouseButton::Right,
        ),
        "middle" => (
            CGEventType::OtherMouseDown,
            CGEventType::OtherMouseUp,
            CGMouseButton::Center,
        ),
        _ => (
            CGEventType::LeftMouseDown,
            CGEventType::LeftMouseUp,
            CGMouseButton::Left,
        ),
    };
    let source = source();
    let mouse = |kind, count: u32| {
        let event = CGEvent::new_mouse_event(source.as_deref(), kind, point(at), button);
        CGEvent::set_flags(event.as_deref(), CGEventFlags::empty());
        let field = CGEventField::MouseEventClickState;
        CGEvent::set_integer_value_field(event.as_deref(), field, i64::from(count));
        post(event)
    };
    mouse(CGEventType::MouseMoved, 0)?;
    for count in 1..=times {
        mouse(down, count)?;
        mouse(up, count)?;
    }
    Ok(())
}

pub fn scroll(at: (i32, i32), down: i32) -> Result<(), String> {
    may_act()?;
    let source = source();
    post(CGEvent::new_mouse_event(
        source.as_deref(),
        CGEventType::MouseMoved,
        point(at),
        CGMouseButton::Left,
    ))?;
    // A program takes only so much at once.
    let mut left = down;
    while left != 0 {
        let step = left.clamp(-5, 5);
        let unit = CGScrollEventUnit::Line;
        post(CGEvent::new_scroll_wheel_event2(
            source.as_deref(),
            unit,
            1,
            -step,
            0,
            0,
        ))?;
        left -= step;
    }
    Ok(())
}

fn key(code: u16, down: bool, held: CGEventFlags) -> Result<(), String> {
    let event = CGEvent::new_keyboard_event(source().as_deref(), code, down);
    CGEvent::set_flags(event.as_deref(), held);
    post(event)
}

/// The text in parts that one event can hold, each with whether a new line follows.
fn parts(text: &str) -> Vec<(Vec<u16>, bool)> {
    let mut out = Vec::new();
    let text = text.replace("\r\n", "\n");
    let mut lines = text.split('\n').peekable();
    while let Some(line) = lines.next() {
        let mut part = Vec::new();
        for sign in line.chars() {
            if part.len() + sign.len_utf16() > 20 {
                out.push((std::mem::take(&mut part), false));
            }
            part.extend_from_slice(sign.encode_utf16(&mut [0; 2]));
        }
        out.push((part, lines.peek().is_some()));
    }
    out
}

pub fn type_text(text: &str) -> Result<(), String> {
    may_act()?;
    for (part, ends) in parts(text) {
        for down in [true, false].into_iter().filter(|_| !part.is_empty()) {
            let event = CGEvent::new_keyboard_event(source().as_deref(), 0, down);
            CGEvent::set_flags(event.as_deref(), CGEventFlags::empty());
            // SAFETY: the signs are there for the call, as many as it is told.
            unsafe {
                CGEvent::keyboard_set_unicode_string(
                    event.as_deref(),
                    part.len() as _,
                    part.as_ptr(),
                );
            }
            post(event)?;
        }
        if ends {
            key(RETURN, true, CGEventFlags::empty())?;
            key(RETURN, false, CGEventFlags::empty())?;
        }
    }
    Ok(())
}

/// The place on the keyboard of a Mac for a number of Windows. `Err` for a key that is held with others.
fn code_of(number: u16) -> Option<Result<u16, (u16, CGEventFlags)>> {
    const LETTERS: [u16; 26] = [
        0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13, 7, 16,
        6,
    ];
    const NUMBERS: [u16; 10] = [29, 18, 19, 20, 21, 23, 22, 26, 28, 25];
    const FUNCTIONS: [u16; 20] = [
        122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80, 90,
    ];
    let held = match number {
        0x10 => Some((56, CGEventFlags::MaskShift)),
        0x11 => Some((59, CGEventFlags::MaskControl)),
        0x12 => Some((58, CGEventFlags::MaskAlternate)),
        0x5b => Some((55, CGEventFlags::MaskCommand)),
        _ => None,
    };
    if let Some(held) = held {
        return Some(Err(held));
    }
    let code = match number {
        0x41..=0x5a => LETTERS[usize::from(number - 0x41)],
        0x30..=0x39 => NUMBERS[usize::from(number - 0x30)],
        0x70.. => *FUNCTIONS.get(usize::from(number - 0x70))?,
        0x0d => RETURN,
        0x09 => 48,
        0x20 => 49,
        0x08 => 51,
        0x1b => ESCAPE,
        0x2e => 117,
        0x24 => 115,
        0x23 => 119,
        0x21 => 116,
        0x22 => 121,
        0x25 => 123,
        0x27 => 124,
        0x28 => 125,
        0x26 => 126,
        0x2d => 114,
        _ => return None,
    };
    Some(Ok(code))
}

pub fn press(keys: &[u16]) -> Result<(), String> {
    may_act()?;
    let codes: Option<Vec<_>> = keys.iter().map(|key| code_of(*key)).collect();
    let codes = codes.ok_or("A Mac has no such key.")?;
    let mut held = CGEventFlags::empty();
    let mut done = Ok(());
    for code in &codes {
        let code = match code {
            Ok(code) => *code,
            Err((code, flag)) => {
                held |= *flag;
                *code
            }
        };
        done = done.and_then(|()| key(code, true, held));
    }
    // What is down comes up again whatever happened.
    for code in codes.iter().rev() {
        let code = match code {
            Ok(code) => *code,
            Err((code, flag)) => {
                held &= !*flag;
                *code
            }
        };
        done = done.and(key(code, false, held));
    }
    done
}

unsafe extern "C" {
    /// The number of a window that a program for people who see less gets to know. No header names it, but every
    /// program that moves windows uses it.
    fn _AXUIElementGetWindow(element: &AXUIElement, number: NonNull<u32>) -> AXError;
}

/// Raises the window among the others of its program.
fn raise(pid: i32, window: isize) -> Option<()> {
    let name = |name: &str| CFString::from_str(name);
    // SAFETY: what is asked for is ours afterwards, and it is looked at before it is taken for anything.
    unsafe {
        let program = AXUIElement::new_application(pid);
        let mut list: *const CFType = std::ptr::null();
        let asked = program.copy_attribute_value(&name("AXWindows"), NonNull::from(&mut list));
        if asked != AXError::Success {
            return None;
        }
        let list = CFRetained::from_raw(NonNull::new(list.cast_mut())?);
        let list = list.downcast_ref::<CFArray>()?.cast_unchecked::<CFType>();
        let found = list.iter().find(|one| {
            let mut number = 0;
            let one = one.downcast_ref::<AXUIElement>();
            one.is_some_and(|one| {
                _AXUIElementGetWindow(one, NonNull::from(&mut number)) == AXError::Success
                    && number as isize == window
            })
        })?;
        let found = found.downcast_ref::<AXUIElement>()?;
        let _ = found.set_attribute_value(&name("AXMain"), CFBoolean::new(true));
        (found.perform_action(&name("AXRaise")) == AXError::Success).then_some(())
    }
}

pub fn focus(window: isize) -> Result<(), String> {
    may_act()?;
    let mut all = listed().into_iter();
    let owner = all.find(|(row, _)| row["windowId"].as_i64() == Some(window as i64));
    let (_, pid) = owner.ok_or("This window is gone. Take a new screenshot.")?;
    let program = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .ok_or("The program of this window is gone.")?;
    let raised = raise(pid, window);
    let come = program.activateWithOptions(NSApplicationActivationOptions::empty());
    if raised.is_none() && !come {
        return Err("macOS did not bring the window forward.".into());
    }
    std::thread::sleep(Duration::from_millis(150));
    Ok(())
}

static STOP: AtomicBool = AtomicBool::new(false);
/// Until when Esc is watched. Nothing when nobody watches.
static UNTIL: Mutex<Option<Instant>> = Mutex::new(None);

/// Whether the person pressed Esc since the last question.
pub fn stop_asked() -> bool {
    STOP.swap(false, Ordering::Relaxed)
}

/// Watches the key itself for as long as an agent holds the screen. What agents type does not count.
pub fn watch_for_escape() {
    let mut until = UNTIL.lock().unwrap_or_else(|error| error.into_inner());
    let runs = until.is_some();
    *until = Some(Instant::now() + Duration::from_secs(70));
    if runs {
        return;
    }
    std::thread::spawn(|| {
        loop {
            if CGEventSource::key_state(CGEventSourceStateID::HIDSystemState, ESCAPE) {
                STOP.store(true, Ordering::Relaxed);
            }
            let mut until = UNTIL.lock().unwrap_or_else(|error| error.into_inner());
            if until.is_none_or(|until| until < Instant::now()) {
                *until = None;
                return;
            }
            drop(until);
            std::thread::sleep(Duration::from_millis(15));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_a_place_on_a_mac() {
        let codes = |keys: &str| -> Vec<_> {
            let keys = crate::parse_keys(keys).unwrap();
            keys.iter()
                .map(|key| code_of(*key).unwrap().map_err(|(code, _)| code))
                .collect()
        };
        assert_eq!(codes("cmd+shift+s"), [Err(55), Err(56), Ok(1)]);
        assert_eq!(codes("ctrl+option+7"), [Err(59), Err(58), Ok(26)]);
        assert_eq!(codes("f5"), [Ok(96)]);
        assert!(code_of(0x87).is_none());
    }

    #[test]
    fn text_is_typed_in_parts() {
        let long = "a".repeat(19) + "🌙b\n\nc";
        let parts = parts(&long);
        let sizes: Vec<_> = parts
            .iter()
            .map(|(part, ends)| (part.len(), *ends))
            .collect();
        assert_eq!(sizes, [(19, false), (3, true), (0, true), (1, false)]);
    }

    #[test]
    fn a_smaller_picture_has_the_middle_of_its_dots() {
        let bytes = [0, 0, 0, 100, 0, 0, 0, 200, 0, 100, 200, 0];
        let made = smaller(&bytes, 3, 6, (2, 2), (1, 1));
        assert_eq!((made.width, made.height), (1, 1));
        assert_eq!(made.bgra, [0, 100, 50, 0]);
    }

    #[test]
    fn the_screens_and_windows_are_listed() {
        // Without a session there are none, and nothing breaks.
        assert!(screens().iter().all(|screen| screen.size.width > 0.0));
        assert!(windows().unwrap().len() <= 40);
    }

    /// Needs the permission of the person: `cargo test -- --ignored a_picture`, with `SHOT` as the file to write.
    #[test]
    #[ignore]
    fn a_picture_of_the_screen_is_made() {
        let picture = picture().unwrap();
        assert!(picture.width <= WIDEST && !picture.png.is_empty());
        println!(
            "{}x{} scale {}",
            picture.width, picture.height, picture.scale
        );
        println!("{:#?}", windows().unwrap().first());
    }
}
