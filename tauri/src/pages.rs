//! Real web pages in the browser panel, each a WebView2 of its own above the app's page.
//!
//! They are made with WebView2 itself and not with Tauri, so nothing of Tauri is in them. Their
//! profiles are in a folder of their own, in browser processes of their own.
//!
//! Everything here runs on the thread of the windows. WebView2 calls back in the middle of a call,
//! so no call to it may happen while `HOST` is borrowed: take what is needed out of it first.

use crate::Shell;
use crate::downloads;
use crate::rules::{self, Held};
use crate::wire::{Action, Data, Download, Nav, Place, State, Told, tell};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use tauri::{AppHandle, Manager};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, CreateRoundRectRgn, CreateSolidBrush, DeleteObject, RGN_DIFF,
    SetWindowRgn,
};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{IStream, STREAM_SEEK_SET};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RMENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HWND_MESSAGE, HWND_TOP, RegisterClassW,
    SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetWindowPos, WINDOW_EX_STYLE, WNDCLASSW,
    WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
};
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, Result, w};

/// The app knows this number: the page behind the tab is gone (`apps/web/src/browser/tauriPages.ts`).
const GONE: i32 = -1000;

/// More than the app keeps, and little enough to send with every change.
const LONGEST_URL: usize = 8192;
const LONGEST_TITLE: usize = 500;

/// The window of the app and the tab.
type Key = (String, String);
/// What the handlers of a page know it by. It changes when a tab takes the page of a popup. Every
/// page has one of its own, also a tab's second page after its first was closed.
type Name = Rc<RefCell<Key>>;

#[derive(Clone)]
struct Live {
    /// What made it. After a crash there is a new one.
    environment: ICoreWebView2Environment,
    controller: ICoreWebView2Controller,
    webview: ICoreWebView2,
}

struct Page {
    name: Name,
    /// Opened by another page, so it may close itself.
    popup: bool,
    /// Closed itself before a tab took it.
    closed: bool,
    /// Holds the page. Its place, shape and visibility are those of the page.
    frame: HWND,
    /// Not there yet while WebView2 starts.
    live: Option<Live>,
    profile: String,
    incognito: bool,
    /// Where to go once the page is there.
    waiting_url: Option<String>,
    waiting_focus: bool,
    place: Place,
    state: State,
    /// The navigation that counts. An older one can still report its end.
    navigation: u64,
    /// An address that the empty tab went to and that is a file. The tab waits for its end.
    awaited: Option<String>,
    files: Vec<GrowingFile>,
}

struct GrowingFile {
    number: u64,
    operation: ICoreWebView2DownloadOperation,
    part: PathBuf,
}

/// What needs WebView2, and hears when it did not start.
type Wish = Box<dyn FnOnce(&AppHandle, Result<ICoreWebView2Environment>)>;

#[derive(Default)]
enum Environment {
    #[default]
    None,
    /// What waits for it.
    Coming(Vec<Wish>),
    There(ICoreWebView2Environment),
}

#[derive(Default)]
struct Host {
    environment: Environment,
    pages: HashMap<Key, Page>,
    popups: u32,
    files: u64,
    /// The keys of the app that can be changed, for example `ctrl+shift+s`.
    keys: HashSet<String>,
}

thread_local! {
    static HOST: RefCell<Host> = RefCell::default();
}

fn with<T>(key: &Key, look: impl FnOnce(&mut Page) -> T) -> Option<T> {
    HOST.with_borrow_mut(|host| host.pages.get_mut(key).map(look))
}

/// Whether the page is still there, and not another one in its place.
fn is_current(name: &Name) -> bool {
    with(&name.borrow().clone(), |page| Rc::ptr_eq(&page.name, name)) == Some(true)
}

/// The next page starts WebView2 again, because this one does not work any more.
fn forget(broken: &ICoreWebView2Environment) {
    HOST.with_borrow_mut(|host| {
        if matches!(&host.environment, Environment::There(now) if now == broken) {
            host.environment = Environment::None;
        }
    });
}

fn live(key: &Key) -> Option<Live> {
    with(key, |page| page.live.clone()).flatten()
}

fn blame(what: &str, result: Result<()>) {
    if let Err(error) = result {
        eprintln!("browser panel, {what}: {error}");
    }
}

/// Changes what the app knows about a page, and tells it when that is new.
fn update(app: &AppHandle, key: &Key, change: impl FnOnce(&mut State)) {
    let state = with(key, |page| {
        let before = page.state.clone();
        change(&mut page.state);
        (page.state != before).then(|| page.state.clone())
    });
    if let Some(Some(state)) = state {
        tell_state(app, key, &state);
    }
}

fn tell_state(app: &AppHandle, key: &Key, state: &State) {
    let (tab, state) = (key.1.as_str(), &state.brief(LONGEST_URL, LONGEST_TITLE));
    tell(app, &key.0, &Told::State { tab, state });
}

/// A page that is not there yet, or behind the picture of itself, gets the keyboard later.
fn focus_when_shown(key: &Key) -> Result<()> {
    let ready = with(key, |page| {
        let seen = page.place.shown && !page.place.covered;
        let live = page.live.clone().filter(|_| seen && page.waiting_focus)?;
        page.waiting_focus = false;
        Some(live)
    });
    match ready.flatten() {
        // SAFETY: the page is alive, and this is the thread it was made on.
        Some(live) => unsafe {
            live.controller
                .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)
        },
        None => Ok(()),
    }
}

/// The keys that go to the app while a page has the keyboard, besides the fixed ones.
pub fn set_keys(keys: HashSet<String>) {
    HOST.with_borrow_mut(|host| host.keys = keys);
}

fn popup_key(label: &str, popup: u32) -> Key {
    (label.to_owned(), format!("popup-{popup}"))
}

/// Gives the keyboard to the app's page. The window has the focus already.
fn focus_app(app: &AppHandle, label: &str) {
    if let Some(window) = app.get_webview_window(label) {
        let _ = AsRef::<tauri::Webview>::as_ref(&window).set_focus();
    }
}

pub fn act(app: &AppHandle, label: &str, tab: &str, action: Action) {
    let key = (label.to_owned(), tab.to_owned());
    let result = match action {
        Action::Open {
            url,
            profile,
            incognito,
            zoom,
        } => open(app, &key, url, profile, incognito, zoom),
        Action::Navigate { url } => navigate(app, &key, url),
        Action::Place { place } => {
            let changed = with(&key, |page| {
                let changed = page.place != place;
                page.place = place;
                changed
            });
            if changed == Some(true) {
                arrange(&key)
            } else {
                Ok(())
            }
        }
        Action::Close => {
            close(&key);
            Ok(())
        }
        Action::Adopt { popup } => {
            adopt(app, &key, popup);
            Ok(())
        }
        Action::Focus => {
            with(&key, |page| page.waiting_focus = true);
            focus_when_shown(&key)
        }
        Action::Leave => {
            with(&key, |page| page.waiting_focus = false);
            focus_app(app, label);
            Ok(())
        }
        other => match live(&key) {
            // SAFETY: the page is alive, and this is the thread it was made on.
            Some(live) => unsafe { act_on(&live, other) },
            None => Ok(()),
        },
    };
    blame("a request of the app", result);
}

/// # Safety
/// Only on the thread that made the page.
unsafe fn act_on(live: &Live, action: Action) -> Result<()> {
    let Live {
        controller,
        webview,
        ..
    } = live;
    unsafe {
        match action {
            Action::Back => webview.GoBack(),
            Action::Forward => webview.GoForward(),
            Action::Reload => webview.Reload(),
            Action::Stop => webview.Stop(),
            Action::HardReload => {
                protocol(webview, w!("Page.reload"), w!(r#"{"ignoreCache":true}"#))
            }
            Action::Zoom { factor } if (0.25..=5.0).contains(&factor) => {
                controller.SetZoomFactor(factor)
            }
            Action::Mute { muted } => webview.cast::<ICoreWebView2_8>()?.SetIsMuted(muted),
            Action::Find {
                text,
                forward,
                new_session,
            } => find(webview, &text, forward, new_session),
            Action::StopFind => webview.cast::<ICoreWebView2_28>()?.Find()?.Stop(),
            _ => Ok(()),
        }
    }
}

unsafe fn protocol(webview: &ICoreWebView2, method: PCWSTR, parameters: PCWSTR) -> Result<()> {
    let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|result, _| result));
    unsafe { webview.CallDevToolsProtocolMethod(method, parameters, &done) }
}

/// Searches with the bar of the app, so the one of WebView2 stays away.
unsafe fn find(
    webview: &ICoreWebView2,
    text: &str,
    forward: bool,
    new_session: bool,
) -> Result<()> {
    unsafe {
        let find = webview.cast::<ICoreWebView2_28>()?.Find()?;
        if !new_session {
            return if forward {
                find.FindNext()
            } else {
                find.FindPrevious()
            };
        }
        let environment = webview.cast::<ICoreWebView2_2>()?.Environment()?;
        let options = environment
            .cast::<ICoreWebView2Environment15>()?
            .CreateFindOptions()?;
        options.SetFindTerm(&HSTRING::from(text))?;
        options.SetShouldHighlightAllMatches(true)?;
        options.SetSuppressDefaultFindDialog(true)?;
        let done = FindStartCompletedHandler::create(Box::new(|result| result));
        find.Stop()?;
        find.Start(&options, &done)
    }
}

/// Empties a profile, with or without a page that uses it, and says when that is done or why not.
pub fn clear(
    app: &AppHandle,
    profile: String,
    incognito: bool,
    what: Data,
    done: impl FnOnce(std::result::Result<(), String>) + 'static,
) {
    let done = move |result: Result<()>| done(result.map_err(|error| error.message()));
    let open = HOST.with_borrow(|host| {
        let mut pages = host.pages.values();
        pages.find_map(|page| page.live.clone().filter(|_| page.profile == profile))
    });
    if let Some(live) = open {
        // SAFETY: the page is alive, and this is the thread it was made on.
        return unsafe { clear_through(&live.webview, what, done) };
    }
    with_environment(app, move |_, environment| {
        // A profile can only be reached through a page. This one is never seen and goes nowhere.
        let made = move |result: Result<ICoreWebView2Controller>| {
            let controller = match result {
                Ok(controller) => controller,
                Err(error) => return done(Err(error)),
            };
            // SAFETY: called on the thread of the windows with a controller that was just made.
            unsafe {
                match controller.CoreWebView2() {
                    Ok(webview) => clear_through(&webview, what, move |result| {
                        let _ = controller.Close();
                        done(result);
                    }),
                    Err(error) => done(Err(error)),
                }
            }
        };
        match environment {
            Ok(environment) => {
                let maker = environment.clone();
                let made = move |result: Result<ICoreWebView2Controller>| {
                    made(result.inspect_err(|_| forget(&maker)));
                };
                make_controller(&environment, HWND_MESSAGE, &profile, incognito, made)
            }
            Err(error) => made(Err(error)),
        }
    });
}

/// # Safety
/// Only on the thread that made the page.
unsafe fn clear_through(
    webview: &ICoreWebView2,
    what: Data,
    done: impl FnOnce(Result<()>) + 'static,
) {
    let kinds = match what {
        Data::Cookies => {
            COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES
                | COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE
                | COREWEBVIEW2_BROWSING_DATA_KINDS_SERVICE_WORKERS
        }
        Data::Cache => COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE,
    };
    let (done, failed) = once(done);
    let ready = ClearBrowsingDataCompletedHandler::create(Box::new(move |result| {
        done(result);
        Ok(())
    }));
    let asked = unsafe {
        webview
            .cast::<ICoreWebView2_13>()
            .and_then(|webview| webview.Profile())
            .and_then(|profile| profile.cast::<ICoreWebView2Profile2>())
            .and_then(|profile| profile.ClearBrowsingData(kinds, &ready))
    };
    if let Err(error) = asked {
        failed(Err(error));
    }
}

/// Two ways to one answer, of which the first counts: a call that WebView2 refuses never calls back.
fn once<T: 'static>(answer: impl FnOnce(T) + 'static) -> (impl Fn(T) + 'static, impl Fn(T)) {
    let first = Rc::new(Cell::new(Some(answer)));
    let second = first.clone();
    let give = move |result| {
        if let Some(answer) = first.take() {
            answer(result);
        }
    };
    let give_too = move |result| {
        if let Some(answer) = second.take() {
            answer(result);
        }
    };
    (give, give_too)
}

fn navigate(app: &AppHandle, key: &Key, url: String) -> Result<()> {
    if !rules::may_open(&url) {
        return Ok(());
    }
    let Some(live) = live(key) else {
        with(key, |page| page.waiting_url = Some(url));
        return Ok(());
    };
    update(app, key, |state| {
        state.nav_status = Nav::Loading {
            url: url.clone(),
            title: String::new(),
        };
    });
    // SAFETY: the page is alive, and this is the thread it was made on.
    unsafe { live.webview.Navigate(&HSTRING::from(url)) }
}

unsafe extern "system" fn frame_procedure(
    frame: HWND,
    message: u32,
    word: WPARAM,
    long: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(frame, message, word, long) }
}

/// An empty child window that holds one page.
fn make_frame(parent: HWND) -> Result<HWND> {
    thread_local! {
        static REGISTERED: Cell<bool> = const { Cell::new(false) };
    }
    let class = w!("SLOP_FACTORY_PAGE");
    // SAFETY: the class name and the procedure live as long as the program.
    unsafe {
        let module: HINSTANCE = GetModuleHandleW(None)?.into();
        if !REGISTERED.replace(true) {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(frame_procedure),
                hInstance: module,
                lpszClassName: class,
                // The background of the app, 0x00bbggrr.
                hbrBackground: CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x000d_0a0a)),
                ..Default::default()
            });
        }
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            PCWSTR::null(),
            WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            0,
            0,
            1,
            1,
            Some(parent),
            None,
            Some(module),
            None,
        )
    }
}

fn open(
    app: &AppHandle,
    key: &Key,
    url: String,
    profile: String,
    incognito: bool,
    zoom: f64,
) -> Result<()> {
    if with(key, |_| ()).is_some() {
        return navigate(app, key, url);
    }
    let Some(window) = app.get_webview_window(&key.0) else {
        return Ok(());
    };
    let Ok(parent) = window.hwnd() else {
        return Ok(());
    };
    let url = if rules::may_open(&url) {
        url
    } else {
        "about:blank".to_owned()
    };
    let page = Page {
        name: Rc::new(RefCell::new(key.clone())),
        popup: false,
        closed: false,
        frame: make_frame(parent)?,
        live: None,
        profile,
        incognito,
        state: State {
            nav_status: Nav::Loading {
                url: url.clone(),
                title: String::new(),
            },
            can_go_back: false,
            can_go_forward: false,
            zoom_factor: zoom,
            audio_muted: false,
            audible: false,
        },
        waiting_url: Some(url),
        waiting_focus: false,
        place: Place::default(),
        navigation: 0,
        awaited: None,
        files: Vec::new(),
    };
    let (name, state) = (page.name.clone(), page.state.clone());
    HOST.with_borrow_mut(|host| host.pages.insert(key.clone(), page));
    tell_state(app, key, &state);
    let key = key.clone();
    with_environment(app, move |app, environment| {
        // Closed while WebView2 started. A new page in its place has a wish of its own.
        if !is_current(&name) {
            return;
        }
        match environment {
            Ok(environment) => make_page(app, &key, &environment, None),
            Err(error) => {
                let reason = format!("WebView2 did not start: {}", error.message());
                give_up(app, &key, &reason);
            }
        }
    });
    Ok(())
}

/// Starts WebView2 when it does not run yet. After a failure the next wish tries again.
fn with_environment(
    app: &AppHandle,
    wish: impl FnOnce(&AppHandle, Result<ICoreWebView2Environment>) + 'static,
) {
    let wish: Wish = Box::new(wish);
    enum Next {
        Make,
        Wait,
        Use(Wish, ICoreWebView2Environment),
    }
    let next = HOST.with_borrow_mut(|host| match &mut host.environment {
        Environment::None => {
            host.environment = Environment::Coming(vec![wish]);
            Next::Make
        }
        Environment::Coming(waiting) => {
            waiting.push(wish);
            Next::Wait
        }
        Environment::There(environment) => Next::Use(wish, environment.clone()),
    });
    match next {
        Next::Make => {
            if let Err(error) = make_environment(app) {
                came(app, Err(error));
            }
        }
        Next::Wait => {}
        Next::Use(wish, environment) => wish(app, Ok(environment)),
    }
}

/// WebView2 runs, or did not start. Everything that waits hears it.
fn came(app: &AppHandle, result: Result<ICoreWebView2Environment>) {
    let now = match &result {
        Ok(environment) => Environment::There(environment.clone()),
        Err(_) => Environment::None,
    };
    let before = HOST.with_borrow_mut(|host| std::mem::replace(&mut host.environment, now));
    if let Environment::Coming(waiting) = before {
        for wish in waiting {
            wish(app, result.clone());
        }
    }
}

/// Takes a page away and says why. The app makes a new one when it is loaded again.
fn give_up(app: &AppHandle, key: &Key, reason: &str) {
    fail(app, key, GONE, reason);
    close(key);
}

fn make_environment(app: &AppHandle) -> Result<()> {
    let shell = app.state::<Shell>();
    let folder = shell.options.data_dir.join("browser");
    // Unfinished files of an earlier run.
    let _ = std::fs::remove_dir_all(downloads::folder(&shell.options.data_dir));
    let options = CoreWebView2EnvironmentOptions::default();
    // The app has the port itself. SmartScreen stays on here, because these pages are strangers.
    let port = shell.options.debug_port.map(|port| port + 1);
    let arguments = crate::with_debugging("--disable-features=msWebOOUI,msPdfOOUI", port);
    let app = app.clone();
    let ready = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |result, environment| {
            let environment = environment.ok_or_else(windows::core::Error::empty);
            came(&app, result.and(environment));
            Ok(())
        },
    ));
    // SAFETY: called on the thread of the windows, which has a message loop.
    unsafe {
        options.set_additional_browser_arguments(arguments);
        // Reports of crashes stay on this computer.
        options.set_is_custom_crash_reporting_enabled(true);
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(folder.as_path()),
            &ICoreWebView2EnvironmentOptions::from(options),
            &ready,
        )
    }
}

/// A page that asked for a window of its own, and waits until it has one.
struct Asked {
    arguments: ICoreWebView2NewWindowRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}

impl Asked {
    /// Without a page, the asking page hears that its window was blocked.
    fn answer(self, webview: Option<&ICoreWebView2>) {
        // SAFETY: the arguments live until the deferral completes, on the thread of the windows.
        unsafe {
            if let Some(webview) = webview {
                blame("a new window", self.arguments.SetNewWindow(webview));
            }
            blame("a new window", self.arguments.SetHandled(true));
            blame("a new window", self.deferral.Complete());
        }
    }
}

/// Gives a page the window it asked for, so that both can talk to each other, as signing in with
/// another site needs. The app makes a tab for it, which then takes the page.
fn make_popup(
    app: &AppHandle,
    opener: &Key,
    arguments: ICoreWebView2NewWindowRequestedEventArgs,
    url: &str,
) -> Result<()> {
    let Some(parent) = app
        .get_webview_window(&opener.0)
        .and_then(|window| window.hwnd().ok())
    else {
        return Err(windows::core::Error::empty());
    };
    let asked = HOST.with_borrow_mut(|host| {
        let Environment::There(environment) = &host.environment else {
            return None;
        };
        let environment = environment.clone();
        let page = host.pages.get(opener)?;
        let kept = (page.profile.clone(), page.incognito, page.state.zoom_factor);
        host.popups += 1;
        Some((environment, kept, host.popups))
    });
    let Some((environment, (profile, incognito, zoom), popup)) = asked else {
        return Err(windows::core::Error::empty());
    };
    let key = popup_key(&opener.0, popup);
    let frame = make_frame(parent)?;
    // SAFETY: called in the event, before anything else can happen to its arguments.
    let deferral = unsafe { arguments.GetDeferral()? };
    let page = Page {
        name: Rc::new(RefCell::new(key.clone())),
        popup: true,
        closed: false,
        frame,
        live: None,
        profile,
        incognito,
        state: State {
            nav_status: Nav::Loading {
                url: url.to_owned(),
                title: String::new(),
            },
            can_go_back: false,
            can_go_forward: false,
            zoom_factor: zoom,
            audio_muted: false,
            audible: false,
        },
        waiting_url: None,
        waiting_focus: false,
        place: Place::default(),
        navigation: 0,
        awaited: None,
        files: Vec::new(),
    };
    HOST.with_borrow_mut(|host| host.pages.insert(key.clone(), page));
    let asked = Asked {
        arguments,
        deferral,
    };
    make_page(app, &key, &environment, Some(asked));
    let told = Told::Link {
        tab: &opener.1,
        url,
        popup: Some(popup),
    };
    tell(app, &opener.0, &told);
    Ok(())
}

/// The tab `key` takes the page of a popup.
fn adopt(app: &AppHandle, key: &Key, popup: u32) {
    let from = popup_key(&key.0, popup);
    if with(&from, |page| page.closed) != Some(false) {
        // It closed itself in the meantime, so its tab goes as well.
        close(&from);
        return tell(app, &key.0, &Told::Closed { tab: &key.1 });
    }
    // The tab may have made a page before it knew better.
    close(key);
    let state = HOST.with_borrow_mut(|host| {
        let page = host.pages.remove(&from)?;
        page.name.replace(key.clone());
        let state = page.state.clone();
        host.pages.insert(key.clone(), page);
        Some(state)
    });
    if let Some(state) = state {
        tell_state(app, key, &state);
    }
}

/// The page of a tab, or of a popup that `asked` for it.
fn make_page(
    app: &AppHandle,
    key: &Key,
    environment: &ICoreWebView2Environment,
    asked: Option<Asked>,
) {
    // Closed again while WebView2 started.
    let Some((name, frame, profile, incognito)) = with(key, |page| {
        let profile = page.profile.clone();
        (page.name.clone(), page.frame, profile, page.incognito)
    }) else {
        return;
    };
    let (app, maker) = (app.clone(), environment.clone());
    make_controller(environment, frame, &profile, incognito, move |controller| {
        // Closed in the meantime, and maybe opened again with a page of its own.
        if !is_current(&name) {
            if let Ok(controller) = controller {
                // SAFETY: nobody else has it.
                let _ = unsafe { controller.Close() };
            }
            return asked.map_or((), |asked| asked.answer(None));
        }
        // SAFETY: called on the thread of the windows with a controller that was just made.
        let made = controller
            .inspect_err(|_| forget(&maker))
            .and_then(|controller| unsafe {
                welcome(&app, &name, maker, controller, asked.is_none())
            });
        let key = name.borrow().clone();
        if let Some(asked) = asked {
            let live = made.as_ref().ok().and_then(|()| live(&key));
            asked.answer(live.as_ref().map(|live| &live.webview));
        }
        if let Err(error) = made {
            let reason = format!("The page could not be made: {}", error.message());
            give_up(&app, &key, &reason);
        }
    });
}

/// A page in `parent` that keeps its data in `profile`. `made` hears the result, also of a failure.
fn make_controller(
    environment: &ICoreWebView2Environment,
    parent: HWND,
    profile: &str,
    incognito: bool,
    made: impl FnOnce(Result<ICoreWebView2Controller>) + 'static,
) {
    let (made, failed) = once(made);
    let ready = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
        move |result, controller| {
            let controller = controller.ok_or_else(windows::core::Error::empty);
            made(result.and(controller));
            Ok(())
        },
    ));
    // SAFETY: called on the thread of the windows. The parent lives until its page is closed, which
    // also happens there.
    let asked = unsafe {
        environment
            .cast::<ICoreWebView2Environment10>()
            .and_then(|environment| {
                let options = environment.CreateCoreWebView2ControllerOptions()?;
                options.SetIsInPrivateModeEnabled(incognito)?;
                options.SetProfileName(&HSTRING::from(rules::profile_name(profile)))?;
                environment.CreateCoreWebView2ControllerWithOptions(parent, &options, &ready)
            })
    };
    if let Err(error) = asked {
        failed(Err(error));
    }
}

/// Closes the door to everything a page does not need, follows it, and goes to its first address.
/// The page of a popup is not sent anywhere: WebView2 does that itself.
///
/// # Safety
/// Only on the thread that made the controller.
unsafe fn welcome(
    app: &AppHandle,
    name: &Name,
    environment: ICoreWebView2Environment,
    controller: ICoreWebView2Controller,
    navigates: bool,
) -> Result<()> {
    let key = &name.borrow().clone();
    unsafe {
        let webview = controller.CoreWebView2()?;
        let live = Live {
            environment,
            controller,
            webview,
        };
        let Some((zoom, url)) = with(key, |page| {
            page.live = Some(live.clone());
            (page.state.zoom_factor, page.waiting_url.take())
        }) else {
            return live.controller.Close();
        };
        let settings = live.webview.Settings()?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetIsWebMessageEnabled(false)?;
        let settings = settings.cast::<ICoreWebView2Settings4>()?;
        settings.SetIsPasswordAutosaveEnabled(false)?;
        settings.SetIsGeneralAutofillEnabled(false)?;
        live.controller.SetZoomFactor(zoom)?;
        follow(app, name, &live)?;
        blame("the place of a new page", arrange(key));
        if !navigates {
            return Ok(());
        }
        live.webview
            .Navigate(&HSTRING::from(url.unwrap_or_else(|| "about:blank".into())))
    }
}

/// A text that WebView2 gives away.
fn text(get: impl FnOnce(*mut PWSTR) -> Result<()>) -> String {
    let mut text = PWSTR::null();
    match get(&mut text) {
        Ok(()) => take_pwstr(text),
        Err(_) => String::new(),
    }
}

fn flag(get: impl FnOnce(*mut BOOL) -> Result<()>) -> bool {
    let mut flag = BOOL::default();
    get(&mut flag).is_ok() && flag.as_bool()
}

fn fail(app: &AppHandle, key: &Key, code: i32, description: &str) {
    update(app, key, |state| {
        let (url, title) = match &state.nav_status {
            Nav::Loading { url, title } | Nav::Success { url, title } => {
                (url.clone(), title.clone())
            }
            Nav::LoadFailed { url, title, .. } => (url.clone(), title.clone()),
        };
        let description = description.to_owned();
        state.nav_status = Nav::LoadFailed {
            url,
            title,
            code,
            description,
            download: None,
        };
    });
}

/// The name and number Chromium has for the reason, which the app shows.
fn reason(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> (i32, &'static str) {
    match status {
        COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT => (-102, "ERR_CONNECTION_REFUSED"),
        COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED => (-105, "ERR_NAME_NOT_RESOLVED"),
        COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT => (-118, "ERR_CONNECTION_TIMED_OUT"),
        COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED => (-106, "ERR_INTERNET_DISCONNECTED"),
        COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET => (-101, "ERR_CONNECTION_RESET"),
        COREWEBVIEW2_WEB_ERROR_STATUS_SERVER_UNREACHABLE => (-109, "ERR_ADDRESS_UNREACHABLE"),
        COREWEBVIEW2_WEB_ERROR_STATUS_REDIRECT_FAILED => (-310, "ERR_TOO_MANY_REDIRECTS"),
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT => {
            (-200, "ERR_CERT_COMMON_NAME_INVALID")
        }
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED => (-201, "ERR_CERT_DATE_INVALID"),
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID => (-202, "ERR_CERT_INVALID"),
        _ => (-2, "ERR_FAILED"),
    }
}

/// Keeps the files a page sends away from the bar and the folder of WebView2, and follows them.
///
/// # Safety
/// Only on the thread that made the page.
unsafe fn follow_files(app: &AppHandle, name: &Name, webview: &ICoreWebView2) -> Result<()> {
    let folder = downloads::folder(&app.state::<Shell>().options.data_dir);
    let (app, name) = (app.clone(), name.clone());
    let starting = DownloadStartingEventHandler::create(Box::new(move |webview, arguments| {
        let (Some(webview), Some(arguments)) = (webview, arguments) else {
            return Ok(());
        };
        let key = name.borrow().clone();
        // SAFETY: the arguments live as long as the event, on the thread of the page.
        unsafe {
            arguments.SetHandled(true)?;
            let operation = arguments.DownloadOperation()?;
            let url = text(|out| operation.Uri(out));
            let wanted = PathBuf::from(text(|out| arguments.ResultFilePath(out)));
            let mut size = -1;
            operation.TotalBytesToReceive(&mut size)?;
            if matches!(text(|out| webview.Source(out)).as_str(), "" | "about:blank") {
                with(&key, |page| page.awaited = Some(url.clone()));
                let title = String::new();
                update(&app, &key, |state| {
                    state.nav_status = Nav::Loading {
                        url: url.clone(),
                        title,
                    }
                });
            }
            let number = HOST.with_borrow_mut(|host| {
                host.files += 1;
                host.files
            });
            let part = downloads::part(&folder, number, &wanted);
            let taken = with(&key, |page| {
                let fits =
                    page.files.len() < downloads::MOST_FILES && size <= downloads::MOST_BYTES;
                if fits {
                    page.files.push(GrowingFile {
                        number,
                        operation: operation.clone(),
                        part: part.clone(),
                    });
                }
                fits
            });
            let ready = taken == Some(true)
                && std::fs::create_dir_all(&folder).is_ok()
                && follow_file(
                    &app,
                    &operation,
                    number,
                    part.clone(),
                    url.clone(),
                    wanted.clone(),
                )
                .and_then(|()| arguments.SetResultFilePath(&HSTRING::from(part.as_path())))
                .is_ok();
            if !ready {
                arguments.SetCancel(true)?;
                file_ended(&app, &key, &url, &wanted, number, false);
            }
            Ok(())
        }
    }));
    unsafe {
        webview
            .cast::<ICoreWebView2_4>()?
            .add_DownloadStarting(&starting, &mut 0)
    }
}

/// # Safety
/// Only on the thread of the page that sends the file.
unsafe fn follow_file(
    app: &AppHandle,
    operation: &ICoreWebView2DownloadOperation,
    number: u64,
    part: PathBuf,
    url: String,
    wanted: PathBuf,
) -> Result<()> {
    let grown = BytesReceivedChangedEventHandler::create(Box::new(move |operation, _| {
        let Some(operation) = operation else {
            return Ok(());
        };
        let mut size = 0;
        // SAFETY: called on the thread of the page.
        unsafe {
            operation.BytesReceived(&mut size)?;
            if size > downloads::MOST_BYTES {
                operation.Cancel()?;
            }
        }
        Ok(())
    }));
    let app = app.clone();
    let changed = StateChangedEventHandler::create(Box::new(move |operation, _| {
        let Some(operation) = operation else {
            return Ok(());
        };
        let mut state = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
        // SAFETY: called on the thread of the page.
        unsafe { operation.State(&mut state)? };
        if state == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
            return Ok(());
        }
        // Nobody waits for the file of a closed tab.
        let whole = state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED && owner(number).is_some();
        let (app, part, url, wanted) = (app.clone(), part.clone(), url.clone(), wanted.clone());
        // To another drive it can take a while.
        std::thread::spawn(move || {
            let kept = if whole {
                downloads::keep(&part, &wanted).ok()
            } else {
                None
            };
            match &kept {
                Some(file) => crate::system::reveal(file),
                None => drop(std::fs::remove_file(&part)),
            }
            let (told, saved) = (app.clone(), kept.is_some());
            let file = kept.unwrap_or(wanted);
            let _ = app.run_on_main_thread(move || {
                if let Some(key) = owner(number) {
                    file_ended(&told, &key, &url, &file, number, saved);
                }
            });
        });
        Ok(())
    }));
    unsafe {
        operation.add_BytesReceivedChanged(&grown, &mut 0)?;
        operation.add_StateChanged(&changed, &mut 0)
    }
}

/// The page that a file belongs to, until that ended.
fn owner(number: u64) -> Option<Key> {
    HOST.with_borrow(|host| {
        let mut pages = host.pages.iter();
        let owner = pages.find(|(_, page)| page.files.iter().any(|file| file.number == number));
        owner.map(|(key, _)| key.clone())
    })
}

/// Tells what became of a file. A tab that has nothing else to show says it as well.
fn file_ended(app: &AppHandle, key: &Key, url: &str, file: &Path, number: u64, saved: bool) {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let waited = with(key, |page| {
        page.files.retain(|file| file.number != number);
        page.awaited.take_if(|awaited| awaited == url).is_some()
    });
    if waited == Some(true) {
        update(app, key, |state| {
            state.nav_status = Nav::LoadFailed {
                url: url.to_owned(),
                title: String::new(),
                code: -3,
                description: "ERR_ABORTED".to_owned(),
                download: saved.then(|| Download {
                    id: number.to_string(),
                    file_name: name.to_string(),
                }),
            };
        });
    }
    let (tab, file) = (key.1.as_str(), name.as_ref());
    tell(app, &key.0, &Told::Downloaded { tab, file, saved });
}

fn found(app: &AppHandle, key: &Key, find: Option<&ICoreWebView2Find>) {
    let Some(find) = find else {
        return;
    };
    let (mut active, mut matches) = (0, 0);
    // SAFETY: the search belongs to a page that is alive, on the thread it was made on.
    let read = unsafe {
        find.ActiveMatchIndex(&mut active)
            .and_then(|()| find.MatchCount(&mut matches))
    };
    if read.is_ok() {
        // The first one is 1, and without any it is -1.
        let told = Told::Found {
            tab: &key.1,
            active: active.max(0),
            matches,
        };
        tell(app, &key.0, &told);
    }
}

/// Links such as `ms-settings:` or `mailto:`, also those in a frame, would start other programs.
unsafe fn refuse_programs(webview: &ICoreWebView2) -> Result<()> {
    let Ok(webview) = webview.cast::<ICoreWebView2_18>() else {
        return Ok(());
    };
    let refuse = LaunchingExternalUriSchemeEventHandler::create(Box::new(move |_, arguments| {
        // SAFETY: the arguments live as long as the event.
        arguments.map_or(Ok(()), |arguments| unsafe { arguments.SetCancel(true) })
    }));
    unsafe { webview.add_LaunchingExternalUriScheme(&refuse, &mut 0) }
}

/// The same for the window of the app, which shows HTML files that others wrote.
pub fn keep_programs_shut(controller: &ICoreWebView2Controller) {
    // SAFETY: called on the thread of the windows with the page of a window that was just made.
    let refused = unsafe {
        controller
            .CoreWebView2()
            .and_then(|page| refuse_programs(&page))
    };
    blame("links to programs", refused);
}

/// # Safety
/// Only on the thread that made the page.
unsafe fn follow(app: &AppHandle, name: &Name, live: &Live) -> Result<()> {
    // Handlers live as long as the page, so the numbers to take them off again are not needed.
    let mut token = 0;
    let for_each = || (app.clone(), name.clone());
    let Live {
        controller,
        webview,
        ..
    } = live;
    unsafe {
        refuse_programs(webview)?;
        follow_files(app, name, webview)?;

        let (app, name) = for_each();
        let starting = NavigationStartingEventHandler::create(Box::new(move |_, arguments| {
            let key = name.borrow().clone();
            let Some(arguments) = arguments else {
                return Ok(());
            };
            let url = text(|out| arguments.Uri(out));
            if !rules::may_open(&url) {
                return arguments.SetCancel(true);
            }
            let mut navigation = 0;
            arguments.NavigationId(&mut navigation)?;
            with(&key, |page| {
                page.navigation = navigation;
                page.awaited = None;
            });
            update(&app, &key, |state| {
                state.nav_status = Nav::Loading {
                    url,
                    title: String::new(),
                };
            });
            Ok(())
        }));
        webview.add_NavigationStarting(&starting, &mut token)?;

        // A page cannot send its frames to local files or other programs either.
        let frame = NavigationStartingEventHandler::create(Box::new(move |_, arguments| {
            let Some(arguments) = arguments else {
                return Ok(());
            };
            let allowed = rules::may_open(&text(|out| arguments.Uri(out)));
            if allowed {
                Ok(())
            } else {
                arguments.SetCancel(true)
            }
        }));
        webview.add_FrameNavigationStarting(&frame, &mut token)?;

        let (app, name) = for_each();
        let completed =
            NavigationCompletedEventHandler::create(Box::new(move |webview, arguments| {
                let key = name.borrow().clone();
                let (Some(webview), Some(arguments)) = (webview, arguments) else {
                    return Ok(());
                };
                let mut navigation = 0;
                arguments.NavigationId(&mut navigation)?;
                let counts =
                    |page: &mut Page| page.navigation == navigation && page.awaited.is_none();
                if with(&key, counts) != Some(true) {
                    return Ok(());
                }
                let mut answer = 0;
                if let Ok(arguments) =
                    arguments.cast::<ICoreWebView2NavigationCompletedEventArgs2>()
                {
                    let _ = arguments.HttpStatusCode(&mut answer);
                }
                let mut status = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN;
                arguments.WebErrorStatus(&mut status)?;
                // A page that says "not found" is still a page. A download or a stop leaves the old one.
                let loaded = flag(|out| arguments.IsSuccess(out))
                    || answer > 0
                    || status == COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED
                    || status == COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED;
                if loaded {
                    let (url, title) = (
                        text(|out| webview.Source(out)),
                        text(|out| webview.DocumentTitle(out)),
                    );
                    update(&app, &key, |state| {
                        state.nav_status = Nav::Success { url, title }
                    });
                } else {
                    let (code, description) = reason(status);
                    fail(&app, &key, code, description);
                }
                Ok(())
            }));
        webview.add_NavigationCompleted(&completed, &mut token)?;

        let (app, name) = for_each();
        let history = HistoryChangedEventHandler::create(Box::new(move |webview, _| {
            let key = name.borrow().clone();
            let Some(webview) = webview else {
                return Ok(());
            };
            let (back, forward) = (
                flag(|out| webview.CanGoBack(out)),
                flag(|out| webview.CanGoForward(out)),
            );
            update(&app, &key, |state| {
                (state.can_go_back, state.can_go_forward) = (back, forward)
            });
            Ok(())
        }));
        webview.add_HistoryChanged(&history, &mut token)?;

        // Apps on one page change their address without loading anything.
        let (app, name) = for_each();
        let source = SourceChangedEventHandler::create(Box::new(move |webview, _| {
            let key = name.borrow().clone();
            let Some(webview) = webview else {
                return Ok(());
            };
            let now = text(|out| webview.Source(out));
            update(&app, &key, |state| {
                if let Nav::Success { url, .. } = &mut state.nav_status {
                    *url = now;
                }
            });
            Ok(())
        }));
        webview.add_SourceChanged(&source, &mut token)?;

        let (app, name) = for_each();
        let titled = DocumentTitleChangedEventHandler::create(Box::new(move |webview, _| {
            let key = name.borrow().clone();
            let Some(webview) = webview else {
                return Ok(());
            };
            let now = text(|out| webview.DocumentTitle(out));
            update(&app, &key, |state| {
                if let Nav::Success { title, .. } | Nav::Loading { title, .. } =
                    &mut state.nav_status
                {
                    *title = now;
                }
            });
            Ok(())
        }));
        webview.add_DocumentTitleChanged(&titled, &mut token)?;

        // A new window becomes a tab of the panel.
        let (app, name) = for_each();
        let asked = NewWindowRequestedEventHandler::create(Box::new(move |_, arguments| {
            let key = name.borrow().clone();
            let Some(arguments) = arguments else {
                return Ok(());
            };
            let url = text(|out| arguments.Uri(out));
            let wanted = flag(|out| arguments.IsUserInitiated(out));
            let blank = matches!(url.as_str(), "" | "about:blank");
            let web = url.starts_with("http") && rules::may_open(&url);
            if !wanted || !(web || blank) {
                return arguments.SetHandled(true);
            }
            // A window of a certain size, without a toolbar or without an address yet is one that a
            // script goes on talking to. A link gets a tab of its own.
            let sized = arguments.WindowFeatures().is_ok_and(|features| {
                flag(|out| features.HasSize(out))
                    || flag(|out| features.HasPosition(out))
                    || !flag(|out| features.ShouldDisplayToolbar(out))
            });
            if sized || blank {
                return make_popup(&app, &key, arguments.clone(), &url)
                    .inspect_err(|error| eprintln!("browser panel, a popup: {error}"))
                    .or_else(|_| arguments.SetHandled(true));
            }
            arguments.SetHandled(true)?;
            let told = Told::Link {
                tab: &key.1,
                url: &url,
                popup: None,
            };
            tell(&app, &key.0, &told);
            Ok(())
        }));
        webview.add_NewWindowRequested(&asked, &mut token)?;

        // Only for pages that another page opened, as in every browser.
        let (app, name) = for_each();
        let closing = WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
            let key = name.borrow().clone();
            let popup = with(&key, |page| {
                page.closed = page.popup;
                page.popup
            });
            if popup == Some(true) {
                tell(&app, &key.0, &Told::Closed { tab: &key.1 });
            }
            Ok(())
        }));
        webview.add_WindowCloseRequested(&closing, &mut token)?;

        if let Ok(find) = webview
            .cast::<ICoreWebView2_28>()
            .and_then(|webview| webview.Find())
        {
            let (app, name) = for_each();
            let counted = FindMatchCountChangedEventHandler::create(Box::new(move |find, _| {
                let key = name.borrow().clone();
                found(&app, &key, find.as_ref());
                Ok(())
            }));
            find.add_MatchCountChanged(&counted, &mut token)?;
            let (app, name) = for_each();
            let stepped =
                FindActiveMatchIndexChangedEventHandler::create(Box::new(move |find, _| {
                    let key = name.borrow().clone();
                    found(&app, &key, find.as_ref());
                    Ok(())
                }));
            find.add_ActiveMatchIndexChanged(&stepped, &mut token)?;
        }

        // Camera, microphone, place, messages, reading the clipboard: nobody is asked, all are off.
        let permission = PermissionRequestedEventHandler::create(Box::new(move |_, arguments| {
            let Some(arguments) = arguments else {
                return Ok(());
            };
            arguments.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)
        }));
        webview.add_PermissionRequested(&permission, &mut token)?;

        let (app, name) = for_each();
        let maker = live.environment.clone();
        let broken = ProcessFailedEventHandler::create(Box::new(move |_, arguments| {
            let key = name.borrow().clone();
            let Some(arguments) = arguments else {
                return Ok(());
            };
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED;
            arguments.ProcessFailedKind(&mut kind)?;
            match kind {
                COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => {
                    // Nothing of it is left to talk to.
                    forget(&maker);
                    give_up(&app, &key, "The browser stopped");
                }
                COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => {
                    fail(&app, &key, -2, "The page stopped");
                }
                _ => {}
            }
            Ok(())
        }));
        webview.add_ProcessFailed(&broken, &mut token)?;

        if let Ok(webview) = webview.cast::<ICoreWebView2_8>() {
            let (app, name) = for_each();
            let playing =
                IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |webview, _| {
                    let key = name.borrow().clone();
                    let Some(webview) = webview else {
                        return Ok(());
                    };
                    let webview = webview.cast::<ICoreWebView2_8>()?;
                    let audible = flag(|out| webview.IsDocumentPlayingAudio(out));
                    update(&app, &key, |state| state.audible = audible);
                    Ok(())
                }));
            webview.add_IsDocumentPlayingAudioChanged(&playing, &mut token)?;
            let (app, name) = for_each();
            let muted = IsMutedChangedEventHandler::create(Box::new(move |webview, _| {
                let key = name.borrow().clone();
                let Some(webview) = webview else {
                    return Ok(());
                };
                let webview = webview.cast::<ICoreWebView2_8>()?;
                let muted = flag(|out| webview.IsMuted(out));
                update(&app, &key, |state| state.audio_muted = muted);
                Ok(())
            }));
            webview.add_IsMutedChanged(&muted, &mut token)?;
        }

        let (app, name) = for_each();
        let zoomed = ZoomFactorChangedEventHandler::create(Box::new(move |controller, _| {
            let key = name.borrow().clone();
            let Some(controller) = controller else {
                return Ok(());
            };
            let mut factor = 1.0;
            controller.ZoomFactor(&mut factor)?;
            // It says 1.1000000000000001 for 110 %.
            let factor = (factor * 100.0).round() / 100.0;
            update(&app, &key, |state| state.zoom_factor = factor);
            Ok(())
        }));
        controller.add_ZoomFactorChanged(&zoomed, &mut token)?;

        let (app, name) = for_each();
        let focused = FocusChangedEventHandler::create(Box::new(move |_, _| {
            let key = name.borrow().clone();
            tell(&app, &key.0, &Told::Focus { tab: &key.1 });
            Ok(())
        }));
        controller.add_GotFocus(&focused, &mut token)?;

        let (app, name) = for_each();
        let pressed = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, arguments| {
            let key = name.borrow().clone();
            let Some(arguments) = arguments else {
                return Ok(());
            };
            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_UP;
            arguments.KeyEventKind(&mut kind)?;
            if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
            {
                return Ok(());
            }
            let mut code = 0;
            arguments.VirtualKey(&mut code)?;
            let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
            arguments.PhysicalKeyStatus(&mut status)?;
            let down = |key: u16| GetKeyState(key.into()) < 0;
            let held = Held {
                ctrl: down(VK_CONTROL.0),
                alt: down(VK_MENU.0),
                shift: down(VK_SHIFT.0),
                windows: down(VK_LWIN.0) || down(VK_RWIN.0),
            };
            // AltGr counts as Ctrl and Alt, but it writes signs.
            if held.ctrl && down(VK_RMENU.0) {
                return Ok(());
            }
            let press = HOST.with_borrow(|host| {
                rules::app_key(code, held, status.WasKeyDown.as_bool(), &host.keys)
            });
            let Some(press) = press else {
                return Ok(());
            };
            arguments.SetHandled(true)?;
            if !press.keeps_page_focus() {
                focus_app(&app, &key.0);
            }
            let (tab, press) = (key.1.as_str(), &press);
            tell(&app, &key.0, &Told::Key { tab, press });
            Ok(())
        }));
        controller.add_AcceleratorKeyPressed(&pressed, &mut token)?;
    }
    Ok(())
}

/// Draws a page smaller than it takes itself to be, which its zoom would tell the person about. The
/// app also says when the window comes to another screen.
unsafe fn scale(controller: &ICoreWebView2Controller, scale: f64) -> Result<()> {
    if !(0.05..=10.0).contains(&scale) {
        return Ok(());
    }
    unsafe {
        let controller = controller.cast::<ICoreWebView2Controller3>()?;
        controller.SetShouldDetectMonitorScaleChanges(false)?;
        controller.SetRasterizationScale(scale)
    }
}

/// Puts a page where the app wants it.
fn arrange(key: &Key) -> Result<()> {
    let Some((frame, live, place)) = with(key, |page| {
        (page.frame, page.live.clone(), page.place.clone())
    }) else {
        return Ok(());
    };
    let (width, height) = (place.area.width.max(1), place.area.height.max(1));
    let seen = if place.shown && !place.covered {
        SWP_SHOWWINDOW
    } else {
        SWP_HIDEWINDOW
    };
    // SAFETY: the frame and the page are alive, and this is the thread they were made on.
    unsafe {
        if let Some(live) = &live {
            // Hidden tabs stop drawing. A covered one goes on, so that it is back at once.
            live.controller.SetIsVisible(place.shown)?;
            blame("the scale of a page", scale(&live.controller, place.scale));
            let (left, top) = (place.page.x - place.area.x, place.page.y - place.area.y);
            live.controller.SetBounds(RECT {
                left,
                top,
                right: left + place.page.width.max(1),
                bottom: top + place.page.height.max(1),
            })?;
        }
        let shape = if place.holes.is_empty() {
            None
        } else {
            let shape = CreateRectRgn(0, 0, width, height);
            for hole in &place.holes {
                let (left, top) = (hole.area.x - place.area.x, hole.area.y - place.area.y);
                let (right, bottom) = (left + hole.area.width, top + hole.area.height);
                let round = 2 * hole.radius;
                // A round one leaves out its last row and column.
                let hole = if round > 0 {
                    CreateRoundRectRgn(left, top, right + 1, bottom + 1, round, round)
                } else {
                    CreateRectRgn(left, top, right, bottom)
                };
                CombineRgn(Some(shape), Some(shape), Some(hole), RGN_DIFF);
                let _ = DeleteObject(hole.into());
            }
            Some(shape)
        };
        // The shape belongs to the system from here on.
        SetWindowRgn(frame, shape, true);
        let (x, y) = (place.area.x, place.area.y);
        SetWindowPos(
            frame,
            Some(HWND_TOP),
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | seen,
        )?;
    }
    focus_when_shown(key)
}

/// Gives a PNG of what the page shows. Without one, `done` is dropped.
pub fn picture(label: &str, tab: &str, done: impl FnOnce(Vec<u8>) + 'static) {
    let Some(live) = live(&(label.to_owned(), tab.to_owned())) else {
        return;
    };
    // SAFETY: the page is alive, and this is the thread it was made on.
    let taken = unsafe {
        CreateStreamOnHGlobal(Default::default(), true).and_then(|stream| {
            let written = stream.clone();
            let ready = CapturePreviewCompletedHandler::create(Box::new(move |result| {
                result?;
                done(read(&written)?);
                Ok(())
            }));
            live.webview.CapturePreview(
                COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                &stream,
                &ready,
            )
        })
    };
    blame("a picture", taken);
}

fn read(stream: &IStream) -> Result<Vec<u8>> {
    let mut content = Vec::new();
    let mut part = vec![0_u8; 256 * 1024];
    // SAFETY: `part` is as long as is said, and `count` is how much of it was written.
    unsafe {
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        loop {
            let mut count = 0;
            stream
                .Read(
                    part.as_mut_ptr().cast(),
                    part.len() as u32,
                    Some(&mut count),
                )
                .ok()?;
            if count == 0 {
                return Ok(content);
            }
            content.extend_from_slice(&part[..count as usize]);
        }
    }
}

fn of_window(label: &str) -> Vec<(Live, bool)> {
    HOST.with_borrow(|host| {
        let own = host.pages.iter().filter(|((window, _), _)| window == label);
        own.filter_map(|(_, page)| Some((page.live.clone()?, page.place.shown)))
            .collect()
    })
}

/// Lists and messages of a page are windows of their own, which have to hear that they moved.
pub fn moved(label: &str) {
    for (page, _) in of_window(label) {
        // SAFETY: the page is alive, and this is the thread it was made on.
        unsafe {
            blame(
                "a moved window",
                page.controller.NotifyParentWindowPositionChanged(),
            );
        }
    }
}

/// Nobody sees a page of a minimized window, so it stops drawing.
pub fn minimized(label: &str, away: bool) {
    for (page, shown) in of_window(label) {
        // SAFETY: the page is alive, and this is the thread it was made on.
        unsafe {
            blame(
                "a minimized window",
                page.controller.SetIsVisible(shown && !away),
            )
        };
    }
}

fn close(key: &Key) {
    let Some(page) = HOST.with_borrow_mut(|host| host.pages.remove(key)) else {
        return;
    };
    // SAFETY: nobody else has the page any more. The frame may be gone with its window.
    unsafe {
        for file in page.files {
            let _ = file.operation.Cancel();
            let _ = std::fs::remove_file(file.part);
        }
        if let Some(live) = page.live {
            let _ = live.controller.Close();
        }
        let _ = DestroyWindow(page.frame);
    }
}

pub fn close_all(label: &str) {
    let keys: Vec<Key> = HOST.with_borrow(|host| {
        host.pages
            .keys()
            .filter(|(window, _)| window == label)
            .cloned()
            .collect()
    });
    for key in keys {
        close(&key);
    }
}
