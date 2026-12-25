//! Slop Factory in a Tauri window: the web app in WebView2, the Rust server beside it, and real web
//! pages in the browser panel. See NOTES.md.
#![cfg_attr(windows, windows_subsystem = "windows")]
// Only WebView2 uses all of it.
#![cfg_attr(not(windows), allow(dead_code))]

mod downloads;
mod options;
#[cfg(windows)]
mod pages;
#[cfg(not(windows))]
#[path = "pages_elsewhere.rs"]
mod pages;
mod rules;
mod server;
mod system;
mod wire;

use options::{Options, Overlay};
use server::Server;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tauri::ipc::CapabilityBuilder;
use tauri::webview::{NewWindowFeatures, NewWindowResponse};
use tauri::{AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri::{WindowEvent, window::Color};

/// What wry turns off by itself, which giving it any argument would undo.
const BROWSER_ARGUMENTS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --disable-background-networking";
const BACKGROUND: Color = Color(10, 10, 13, 255);

struct Shell {
    options: Options,
    server: Mutex<Server>,
    /// The next number for the name of a window.
    windows: AtomicUsize,
    /// The thread window that an app window may open next.
    next_thread: Mutex<HashMap<String, String>>,
}

impl Shell {
    fn origin(&self) -> String {
        format!("http://127.0.0.1:{}", self.options.port)
    }

    fn is_own(&self, url: &Url) -> bool {
        url.origin().ascii_serialization() == self.origin()
    }

    fn arguments(&self) -> String {
        with_debugging(BROWSER_ARGUMENTS, self.options.debug_port)
    }
}

/// The debugging port is only for programs on this computer, and closed without the option.
pub fn with_debugging(arguments: &str, port: Option<u16>) -> String {
    match port {
        Some(port) => format!(
            "{arguments} --remote-debugging-address=127.0.0.1 --remote-debugging-port={port}"
        ),
        None => arguments.to_owned(),
    }
}

/// Does something with a web page of the browser panel. It does not wait for the result.
#[tauri::command]
fn page(window: WebviewWindow, tab: String, action: wire::Action) -> Result<(), String> {
    let (app, label) = (window.app_handle().clone(), window.label().to_owned());
    window
        .run_on_main_thread(move || pages::act(&app, &label, &tab, action))
        .map_err(|error| error.to_string())
}

/// A picture of the page as it is on the screen now, as PNG.
#[tauri::command]
async fn page_picture(window: WebviewWindow, tab: String) -> Result<tauri::ipc::Response, String> {
    let (send, mut picture) = tauri::async_runtime::channel(1);
    let label = window.label().to_owned();
    window
        .run_on_main_thread(move || {
            pages::picture(&label, &tab, move |png| {
                let _ = send.try_send(png);
            });
        })
        .map_err(|error| error.to_string())?;
    let png = picture.recv().await.ok_or("There is no picture.")?;
    Ok(tauri::ipc::Response::new(png))
}

/// Empties a profile of the browser panel. The answer comes when it is empty.
#[tauri::command]
async fn clear_profile(
    window: WebviewWindow,
    profile: String,
    incognito: bool,
    what: wire::Data,
) -> Result<(), String> {
    let (send, mut done) = tauri::async_runtime::channel(1);
    let app = window.app_handle().clone();
    window
        .run_on_main_thread(move || {
            pages::clear(&app, profile, incognito, what, move |result| {
                let _ = send.try_send(result);
            });
        })
        .map_err(|error| error.to_string())?;
    done.recv().await.ok_or("The browser gave no answer.")?
}

/// The app starts to listen. Pages that a reload of the app left behind go away.
#[tauri::command]
fn pages_ready(window: WebviewWindow) -> Result<Overlay, String> {
    let (app, label) = (window.app_handle().clone(), window.label().to_owned());
    window
        .run_on_main_thread(move || {
            pages::close_all(&label);
            close_threads(&app, &label);
        })
        .map_err(|error| error.to_string())?;
    Ok(window.state::<Shell>().options.overlay)
}

/// The keys of the app that also work while a web page has the keyboard.
#[tauri::command]
fn page_keys(window: WebviewWindow, keys: HashSet<String>) -> Result<(), String> {
    window
        .run_on_main_thread(move || pages::set_keys(keys))
        .map_err(|error| error.to_string())
}

/// A thread in a window of its own is an empty page that the app draws into, so it belongs to the
/// window of the app that opened it.
fn thread_label(owner: &str, name: &str) -> String {
    format!("thread/{owner}/{name}")
}

fn close_threads(app: &AppHandle, owner: &str) {
    for (label, window) in app.webview_windows() {
        if label.starts_with(&thread_label(owner, "")) {
            let _ = window.destroy();
        }
    }
}

/// Allows, shows or closes the window of a thread. Without a name it is about the asking window.
#[tauri::command]
fn thread_window(
    window: WebviewWindow,
    name: Option<String>,
    action: wire::WindowAction,
) -> Result<(), String> {
    let app = window.app_handle().clone();
    let label = name.map(|name| thread_label(window.label(), &name));
    let meant = match &label {
        Some(label) => app.get_webview_window(label),
        None => Some(window.clone()),
    };
    match (action, meant, label) {
        (wire::WindowAction::Allow, None, Some(label)) => {
            let shell = window.state::<Shell>();
            let mut next = shell
                .next_thread
                .lock()
                .map_err(|error| error.to_string())?;
            next.insert(window.label().to_owned(), label);
            Ok(())
        }
        (wire::WindowAction::Reveal, Some(meant), _) => meant
            .unminimize()
            .and_then(|()| meant.set_focus())
            .map_err(|error| error.to_string()),
        (wire::WindowAction::Close, Some(meant), Some(_)) => {
            meant.destroy().map_err(|error| error.to_string())
        }
        _ => Ok(()),
    }
}

/// The empty window for a thread. It has no address of its own and none of the commands.
fn open_thread(
    app: &AppHandle,
    label: &str,
    features: NewWindowFeatures,
) -> tauri::Result<WebviewWindow> {
    let empty: Url = "about:blank"
        .parse()
        .map_err(|_| tauri::Error::WebviewNotFound)?;
    let window = WebviewWindowBuilder::new(app, label, WebviewUrl::External(empty))
        .window_features(features)
        .title("Slop Factory")
        .inner_size(1080.0, 800.0)
        .min_inner_size(480.0, 360.0)
        .theme(Some(tauri::Theme::Dark))
        .background_color(BACKGROUND)
        .devtools(false)
        .disable_drag_drop_handler()
        .on_document_title_changed(|window, title| {
            let _ = window.set_title(&title);
        })
        .on_new_window(|url, _| {
            system::open(&url);
            NewWindowResponse::Deny
        })
        .on_navigation(|url| {
            let stays = url.as_str() == "about:blank";
            if !stays {
                system::open(url);
            }
            stays
        })
        .build()?;
    #[cfg(windows)]
    window.with_webview(|webview| pages::keep_programs_shut(&webview.controller()))?;
    Ok(window)
}

/// Only the app itself, on its own port, in its own windows. The panel's web pages are made without
/// Tauri and have no way to reach these commands at all.
fn capability(origin: &str) -> CapabilityBuilder {
    CapabilityBuilder::new("app")
        .local(false)
        .remote(format!("{origin}/*"))
        .window("app-*")
        .permission("allow-page")
        .permission("allow-page-keys")
        .permission("allow-page-picture")
        .permission("allow-clear-profile")
        .permission("allow-pages-ready")
        .permission("allow-thread-window")
}

/// Another window like this one, or the system's browser for everything that is not the app.
fn new_window(
    app: &AppHandle,
    owner: &str,
    url: &Url,
    features: NewWindowFeatures,
) -> NewWindowResponse<tauri::Wry> {
    let shell = app.state::<Shell>();
    if url.as_str() == "about:blank" {
        let next = shell.next_thread.lock().map(|mut next| next.remove(owner));
        if let Ok(Some(label)) = next {
            match open_thread(app, &label, features) {
                Ok(window) => return NewWindowResponse::Create { window },
                Err(error) => eprintln!("The window of a thread could not be opened: {error}"),
            }
        }
    } else if shell.is_own(url) && url.path() == "/" {
        let (app, url, size) = (app.clone(), url.clone(), features.size());
        // Making a window waits for the one that asks, so it cannot happen in here.
        std::thread::spawn(move || {
            if let Err(error) =
                open_window(&app, Some(url), size.map(|size| (size.width, size.height)))
            {
                eprintln!("A window could not be opened: {error}");
            }
        });
    } else {
        system::open(url);
    }
    NewWindowResponse::Deny
}

fn open_window(
    app: &AppHandle,
    page: Option<Url>,
    size: Option<(f64, f64)>,
) -> tauri::Result<WebviewWindow> {
    let shell = app.state::<Shell>();
    let label = format!("app-{}", shell.windows.fetch_add(1, Ordering::Relaxed));
    let page = match page {
        Some(url) => WebviewUrl::External(url),
        None => WebviewUrl::App(PathBuf::from("index.html")),
    };
    let (width, height) = size.unwrap_or((1440.0, 900.0));
    let (asked, going, owner) = (app.clone(), app.clone(), label.clone());
    let window = WebviewWindowBuilder::new(app, label, page)
        .title("Slop Factory")
        .inner_size(width, height)
        .min_inner_size(480.0, 360.0)
        .theme(Some(tauri::Theme::Dark))
        .background_color(BACKGROUND)
        .data_directory(shell.options.data_dir.join("window"))
        .additional_browser_args(&shell.arguments())
        .devtools(false)
        // Without this the app never hears of files that are dropped on it.
        .disable_drag_drop_handler()
        .on_document_title_changed(|window, title| {
            let _ = window.set_title(&title);
        })
        .on_new_window(move |url, features| new_window(&asked, &owner, &url, features))
        .on_navigation(move |url| {
            let start =
                matches!(url.scheme(), "tauri") || url.host_str() == Some("tauri.localhost");
            let stays = start || going.state::<Shell>().is_own(url);
            if !stays {
                system::open(url);
            }
            stays
        })
        .build()?;
    #[cfg(windows)]
    window.with_webview(|webview| pages::keep_programs_shut(&webview.controller()))?;
    Ok(window)
}

/// Goes to the app, and signs the window in when it is not yet.
fn enter(app: &AppHandle, window: &WebviewWindow) -> Result<(), String> {
    let shell = app.state::<Shell>();
    let home: Url = format!("{}/", shell.origin())
        .parse()
        .map_err(|error| format!("{error}"))?;
    let cookies = window.cookies_for_url(home.clone()).unwrap_or_default();
    let signed_in = cookies
        .iter()
        .filter(|cookie| cookie.name().starts_with("t3_session"))
        .any(|cookie| {
            let pair = format!("{}={}", cookie.name(), cookie.value());
            server::knows(shell.options.port, &pair)
        });
    let address = if signed_in {
        home
    } else {
        let server = shell.server.lock().map_err(|error| error.to_string())?;
        server
            .pairing_url
            .parse()
            .map_err(|_| "The server gave no pairing link.")?
    };
    window.navigate(address).map_err(|error| error.to_string())
}

/// Without the server the window is only a picture, so the program ends with it.
fn watch_server(app: AppHandle) {
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let ended = match app.state::<Shell>().server.lock() {
            Ok(mut server) => server.has_ended(),
            Err(_) => return,
        };
        if ended {
            let folder = app.state::<Shell>().options.data_dir.clone();
            system::say(&format!(
                "The server of Slop Factory has stopped. The reason may be in {}.",
                folder.join("server-errors.log").display()
            ));
            app.exit(1);
            return;
        }
    }
}

fn run() -> Result<(), String> {
    let home = std::env::home_dir().ok_or("No home folder was found.")?;
    let options = options::parse(std::env::args().skip(1), &home)?;
    let server = server::start(&options.data_dir, options.port)?;
    let shell = Shell {
        options,
        server: Mutex::new(server),
        windows: AtomicUsize::new(1),
        next_thread: Mutex::default(),
    };
    let origin = shell.origin();
    let app = tauri::Builder::default()
        .manage(shell)
        .invoke_handler(tauri::generate_handler![
            page,
            page_keys,
            page_picture,
            clear_profile,
            pages_ready,
            thread_window
        ])
        .setup(move |app| {
            app.add_capability(capability(&origin))?;
            let window = open_window(app.handle(), None, None)?;
            let handle = app.handle().clone();
            // Reading cookies waits for this thread, so it has to happen on another.
            std::thread::spawn(move || {
                if let Err(error) = enter(&handle, &window) {
                    system::say(&format!("The app could not be opened: {error}"));
                    handle.exit(1);
                    return;
                }
                watch_server(handle);
            });
            Ok(())
        })
        .build(tauri::generate_context!());
    let app = app.map_err(|error| {
        format!("The window could not be opened: {error}\n\nIt needs the WebView2 Runtime of Microsoft, which Windows 11 has.")
    })?;
    app.run(|app, event| match event {
        RunEvent::WindowEvent { label, event, .. } => match event {
            WindowEvent::Moved(_) => pages::moved(&label),
            // Windows gives a minimized window no size at all.
            WindowEvent::Resized(size) => pages::minimized(&label, size.width == 0),
            WindowEvent::Destroyed => {
                pages::close_all(&label);
                close_threads(app, &label);
                let thread = label.strip_prefix("thread/");
                if let Some((owner, name)) = thread.and_then(|thread| thread.split_once('/')) {
                    wire::tell(app, owner, &wire::Told::WindowClosed { name });
                }
            }
            _ => {}
        },
        RunEvent::Exit => {
            if let Ok(mut server) = app.state::<Shell>().server.lock() {
                server.stop();
            }
        }
        _ => {}
    });
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            system::say(&error);
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri::ipc::{CallbackFn, InvokeBody};
    use tauri::test::{INVOKE_KEY, get_ipc_response, mock_builder};
    use tauri::webview::InvokeRequest;

    #[test]
    fn only_the_app_reaches_the_commands() {
        let app = mock_builder()
            // Every command that is let through is answered.
            .invoke_handler(|invoke| {
                invoke.resolver.resolve(());
                true
            })
            .build(tauri::generate_context!())
            .unwrap();
        app.add_capability(capability("http://127.0.0.1:14173"))
            .unwrap();
        let window = |label: &str| {
            WebviewWindowBuilder::new(&app, label, WebviewUrl::default())
                .build()
                .unwrap()
        };
        let (own, other) = (window("app-1"), window("page-1"));
        let answers = |window: &WebviewWindow<_>, command: &str, url: &str| {
            let request = InvokeRequest {
                cmd: command.into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: url.parse().unwrap(),
                body: InvokeBody::default(),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            };
            get_ipc_response(window, request).is_ok()
        };
        for command in [
            "page",
            "page_keys",
            "page_picture",
            "clear_profile",
            "pages_ready",
            "thread_window",
        ] {
            assert!(answers(&own, command, "http://127.0.0.1:14173/a?b"));
            assert!(!answers(&other, command, "http://127.0.0.1:14173/"));
            for stranger in [
                "https://example.com/",
                "http://127.0.0.1:14174/",
                "http://localhost:14173/",
                "http://127.0.0.1.example.com:14173/",
                "http://127.0.0.1:14173@example.com/",
                "https://127.0.0.1:14173/",
                "data:text/html,a",
                "tauri://localhost/",
            ] {
                assert!(!answers(&own, command, stranger), "{command} {stranger}");
            }
        }
        // Nothing that Tauri brings along is open either.
        assert!(!answers(
            &own,
            "plugin:window|close",
            "http://127.0.0.1:14173/"
        ));
    }
}
