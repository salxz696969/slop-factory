//! The pages, with WebView2 itself. Each is in a child window of the app's window.
//!
//! WebView2 calls back in the middle of a call, so no call to it may happen while `HOST` is borrowed: take
//! what is needed out of it first. A callback names its page by a number that is never used again, so one
//! that comes after the page was closed finds nothing.

use crate::fingers::Fingers;
use crate::keyboard::{Holder, Next, compare, must_ask};
use crate::touchpad::Touchpad;
use crate::wire::{Action, Area, Chord, Event, Nav, PageId, Place, Profile, State, Window, tell, wake_with};
use crate::{Setup, loader, rules};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, ClientToScreen, CombineRgn, CreateCompatibleBitmap,
    CreateCompatibleDC, CreateRectRgn, CreateRoundRectRgn, CreateSolidBrush, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    GetDC, GetDIBits, InvalidateRect, RGN_DIFF, ReleaseDC, SRCCOPY, SelectObject, SetWindowRgn, WindowFromDC,
};
use windows::Win32::Graphics::OpenGL::wglGetCurrentDC;
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{IStream, STREAM_SEEK_SET};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetActiveWindow, GetAsyncKeyState, GetFocus, GetKeyState, SetFocus, VK_CONTROL, VK_LBUTTON, VK_LCONTROL, VK_LWIN,
    VK_MBUTTON, VK_MENU, VK_RBUTTON, VK_RCONTROL, VK_RMENU, VK_RWIN, VK_SHIFT, VK_XBUTTON1, VK_XBUTTON2,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DM_POINTERHITTEST, DefWindowProcW, DestroyWindow, GetClientRect, GetForegroundWindow, GetParent,
    HWND_TOP, IsChild, IsIconic, PostMessageW, RegisterClassW, SC_KEYMENU, SIZE_MINIMIZED, SWP_HIDEWINDOW,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SetParent, SetWindowPos, WA_INACTIVE, WINDOW_EX_STYLE, WM_ACTIVATE, WM_APP,
    WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEWHEEL, WM_MOVE, WM_NCDESTROY, WM_POINTERDOWN, WM_RBUTTONDOWN, WM_SETFOCUS,
    WM_SIZE, WM_SYSCOMMAND, WM_XBUTTONDOWN, WNDCLASSW, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
};
use windows::core::{BOOL, Error, HSTRING, Interface, PCWSTR, PWSTR, Result, w};

/// Files bigger than this are not read out of WebView2: icons and pictures are far smaller.
const MOST_BYTES: usize = 64 << 20;

#[derive(Clone)]
struct Live {
    controller: ICoreWebView2Controller,
    webview: ICoreWebView2,
}

/// A page that another one opened. That one waits until it is there.
struct Asked {
    arguments: ICoreWebView2NewWindowRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}

struct Download {
    arguments: ICoreWebView2DownloadStartingEventArgs,
    deferral: ICoreWebView2Deferral,
}

/// A question of the page about the camera, the microphone, the place or the clipboard.
struct Permission {
    arguments: ICoreWebView2PermissionRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}

struct Page {
    window: Window,
    /// Holds the page. Its place, shape and visibility are those of the page.
    frame: HWND,
    /// Not there yet while WebView2 starts.
    live: Option<Live>,
    profile: Profile,
    /// Where to go once the page is there.
    waiting_url: Option<String>,
    waiting_focus: bool,
    asked: Option<Asked>,
    /// The server of the app, for a page of the app itself. It goes nowhere else.
    own: Option<String>,
    place: Place,
    /// Its own scale while it is drawn larger, to go back to.
    usual: Option<f64>,
    state: State,
    /// The navigation that counts. An older one can still report its end.
    navigation: u64,
    downloads: HashMap<u64, Download>,
    permissions: HashMap<u64, Permission>,
    /// The words that are looked for, and the session that looks for them.
    find: Option<ICoreWebView2Find>,
}

#[derive(Default)]
enum Environment {
    #[default]
    None,
    /// The pages that wait for it.
    Coming(Vec<PageId>),
    There(ICoreWebView2Environment),
}

#[derive(Default)]
struct Host {
    folder: PathBuf,
    closed: Vec<rules::Closed>,
    environment: Environment,
    pages: HashMap<PageId, Page>,
    /// The page that has the keyboard, or gets it back with its window.
    keyboard: Option<PageId>,
    /// When the app gave the keyboard to a page last. That page says so a little later.
    gave: Option<Instant>,
    keys: HashMap<Chord, bool>,
    /// The same for the pages of the app itself.
    own_keys: HashMap<Chord, bool>,
    watched: HashSet<isize>,
    /// How far two fingers on the touchpad went apart over each window, in notches of a wheel.
    pinched: HashMap<isize, f32>,
    /// None for a window where Windows cannot tell it.
    touchpads: HashMap<isize, Option<Rc<Touchpad>>>,
}

thread_local! {
    static HOST: RefCell<Host> = RefCell::default();
}

fn host<T>(look: impl FnOnce(&mut Host) -> T) -> T {
    HOST.with_borrow_mut(look)
}

fn with<T>(id: PageId, look: impl FnOnce(&mut Page) -> T) -> Option<T> {
    host(|host| host.pages.get_mut(&id).map(look))
}

fn live(id: PageId) -> Option<Live> {
    with(id, |page| page.live.clone()).flatten()
}

fn may_open(address: &str) -> bool {
    host(|host| rules::may_open(address, &host.closed))
}

fn blame(what: &str, result: Result<()>) {
    if let Err(error) = result {
        eprintln!("browser panel, {what}: {error}");
    }
}

/// Changes what is known about a page, and tells it when that is new.
fn update(id: PageId, change: impl FnOnce(&mut State)) {
    let state = with(id, |page| {
        let before = page.state.clone();
        change(&mut page.state);
        (page.state != before).then(|| page.state.clone())
    });
    if let Some(Some(state)) = state {
        tell(id, Event::State(state));
    }
}

pub fn configure(setup: Setup) {
    wake_with(setup.wake);
    host(|host| (host.folder, host.closed) = (setup.folder, setup.closed));
}

/// The keys that belong to the app also while a page has the keyboard, and whether the page loses it with them.
pub fn want_keys(keys: impl IntoIterator<Item = (Chord, bool)>) {
    host(|host| host.keys = keys.into_iter().collect());
}

/// Whether the page has the keyboard, or gets it as soon as its window has it.
pub fn want_own_keys(keys: impl IntoIterator<Item = (Chord, bool)>) {
    host(|host| host.own_keys = keys.into_iter().collect());
}

/// Pages hear these keys themselves here.
pub fn edit(_: &str) -> bool {
    false
}

/// Whether there are pages of the app itself.
pub fn shows_files() -> bool {
    true
}

/// A page of the app itself, which may reach its server and talk with the window. It shows nothing but what is under
/// `/viewer/` there, and keeps nothing.
pub fn open_own(window: Window, url: &str) -> PageId {
    let server = url.find("/viewer/").map(|end| url[..end].to_owned()).unwrap_or_default();
    open_page(window, url, Profile { name: "own".into(), private: true }, 1.0, None, Some(server))
}

/// Whether this page may go there.
fn may_go(id: PageId, url: &str) -> bool {
    match with(id, |page| page.own.clone()).flatten() {
        Some(server) => is_own(&server, url),
        None => may_open(url),
    }
}

fn is_own(server: &str, url: &str) -> bool {
    url.strip_prefix(server).is_some_and(|rest| !server.is_empty() && rest.starts_with("/viewer/"))
        || ["blob:", "about:"].iter().any(|start| url.starts_with(start))
}

pub fn has_keyboard(id: PageId) -> bool {
    host(|host| host.keyboard == Some(id))
}

/// Whether the page has the keyboard and its window is the one the person works in.
pub fn has_person(id: PageId) -> bool {
    let window = with(id, |page| page.window);
    // SAFETY: this only looks something up.
    has_keyboard(id) && window.is_some_and(|window| handle(window) == unsafe { GetForegroundWindow() })
}

/// The window that is being drawn with OpenGL. Only while a picture of it is made.
pub fn window_being_drawn() -> Option<Window> {
    // SAFETY: both only look something up, and give nothing when there is nothing.
    let window = unsafe { WindowFromDC(wglGetCurrentDC()) };
    (!window.is_invalid()).then_some(Window(window.0 as isize))
}

fn handle(window: Window) -> HWND {
    HWND(window.0 as *mut core::ffi::c_void)
}

/// Opens a page in this window. It shows once it has a place.
pub fn open(window: Window, url: &str, profile: Profile, zoom: f64) -> PageId {
    open_page(window, url, profile, zoom, None, None)
}

fn open_page(
    window: Window,
    url: &str,
    profile: Profile,
    zoom: f64,
    asked: Option<Asked>,
    own: Option<String>,
) -> PageId {
    let id = PageId::new();
    let result = watch(window).and_then(|()| make_frame(window));
    let frame = match result {
        Ok(frame) => frame,
        Err(error) => {
            tell(id, Event::Gone(format!("The page has no window: {}", error.message())));
            return id;
        }
    };
    let state = State {
        url: url.to_owned(),
        title: String::new(),
        nav: Nav::Loading,
        can_go_back: false,
        can_go_forward: false,
        zoom,
        muted: false,
        audible: false,
    };
    let allowed = own.as_ref().map_or_else(|| may_open(url), |server| is_own(server, url));
    let page = Page {
        window,
        frame,
        live: None,
        profile,
        // A page that another one opened is taken where it should go by that one.
        waiting_url: asked.is_none().then(|| if allowed { url.to_owned() } else { "about:blank".into() }),
        waiting_focus: false,
        asked,
        own,
        place: Place::default(),
        usual: None,
        state: state.clone(),
        navigation: 0,
        downloads: HashMap::new(),
        permissions: HashMap::new(),
        find: None,
    };
    enum Next {
        Make,
        Wait,
        Use(ICoreWebView2Environment),
    }
    let next = host(|host| {
        host.pages.insert(id, page);
        match &mut host.environment {
            Environment::None => {
                host.environment = Environment::Coming(vec![id]);
                Next::Make
            }
            Environment::Coming(waiting) => {
                waiting.push(id);
                Next::Wait
            }
            Environment::There(environment) => Next::Use(environment.clone()),
        }
    });
    tell(id, Event::State(state));
    match next {
        Next::Make => {
            if let Err(error) = make_environment() {
                no_browser(&error);
            }
        }
        Next::Wait => {}
        Next::Use(environment) => {
            if let Err(error) = make_page(id, &environment) {
                give_up(id, &format!("The page could not be made: {}", error.message()));
            }
        }
    }
    id
}

/// Every page that waits says that it cannot load, and the next one tries again.
fn no_browser(error: &Error) {
    let waiting = host(|host| std::mem::take(&mut host.environment));
    if let Environment::Coming(waiting) = waiting {
        // Windows says "The system cannot find the file specified" when there is no WebView2.
        let missing = error.code() == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND.to_hresult();
        let reason = match missing {
            true => crate::MISSING.to_owned(),
            false => format!("WebView2 did not start: {}", error.message()),
        };
        for id in waiting {
            give_up(id, &reason);
        }
    }
}

/// Takes a page away and says why. The app makes a new one when it is loaded again.
fn give_up(id: PageId, reason: &str) {
    if with(id, |_| ()).is_some() {
        close(id);
        tell(id, Event::Gone(reason.to_owned()));
    }
}

fn make_environment() -> Result<()> {
    let folder = host(|host| host.folder.clone());
    let options = CoreWebView2EnvironmentOptions::default();
    let ready = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, environment| {
        let environment = match (result, environment) {
            (Ok(()), Some(environment)) => environment,
            (result, _) => {
                no_browser(&result.err().unwrap_or_else(Error::empty));
                return Ok(());
            }
        };
        let waiting = host(|host| {
            let before = std::mem::take(&mut host.environment);
            // All pages may be closed again by now, and then nothing of the browser stays.
            if !host.pages.is_empty() {
                host.environment = Environment::There(environment.clone());
            }
            before
        });
        if let Environment::Coming(waiting) = waiting {
            for id in waiting {
                if let Err(error) = make_page(id, &environment) {
                    give_up(id, &format!("The page could not be made: {}", error.message()));
                }
            }
        }
        Ok(())
    }));
    // SAFETY: called on the thread of the windows, which has a message loop.
    unsafe {
        // SmartScreen stays on, because these pages are strangers.
        options.set_additional_browser_arguments("--disable-features=msWebOOUI,msPdfOOUI".into());
        // Reports of crashes stay on this computer.
        options.set_is_custom_crash_reporting_enabled(true);
        loader::create_environment(&folder, &ICoreWebView2EnvironmentOptions::from(options), &ready)
    }
}

fn make_page(id: PageId, environment: &ICoreWebView2Environment) -> Result<()> {
    // Closed again while WebView2 started.
    let Some((frame, profile)) = with(id, |page| (page.frame, page.profile.clone())) else {
        return Ok(());
    };
    let ready = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |result, controller| {
        let made = result.and_then(|()| {
            let controller = controller.ok_or_else(Error::empty)?;
            // SAFETY: called on the thread of the windows with a controller that was just made.
            unsafe { welcome(id, controller) }
        });
        if let Err(error) = made {
            give_up(id, &format!("The page could not be made: {}", error.message()));
        }
        Ok(())
    }));
    // SAFETY: the frame lives until the page is closed, which also happens on this thread.
    unsafe {
        let environment = environment.cast::<ICoreWebView2Environment10>()?;
        let options = environment.CreateCoreWebView2ControllerOptions()?;
        options.SetIsInPrivateModeEnabled(profile.private)?;
        options.SetProfileName(&HSTRING::from(rules::profile_name(&profile.name)))?;
        environment.CreateCoreWebView2ControllerWithOptions(frame, &options, &ready)
    }
}

/// Closes the door to everything a page does not need, follows it, and goes to its first address.
///
/// # Safety
/// Only on the thread that made the controller.
unsafe fn welcome(id: PageId, controller: ICoreWebView2Controller) -> Result<()> {
    unsafe {
        let webview = controller.CoreWebView2()?;
        let live = Live { controller, webview };
        // Closed again in the meantime.
        let Some((zoom, url, focus, asked)) = with(id, |page| {
            page.live = Some(live.clone());
            (page.state.zoom, page.waiting_url.take(), page.waiting_focus, page.asked.take())
        }) else {
            return live.controller.Close();
        };
        let ready = prepare(id, &live, zoom);
        if let Some(asked) = asked {
            // The page that asked waits in any case, so it always gets an answer.
            if ready.is_ok() {
                blame("a new window", asked.arguments.SetNewWindow(&live.webview));
            }
            blame("a new window", asked.deferral.Complete());
        }
        ready?;
        blame("the place of a new page", arrange(id));
        if focus {
            blame("the focus of a new page", give_keyboard(&live.controller));
        }
        match url {
            Some(url) => live.webview.Navigate(&HSTRING::from(url)),
            None => Ok(()),
        }
    }
}

/// # Safety
/// Only on the thread that made the page.
unsafe fn prepare(id: PageId, live: &Live, zoom: f64) -> Result<()> {
    unsafe {
        let settings = live.webview.Settings()?;
        // As in Chrome: F12 opens the tools for developers, and passwords and addresses are offered and kept, each
        // in the profile of the page. A private page keeps nothing after it closes.
        let own = with(id, |page| page.own.is_some()).unwrap_or(false);
        settings.SetAreDevToolsEnabled(!own)?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetIsWebMessageEnabled(own)?;
        let settings = settings.cast::<ICoreWebView2Settings4>()?;
        let keeps = with(id, |page| !page.profile.private).unwrap_or(false);
        settings.SetIsPasswordAutosaveEnabled(keeps)?;
        settings.SetIsGeneralAutofillEnabled(keeps)?;
        live.controller.SetZoomFactor(zoom)?;
        if own {
            hear_own(id, &live.webview)?;
        } else {
            close_servers(&live.webview)?;
        }
        follow(id, live)
    }
}

/// Takes what a page of the app itself says.
///
/// # Safety
/// Only on the thread that made the page.
unsafe fn hear_own(id: PageId, webview: &ICoreWebView2) -> Result<()> {
    let mut token = 0;
    let said = WebMessageReceivedEventHandler::create(Box::new(move |_, arguments| {
        let Some(arguments) = arguments else { return Ok(()) };
        // SAFETY: called on the thread of the page with arguments that are alive.
        let (from, words) =
            unsafe { (text(|out| arguments.Source(out)), text(|out| arguments.TryGetWebMessageAsString(out))) };
        if may_go(id, &from) {
            tell(id, Event::Said(words));
        }
        Ok(())
    }));
    unsafe { webview.add_WebMessageReceived(&said, &mut token) }
}

/// Requests to the servers of the app get no further than here, whatever part of a page makes them.
///
/// # Safety
/// Only on the thread that made the page.
unsafe fn close_servers(webview: &ICoreWebView2) -> Result<()> {
    let mut token = 0;
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |webview, arguments| {
        let (Some(webview), Some(arguments)) = (webview, arguments) else {
            return Ok(());
        };
        // SAFETY: called on the thread of the page with arguments that are alive.
        unsafe {
            let request = arguments.Request()?;
            let url = text(|out| request.Uri(out));
            if host(|host| rules::is_closed(&url, &host.closed)) {
                let environment = webview.cast::<ICoreWebView2_2>()?.Environment()?;
                let answer = environment.CreateWebResourceResponse(None, 403, w!("Forbidden"), w!(""))?;
                arguments.SetResponse(&answer)?;
            }
        }
        Ok(())
    }));
    let closed = host(|host| host.closed.clone());
    unsafe {
        webview.add_WebResourceRequested(&handler, &mut token)?;
        for closed in closed {
            let pattern = HSTRING::from(closed.pattern());
            match webview.cast::<ICoreWebView2_22>() {
                Ok(webview) => webview.AddWebResourceRequestedFilterWithRequestSourceKinds(
                    &pattern,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                )?,
                Err(_) => webview.AddWebResourceRequestedFilter(&pattern, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?,
            }
        }
    }
    Ok(())
}

pub fn act(id: PageId, action: Action) {
    let result = match (action, live(id)) {
        (Action::Navigate(url), live) => navigate(id, live, url),
        // SAFETY: the page is alive, and this is the thread it was made on.
        (action, Some(live)) => unsafe { act_on(id, &live, action) },
        (Action::Protocol { number, .. }, None) => {
            tell(id, Event::Answer { number, outcome: Err("The page is not ready yet.".into()) });
            Ok(())
        }
        (Action::Focus, None) => {
            with(id, |page| page.waiting_focus = true);
            Ok(())
        }
        _ => Ok(()),
    };
    blame("a request of the app", result);
}

fn navigate(id: PageId, live: Option<Live>, url: String) -> Result<()> {
    if !may_open(&url) {
        return Ok(());
    }
    let Some(live) = live else {
        with(id, |page| page.waiting_url = Some(url));
        return Ok(());
    };
    update(id, |state| (state.nav, state.url, state.title) = (Nav::Loading, url.clone(), String::new()));
    // SAFETY: the page is alive, and this is the thread it was made on.
    unsafe { live.webview.Navigate(&HSTRING::from(url)) }
}

/// # Safety
/// Only on the thread that made the page.
unsafe fn act_on(id: PageId, live: &Live, action: Action) -> Result<()> {
    let Live { controller, webview } = live;
    unsafe {
        match action {
            Action::Back => webview.GoBack(),
            Action::Forward => webview.GoForward(),
            Action::Reload => webview.Reload(),
            Action::Stop => webview.Stop(),
            Action::HardReload => {
                let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|result, _| result));
                webview.CallDevToolsProtocolMethod(w!("Page.reload"), w!(r#"{"ignoreCache":true}"#), &done)
            }
            Action::Zoom(factor) => {
                let factor = factor.clamp(0.25, 5.0);
                controller.SetZoomFactor(factor)?;
                // Programmatic changes do not always raise ZoomFactorChanged.
                update(id, |state| state.zoom = factor);
                Ok(())
            }
            Action::Mute(muted) => webview.cast::<ICoreWebView2_8>()?.SetIsMuted(muted),
            Action::Focus => give_keyboard(controller),
            Action::ClearCookies => {
                let storage = COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE;
                clear(webview, COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES | storage)
            }
            Action::ClearCache => clear(webview, COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE),
            Action::Find(words) => {
                forget_wishes();
                find(id, webview, &words)
            }
            Action::FindNext { back } => {
                forget_wishes();
                match with(id, |page| page.find.clone()).flatten() {
                    Some(find) if back => find.FindPrevious(),
                    Some(find) => find.FindNext(),
                    None => Ok(()),
                }
            }
            Action::Picture => picture(id, webview),
            Action::Download { number, allowed } => match with(id, |page| page.downloads.remove(&number)).flatten() {
                Some(download) => answer(download, allowed),
                None => Ok(()),
            },
            Action::Permission { number, allowed } => {
                match with(id, |page| page.permissions.remove(&number)).flatten() {
                    Some(permission) => allow(permission, allowed),
                    None => Ok(()),
                }
            }
            Action::DevTools => webview.OpenDevToolsWindow(),
            Action::Print => webview.cast::<ICoreWebView2_16>()?.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER),
            Action::Protocol { number, method, parameters } => {
                // Hidden tabs stop painting and input hit-testing, so wake the compositor off-screen.
                let wake = (method == "Page.captureScreenshot" || method.starts_with("Input."))
                    && with(id, |page| !page.place.shown).unwrap_or(false);
                if wake {
                    let _ = controller.SetIsVisible(true);
                }
                let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, answer| {
                    if wake {
                        let _ = arrange(id);
                    }
                    // The answer says what was wrong when the command failed.
                    let outcome = match result {
                        Ok(()) => Ok(answer),
                        Err(error) if answer.is_empty() => Err(error.message()),
                        Err(_) => Err(answer),
                    };
                    tell(id, Event::Answer { number, outcome });
                    Ok(())
                }));
                webview.CallDevToolsProtocolMethod(&HSTRING::from(method), &HSTRING::from(parameters), &done)
            }
            Action::Run(script) => {
                let done = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
                webview.ExecuteScript(&HSTRING::from(script), &done)
            }
            Action::Navigate(_) => Ok(()),
        }
    }
}

unsafe fn answer(download: Download, allowed: bool) -> Result<()> {
    unsafe {
        let told = download.arguments.SetCancel(!allowed);
        download.deferral.Complete()?;
        told
    }
}

unsafe fn allow(permission: Permission, allowed: bool) -> Result<()> {
    unsafe {
        let state = if allowed { COREWEBVIEW2_PERMISSION_STATE_ALLOW } else { COREWEBVIEW2_PERMISSION_STATE_DENY };
        let told = permission.arguments.SetState(state);
        permission.deferral.Complete()?;
        told
    }
}

/// The name of a permission that the person is asked about, or none for those that are always refused.
fn asked_permission(kind: COREWEBVIEW2_PERMISSION_KIND) -> Option<&'static str> {
    match kind {
        COREWEBVIEW2_PERMISSION_KIND_CAMERA => Some("camera"),
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE => Some("microphone"),
        COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION => Some("location"),
        COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ => Some("clipboard"),
        COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS => Some("notifications"),
        _ => None,
    }
}

unsafe fn clear(webview: &ICoreWebView2, what: COREWEBVIEW2_BROWSING_DATA_KINDS) -> Result<()> {
    let done = ClearBrowsingDataCompletedHandler::create(Box::new(|result| result));
    unsafe {
        let profile = webview.cast::<ICoreWebView2_13>()?.Profile()?;
        profile.cast::<ICoreWebView2Profile2>()?.ClearBrowsingData(what, &done)
    }
}

/// # Safety
/// Only on the thread that made the page.
unsafe fn find(id: PageId, webview: &ICoreWebView2, words: &str) -> Result<()> {
    unsafe {
        let old = with(id, |page| page.find.take()).flatten();
        if let Some(old) = &old {
            old.Stop()?;
        }
        if words.is_empty() {
            return Ok(());
        }
        let find = match old {
            Some(find) => find,
            None => {
                let find = webview.cast::<ICoreWebView2_28>()?.Find()?;
                let mut token = 0;
                let count = FindMatchCountChangedEventHandler::create(Box::new(move |find, _| tell_found(id, find)));
                find.add_MatchCountChanged(&count, &mut token)?;
                let place =
                    FindActiveMatchIndexChangedEventHandler::create(Box::new(move |find, _| tell_found(id, find)));
                find.add_ActiveMatchIndexChanged(&place, &mut token)?;
                find
            }
        };
        let environment = webview.cast::<ICoreWebView2_2>()?.Environment()?;
        let options = environment.cast::<ICoreWebView2Environment15>()?.CreateFindOptions()?;
        options.SetFindTerm(&HSTRING::from(words))?;
        options.SetShouldHighlightAllMatches(true)?;
        // The app has a field of its own for this.
        options.SetSuppressDefaultFindDialog(true)?;
        with(id, |page| page.find = Some(find.clone()));
        let looked = find.clone();
        let started = FindStartCompletedHandler::create(Box::new(move |result| {
            result?;
            tell_found(id, Some(looked))
        }));
        find.Start(&options, &started)
    }
}

fn tell_found(id: PageId, find: Option<ICoreWebView2Find>) -> Result<()> {
    if let Some(find) = find {
        let (mut place, mut count) = (0, 0);
        // SAFETY: called on the thread of the page with a session that is alive.
        unsafe {
            find.ActiveMatchIndex(&mut place)?;
            find.MatchCount(&mut count)?;
        }
        tell(id, Event::Found { place, count });
    }
    Ok(())
}

unsafe fn picture(id: PageId, webview: &ICoreWebView2) -> Result<()> {
    unsafe {
        let stream = CreateStreamOnHGlobal(Default::default(), true)?;
        let written = stream.clone();
        let ready = CapturePreviewCompletedHandler::create(Box::new(move |result| {
            result?;
            tell(id, Event::Picture(read(&written)?));
            Ok(())
        }));
        webview.CapturePreview(COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG, &stream, &ready)
    }
}

/// Reads all that a stream of WebView2 holds.
fn read(stream: &IStream) -> Result<Vec<u8>> {
    let mut content = Vec::new();
    let mut part = vec![0_u8; 256 * 1024];
    // SAFETY: `part` is as long as is said, and `count` is how much of it was written.
    unsafe {
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        while content.len() < MOST_BYTES {
            let mut count = 0;
            stream.Read(part.as_mut_ptr().cast(), part.len() as u32, Some(&mut count)).ok()?;
            if count == 0 {
                break;
            }
            content.extend_from_slice(&part[..count as usize]);
        }
    }
    Ok(content)
}

unsafe extern "system" fn frame_procedure(frame: HWND, message: u32, word: WPARAM, long: LPARAM) -> LRESULT {
    unsafe {
        if message == WM_SETFOCUS
            && let Ok(window) = GetParent(frame)
        {
            // Nothing is written in the frame itself. Windows gives it the keyboard when the page in it goes away.
            let _ = SetFocus(Some(window));
            return LRESULT(0);
        }
        DefWindowProcW(frame, message, word, long)
    }
}

/// An empty child window that holds one page.
fn make_frame(window: Window) -> Result<HWND> {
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
                hbrBackground: CreateSolidBrush(COLORREF(0x000d_0a0a)),
                ..Default::default()
            });
        }
        let style = WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS;
        let parent = Some(handle(window));
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            PCWSTR::null(),
            style,
            0,
            0,
            1,
            1,
            parent,
            None,
            Some(module),
            None,
        )
    }
}

/// Listens to what happens to a window: the pages in it have to know some of it.
fn watch(window: Window) -> Result<()> {
    if !host(|host| host.watched.insert(window.0)) {
        return Ok(());
    }
    // SAFETY: the procedure lives as long as the program, and leaves the window before that is gone.
    let done = unsafe { SetWindowSubclass(handle(window), Some(window_procedure), 1, 0) };
    if !done.as_bool() {
        host(|host| host.watched.remove(&window.0));
        return Err(Error::empty());
    }
    Ok(())
}

unsafe extern "system" fn window_procedure(
    window: HWND,
    message: u32,
    word: WPARAM,
    long: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    let id = Window(window.0 as isize);
    if message == LEAVE_PAGE {
        keep_keyboard(id);
        return LRESULT(0);
    }
    if matches!(message, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_POINTERDOWN) {
        // Windows leaves the keyboard with the page when the person clicks beside it.
        take(id, true);
        // This click is none into a page.
        mouse_was_down();
    }
    if message == DM_POINTERHITTEST {
        if let Some(touchpad) = touchpad(id) {
            touchpad.contact(word.0 as u32 & 0xffff);
        }
        return LRESULT(0);
    }
    // Two fingers that go apart on the touchpad come as a wheel with Ctrl, but nobody holds that key. The window library
    // only asks for keys that are held, so it would scroll.
    // SAFETY: this only looks a key up.
    if message == WM_MOUSEWHEEL && word.0 & CTRL_HELD != 0 && unsafe { GetKeyState(VK_CONTROL.0.into()) } >= 0 {
        let turned = f32::from((word.0 >> 16) as u16 as i16) / 120.0;
        host(|host| *host.pinched.entry(id.0).or_default() += turned);
        // SAFETY: the window is there, because it got this message. It is drawn again and hears of it then.
        let _ = unsafe { InvalidateRect(Some(window), None, false) };
        return LRESULT(0);
    }
    // Alt alone opens the menu of the window, which would keep the next letters. Alt and Space still does.
    if message == WM_SYSCOMMAND && word.0 as u32 & 0xfff0 == SC_KEYMENU && long.0 != 0x20 {
        return LRESULT(0);
    }
    if message == WM_NCDESTROY {
        // It calls back while it goes, so not within `host`.
        let touchpad = host(|host| {
            host.watched.remove(&id.0);
            host.touchpads.remove(&id.0)
        });
        drop(touchpad);
        // SAFETY: the same procedure and number as in `watch`.
        unsafe {
            let _ = RemoveWindowSubclass(window, Some(window_procedure), 1);
        }
    }
    // SAFETY: this only passes on what Windows gave.
    let answer = unsafe { DefSubclassProc(window, message, word, long) };
    match message {
        WM_MOVE => moved(id),
        WM_SIZE => minimized(id, word.0 as u32 == SIZE_MINIMIZED),
        WM_ACTIVATE if word.0 as u32 & 0xffff != WA_INACTIVE => give_keyboard_back(id),
        _ => {}
    }
    answer
}

/// In the message of a wheel: Ctrl was held, or two fingers moved on the touchpad.
const CTRL_HELD: usize = 0x8;

/// How far two fingers went apart on the touchpad since the last question, in notches of a wheel.
fn pinched(window: Window) -> f32 {
    host(|host| host.pinched.remove(&window.0)).unwrap_or_default()
}

fn touchpad(window: Window) -> Option<Rc<Touchpad>> {
    if let Some(known) = host(|host| host.touchpads.get(&window.0).cloned()) {
        return known;
    }
    let made = Touchpad::new(handle(window)).inspect_err(|error| eprintln!("the touchpad: {error}"));
    let made = made.ok().map(Rc::new);
    host(|host| host.touchpads.insert(window.0, made.clone()));
    made
}

/// What two fingers did over this window since the last question. To be asked for each picture.
pub fn fingers(window: Window) -> Fingers {
    if watch(window).is_err() {
        return Fingers::default();
    }
    let fingers = touchpad(window).map(|touchpad| touchpad.look()).unwrap_or_default();
    Fingers { turned: pinched(window), ..fingers }
}

/// The app gets the keyboard, whatever has it in this window.
pub fn take_keyboard(window: Window) {
    take(window, false);
}

fn take(window: Window, clicked: bool) {
    host(|host| {
        let pages = &host.pages;
        host.keyboard.take_if(|id| pages.get(id).is_none_or(|page| page.window == window));
    });
    // Windows is asked, not the note: a page can have the keyboard without having said so.
    // SAFETY: the window belongs to this thread, and the questions only look something up.
    unsafe {
        let own = handle(window);
        let is_active = GetActiveWindow() == own || GetForegroundWindow() == own;
        if must_ask(GetFocus() == own, is_active, clicked) {
            let _ = SetFocus(Some(own));
        }
    }
}

/// The same, and what the person did before is no reason any more for a page to take it.
pub fn keep_keyboard(window: Window) {
    forget_wishes();
    take(window, false);
}

/// Sent to a window that is to take the keyboard from its page.
const LEAVE_PAGE: u32 = WM_APP + 0x51;

/// The keyboard goes to the window of the page before the next key is read. WebView2 waits while it tells of a key,
/// so the window only gets a message here and asks for the keyboard after that.
fn leave_page(id: PageId) {
    let Some(window) = with(id, |page| page.window) else { return };
    // SAFETY: this only puts a message into the queue of this thread.
    blame("the keyboard after a key", unsafe { PostMessageW(Some(handle(window)), LEAVE_PAGE, WPARAM(0), LPARAM(0)) });
}

/// The page of this window in which Windows has the keyboard.
fn holder(window: Window) -> Option<Holder> {
    // SAFETY: these only look something up.
    let focus = unsafe { GetFocus() };
    if focus.is_invalid() || focus == handle(window) {
        return None;
    }
    let holds = |page: &Page| page.frame == focus || unsafe { IsChild(page.frame, focus) }.as_bool();
    host(|host| {
        let (id, page) = host.pages.iter().find(|(_, page)| page.window == window && holds(page))?;
        Some(Holder { page: *id, seen: page.place.shown && !page.place.covered })
    })
}

/// Compares what is noted about the keyboard with what Windows says. To be called with every picture.
pub fn check_keyboard(window: Window) {
    match compare(host(|host| host.keyboard), holder(window)) {
        Next::Nothing => {}
        Next::Take => take(window, false),
        Next::Note(id) => got_keyboard(id),
    }
}

/// Where the keys go, in a word for a person who looks for a mistake.
pub fn who_has_keyboard(window: Window) -> &'static str {
    // SAFETY: this only looks something up.
    match holder(window) {
        _ if unsafe { GetFocus() } == handle(window) => "app",
        Some(holder) if !holder.seen => "hidden page",
        Some(holder) if has_keyboard(holder.page) => "page",
        Some(_) => "page that did not say so",
        None => "elsewhere",
    }
}

/// A page has the keyboard now. The app hears whether that is the person's doing.
fn got_keyboard(id: PageId) {
    let gave = host(|host| {
        host.keyboard = Some(id);
        host.gave
    });
    let wanted = gave.is_some_and(|gave| gave.elapsed() < Duration::from_secs(1));
    tell(id, if mouse_was_down() || wanted { Event::Focus } else { Event::FocusAlone });
}

/// Whether a button of the mouse is down or was since the last question.
fn mouse_was_down() -> bool {
    let buttons = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2];
    // All are asked, because the question itself forgets what was. SAFETY: this only looks something up.
    buttons.map(|button| unsafe { GetAsyncKeyState(button.0.into()) } != 0).contains(&true)
}

/// A page that takes the keyboard after this does it because of the words that are looked for.
fn forget_wishes() {
    host(|host| host.gave = None);
    mouse_was_down();
}

/// # Safety
/// Only on the thread that made the page.
unsafe fn give_keyboard(controller: &ICoreWebView2Controller) -> Result<()> {
    host(|host| host.gave = Some(Instant::now()));
    unsafe { controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) }
}

/// When the person comes back to the window, Windows gives the keyboard to the app and not to the page.
fn give_keyboard_back(window: Window) {
    let page = host(|host| {
        let page = host.pages.get(&host.keyboard?)?;
        (page.window == window && page.place.shown && !page.place.covered).then(|| page.live.clone()).flatten()
    });
    if let Some(page) = page {
        // SAFETY: the page is alive, and this is the thread it was made on.
        blame("the keyboard", unsafe { give_keyboard(&page.controller) });
    }
}

fn of_window(window: Window) -> Vec<(Live, bool)> {
    host(|host| {
        let own = host.pages.values().filter(|page| page.window == window);
        own.filter_map(|page| Some((page.live.clone()?, page.place.shown))).collect()
    })
}

/// Lists and messages of a page are windows of their own, which have to hear that they moved.
fn moved(window: Window) {
    for (page, _) in of_window(window) {
        // SAFETY: the page is alive, and this is the thread it was made on.
        blame("a moved window", unsafe { page.controller.NotifyParentWindowPositionChanged() });
    }
}

/// Nobody sees a page of a minimized window, so it stops drawing.
fn minimized(window: Window, away: bool) {
    for (page, shown) in of_window(window) {
        // SAFETY: the page is alive, and this is the thread it was made on.
        blame("a minimized window", unsafe { page.controller.SetIsVisible(shown && !away) });
    }
}

/// What the screen shows of this part of the window right now, a page in it as well: the part of it that is inside the
/// window, and its dots as RGBA. It is there at once, while WebView2 takes its time for a picture of a page.
pub fn look(window: Window, area: Area) -> Option<(Area, Vec<u8>)> {
    // SAFETY: everything that is made here is given back here, and `dots` has room for all that is written into it.
    unsafe {
        let mut inside = RECT::default();
        GetClientRect(handle(window), &mut inside).ok()?;
        let (x, y) = (area.x.max(0), area.y.max(0));
        let (width, height) = (area.right().min(inside.right) - x, area.bottom().min(inside.bottom) - y);
        if width <= 0 || height <= 0 {
            return None;
        }
        let mut corner = POINT { x, y };
        if !ClientToScreen(handle(window), &mut corner).as_bool() {
            return None;
        }
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let picture = CreateCompatibleBitmap(screen, width, height);
        let before = SelectObject(memory, picture.into());
        let copied = BitBlt(memory, 0, 0, width, height, Some(screen), corner.x, corner.y, SRCCOPY);
        SelectObject(memory, before);
        let mut dots = vec![0; width as usize * height as usize * 4];
        let mut about = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Less than nothing: the first line is the upper one.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let target = Some(dots.as_mut_ptr().cast());
        let lines = GetDIBits(memory, picture, 0, height as u32, target, &mut about, DIB_RGB_COLORS);
        let _ = DeleteObject(picture.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        if copied.is_err() || lines != height {
            return None;
        }
        for dot in dots.as_chunks_mut::<4>().0 {
            dot.swap(0, 2);
            dot[3] = 255;
        }
        Some((Area { x, y, width, height }, dots))
    }
}

pub(crate) fn area_of(id: PageId) -> Option<Area> {
    with(id, |page| page.place.area)
}

/// Puts a page where the app wants it, in the window that shows its tab now.
pub fn place(id: PageId, window: Window, place: Place) {
    let old = with(id, |page| {
        let old = (page.window, page.place.shown);
        let moves = page.window != window;
        let changed = moves || page.place != place;
        (page.window, page.place) = (window, place);
        (changed, moves, old.1, page.frame, page.place.shown)
    });
    let Some((true, moves, was_shown, frame, shown)) = old else { return };
    if moves {
        // SAFETY: both windows belong to this thread.
        let moved = watch(window).and_then(|()| unsafe { SetParent(frame, Some(handle(window))) }.map(drop));
        blame("another window", moved);
    }
    // A page that nobody sees keeps no keyboard.
    if was_shown && !shown && (has_keyboard(id) || holder(window).is_some_and(|holder| holder.page == id)) {
        take_keyboard(window);
    }
    blame("the place of a page", arrange(id));
}

/// The page without its holes, or nothing when it is whole.
unsafe fn shape(place: &Place, width: i32, height: i32) -> Option<windows::Win32::Graphics::Gdi::HRGN> {
    if place.holes.is_empty() {
        return None;
    }
    unsafe {
        let shape = CreateRectRgn(0, 0, width, height);
        for hole in &place.holes {
            let Area { x, y, width, height } = hole.area;
            let (left, top) = (x - place.area.x, y - place.area.y);
            let hole = match hole.radius {
                0 => CreateRectRgn(left, top, left + width, top + height),
                // This one leaves out its last column and row.
                radius => CreateRoundRectRgn(left, top, left + width + 1, top + height + 1, radius * 2, radius * 2),
            };
            CombineRgn(Some(shape), Some(shape), Some(hole), RGN_DIFF);
            let _ = DeleteObject(hole.into());
        }
        Some(shape)
    }
}

fn arrange(id: PageId) -> Result<()> {
    let Some((window, frame, live, place)) =
        with(id, |page| (page.window, page.frame, page.live.clone(), page.place.clone()))
    else {
        return Ok(());
    };
    let (width, height) = (place.area.width.max(1), place.area.height.max(1));
    let seen = if place.shown && !place.covered { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
    // SAFETY: the frame and the page are alive, and this is the thread they were made on.
    unsafe {
        if let Some(live) = &live {
            // Hidden tabs stop drawing. A covered one goes on, so that it is back at once.
            live.controller.SetIsVisible(place.shown && !IsIconic(handle(window)).as_bool())?;
            let bounds = RECT { left: 0, top: 0, right: width, bottom: height };
            let mut before = RECT::default();
            live.controller.Bounds(&mut before)?;
            // In between the page has too much room and never too little, or a site would take itself for a narrow one.
            if width > before.right - before.left {
                live.controller.SetBounds(bounds)?;
                blame("a larger page", grow(id, live, place.grown));
            } else {
                blame("a larger page", grow(id, live, place.grown));
                live.controller.SetBounds(bounds)?;
            }
        }
        // The shape belongs to the system from here on.
        SetWindowRgn(frame, shape(&place, width, height), true);
        SetWindowPos(frame, Some(HWND_TOP), place.area.x, place.area.y, width, height, SWP_NOACTIVATE | seen)
    }
}

/// Draws a page larger as a screen with more pixels would: its lines stay as they are.
///
/// # Safety
/// Only on the thread that made the page.
unsafe fn grow(id: PageId, live: &Live, grown: u32) -> Result<()> {
    let grown = f64::from(grown.max(1000)) / 1000.0;
    let usual = with(id, |page| page.usual).flatten();
    if grown == 1.0 && usual.is_none() {
        return Ok(());
    }
    unsafe {
        let controller = live.controller.cast::<ICoreWebView2Controller3>()?;
        let usual = match usual {
            Some(usual) => usual,
            None => {
                let mut scale = 1.0;
                controller.RasterizationScale(&mut scale)?;
                controller.SetShouldDetectMonitorScaleChanges(false)?;
                scale
            }
        };
        with(id, |page| page.usual = (grown != 1.0).then_some(usual));
        controller.SetRasterizationScale(usual * grown)?;
        if grown == 1.0 {
            controller.SetShouldDetectMonitorScaleChanges(true)?;
        }
    }
    Ok(())
}

/// Closes a page. After the last one nothing of WebView2 runs any more.
pub fn close(id: PageId) {
    if let Some(window) = with(id, |page| page.window)
        && (has_keyboard(id) || holder(window).is_some_and(|holder| holder.page == id))
    {
        take_keyboard(window);
    }
    let Some(page) = host(|host| host.pages.remove(&id)) else { return };
    // Pages that it opened and that nobody knows of yet go with it.
    for event in crate::wire::news(id) {
        if let Event::Opened { page, .. } = event {
            close(page);
        }
    }
    // SAFETY: nobody else has the page any more. The frame may be gone with its window.
    unsafe {
        if let Some(asked) = page.asked {
            let _ = asked.deferral.Complete();
        }
        for (_, download) in page.downloads {
            let _ = answer(download, false);
        }
        if let Some(live) = page.live {
            let _ = live.controller.Close();
        }
        let _ = DestroyWindow(page.frame);
    }
    // One that comes only now is thrown away when it does.
    let last = host(|host| {
        let is_there = matches!(host.environment, Environment::There(_));
        (host.pages.is_empty() && is_there).then(|| std::mem::take(&mut host.environment))
    });
    drop(last);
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

/// A link that a person clicked and that another program opens. The page itself stays where it is.
fn goes_to_program(arguments: &ICoreWebView2NavigationStartingEventArgs, url: &str) -> bool {
    // SAFETY: only called in the event that the arguments are from.
    let clicked = flag(|out| unsafe { arguments.IsUserInitiated(out) });
    clicked && rules::is_for_program(url)
}

/// The name Chromium has for the reason, which the app shows.
fn reason(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> &'static str {
    match status {
        COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT => "ERR_CONNECTION_REFUSED",
        COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED => "ERR_NAME_NOT_RESOLVED",
        COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT => "ERR_CONNECTION_TIMED_OUT",
        COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED => "ERR_INTERNET_DISCONNECTED",
        COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET => "ERR_CONNECTION_RESET",
        COREWEBVIEW2_WEB_ERROR_STATUS_SERVER_UNREACHABLE => "ERR_ADDRESS_UNREACHABLE",
        COREWEBVIEW2_WEB_ERROR_STATUS_REDIRECT_FAILED => "ERR_TOO_MANY_REDIRECTS",
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT => "ERR_CERT_COMMON_NAME_INVALID",
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED => "ERR_CERT_DATE_INVALID",
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID => "ERR_CERT_INVALID",
        _ => "ERR_FAILED",
    }
}

fn fail(id: PageId, reason: &str) {
    update(id, |state| state.nav = Nav::Failed(reason.to_owned()));
}

/// Gives the keyboard to the app when the key was one of its own.
///
/// # Safety
/// Only in the event that this is about.
unsafe fn take_key(id: PageId, arguments: &ICoreWebView2AcceleratorKeyPressedEventArgs) -> Result<()> {
    unsafe {
        let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_UP;
        arguments.KeyEventKind(&mut kind)?;
        let press = kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN || kind == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN;
        let mut key = 0;
        arguments.VirtualKey(&mut key)?;
        let down = |key: u16| GetKeyState(key.into()) < 0;
        let ctrl = key == u32::from(VK_CONTROL.0) || key == u32::from(VK_RCONTROL.0);
        if ctrl || (press && down(VK_RCONTROL.0)) {
            // Observe the hold without consuming Ctrl or moving focus out of the page.
            let alone = press && ctrl && down(VK_RCONTROL.0) && !down(VK_LCONTROL.0);
            tell(id, Event::RightCtrl(alone && !down(VK_MENU.0) && !down(VK_SHIFT.0)));
        }
        if !press {
            return Ok(());
        }
        let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
        arguments.PhysicalKeyStatus(&mut status)?;
        let chord = Chord { key, ctrl: down(VK_CONTROL.0), alt: down(VK_MENU.0), shift: down(VK_SHIFT.0) };
        // The right Alt key of many keyboards is Ctrl+Alt, and writes signs.
        let writes = chord.ctrl && down(VK_RMENU.0);
        let system = down(VK_LWIN.0) || down(VK_RWIN.0);
        let own = with(id, |page| page.own.is_some()).unwrap_or(false);
        let keys =
            |host: &mut Host| if own { host.own_keys.get(&chord).copied() } else { host.keys.get(&chord).copied() };
        let leaves = host(keys).filter(|_| !writes && !system);
        let Some(leaves) = leaves else { return Ok(()) };
        arguments.SetHandled(true)?;
        // Before the next picture, or the letters after the key would still go to the page.
        if leaves {
            leave_page(id);
        }
        tell(id, Event::Key { chord, repeat: status.WasKeyDown.as_bool() });
        Ok(())
    }
}

/// Handlers live as long as the page, so the numbers to take them off again are not needed.
///
/// # Safety
/// Only on the thread that made the page.
unsafe fn follow(id: PageId, live: &Live) -> Result<()> {
    let mut token = 0;
    let Live { controller, webview } = live;
    unsafe {
        let starting = NavigationStartingEventHandler::create(Box::new(move |_, arguments| {
            let Some(arguments) = arguments else { return Ok(()) };
            let url = text(|out| arguments.Uri(out));
            if !may_go(id, &url) {
                return arguments.SetCancel(!goes_to_program(&arguments, &url));
            }
            let mut navigation = 0;
            arguments.NavigationId(&mut navigation)?;
            with(id, |page| page.navigation = navigation);
            update(id, |state| (state.nav, state.url, state.title) = (Nav::Loading, url, String::new()));
            Ok(())
        }));
        webview.add_NavigationStarting(&starting, &mut token)?;

        // A page cannot send its frames to local files or other programs either.
        let frame = NavigationStartingEventHandler::create(Box::new(move |_, arguments| {
            let Some(arguments) = arguments else { return Ok(()) };
            let url = text(|out| arguments.Uri(out));
            arguments.SetCancel(!may_go(id, &url) && !goes_to_program(&arguments, &url))
        }));
        webview.add_FrameNavigationStarting(&frame, &mut token)?;

        let completed = NavigationCompletedEventHandler::create(Box::new(move |webview, arguments| {
            let (Some(webview), Some(arguments)) = (webview, arguments) else { return Ok(()) };
            let mut navigation = 0;
            arguments.NavigationId(&mut navigation)?;
            if with(id, |page| page.navigation) != Some(navigation) {
                return Ok(());
            }
            let mut answer = 0;
            if let Ok(arguments) = arguments.cast::<ICoreWebView2NavigationCompletedEventArgs2>() {
                let _ = arguments.HttpStatusCode(&mut answer);
            }
            let mut status = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN;
            arguments.WebErrorStatus(&mut status)?;
            // A page that says "not found" is still a page. A download or a stop leaves the old one.
            let loaded = flag(|out| arguments.IsSuccess(out))
                || answer > 0
                || status == COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED;
            if loaded {
                let (url, title) = (text(|out| webview.Source(out)), text(|out| webview.DocumentTitle(out)));
                update(id, |state| (state.nav, state.url, state.title) = (Nav::Done, url, title));
            } else {
                fail(id, reason(status));
            }
            Ok(())
        }));
        webview.add_NavigationCompleted(&completed, &mut token)?;

        let history = HistoryChangedEventHandler::create(Box::new(move |webview, _| {
            let Some(webview) = webview else { return Ok(()) };
            let (back, forward) = (flag(|out| webview.CanGoBack(out)), flag(|out| webview.CanGoForward(out)));
            update(id, |state| (state.can_go_back, state.can_go_forward) = (back, forward));
            Ok(())
        }));
        webview.add_HistoryChanged(&history, &mut token)?;

        // Apps on one page change their address without loading anything.
        let source = SourceChangedEventHandler::create(Box::new(move |webview, _| {
            let Some(webview) = webview else { return Ok(()) };
            let url = text(|out| webview.Source(out));
            update(id, |state| {
                if state.nav == Nav::Done {
                    state.url = url;
                }
            });
            Ok(())
        }));
        webview.add_SourceChanged(&source, &mut token)?;

        let titled = DocumentTitleChangedEventHandler::create(Box::new(move |webview, _| {
            let Some(webview) = webview else { return Ok(()) };
            let title = text(|out| webview.DocumentTitle(out));
            update(id, |state| state.title = title);
            Ok(())
        }));
        webview.add_DocumentTitleChanged(&titled, &mut token)?;

        // A new window becomes a tab of the panel, and the page that asked can talk to it.
        let asked = NewWindowRequestedEventHandler::create(Box::new(move |_, arguments| {
            let Some(arguments) = arguments else { return Ok(()) };
            arguments.SetHandled(true)?;
            let url = text(|out| arguments.Uri(out));
            let own = with(id, |page| page.own.is_some()).unwrap_or(true);
            if own || !(url.is_empty() || may_open(&url)) {
                return Ok(());
            }
            let Some((window, profile)) = with(id, |page| (page.window, page.profile.clone())) else { return Ok(()) };
            let asked = Asked { deferral: arguments.GetDeferral()?, arguments };
            let page = open_page(window, &url, profile, 1.0, Some(asked), None);
            tell(id, Event::Opened { page, url });
            Ok(())
        }));
        webview.add_NewWindowRequested(&asked, &mut token)?;

        let closing = WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
            tell(id, Event::Closed);
            Ok(())
        }));
        webview.add_WindowCloseRequested(&closing, &mut token)?;

        // Camera, microphone, place and reading the clipboard are asked about, as in Chrome, and a yes is kept for the
        // site in the profile. Notifications and all others stay off: a page could pass for the app.
        let permission = PermissionRequestedEventHandler::create(Box::new(move |_, arguments| {
            let Some(arguments) = arguments else { return Ok(()) };
            let mut kind = COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION;
            arguments.PermissionKind(&mut kind)?;
            let Some(name) = asked_permission(kind) else {
                return arguments.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
            };
            if let Ok(saves) = arguments.cast::<ICoreWebView2PermissionRequestedEventArgs3>() {
                saves.SetSavesInProfile(true)?;
            }
            thread_local! {
                static COUNT: Cell<u64> = const { Cell::new(0) };
            }
            COUNT.set(COUNT.get() + 1);
            let number = COUNT.get();
            let from = text(|out| arguments.Uri(out));
            let permission = Permission { deferral: arguments.GetDeferral()?, arguments };
            if with(id, |page| page.permissions.insert(number, permission)).is_some() {
                tell(id, Event::Permission { number, kind: name.into(), from });
            }
            Ok(())
        }));
        webview.add_PermissionRequested(&permission, &mut token)?;

        let full = ContainsFullScreenElementChangedEventHandler::create(Box::new(move |webview, _| {
            let Some(webview) = webview else { return Ok(()) };
            tell(id, Event::FullScreen(flag(|out| webview.ContainsFullScreenElement(out))));
            Ok(())
        }));
        webview.add_ContainsFullScreenElementChanged(&full, &mut token)?;

        // Links such as `mailto:` start other programs. After a click WebView2 asks the person, and a page that
        // tries it by itself gets nothing.
        {
            // Every WebView2 since 2023 has this. Without it a page could start programs, so there is no page.
            let webview = webview.cast::<ICoreWebView2_18>()?;
            let program = LaunchingExternalUriSchemeEventHandler::create(Box::new(move |_, arguments| {
                let Some(arguments) = arguments else { return Ok(()) };
                let allowed = rules::is_for_program(&text(|out| arguments.Uri(out)));
                arguments.SetCancel(!(allowed && flag(|out| arguments.IsUserInitiated(out))))
            }));
            webview.add_LaunchingExternalUriScheme(&program, &mut token)?;
        }

        let loading = DownloadStartingEventHandler::create(Box::new(move |_, arguments| {
            let Some(arguments) = arguments else { return Ok(()) };
            thread_local! {
                static COUNT: Cell<u64> = const { Cell::new(0) };
            }
            COUNT.set(COUNT.get() + 1);
            let number = COUNT.get();
            let operation = arguments.DownloadOperation()?;
            let from = text(|out| operation.Uri(out));
            let path = text(|out| arguments.ResultFilePath(out));
            let name = path.rsplit(['\\', '/']).next().unwrap_or_default().to_owned();
            let download = Download { deferral: arguments.GetDeferral()?, arguments };
            if with(id, |page| page.downloads.insert(number, download)).is_some() {
                tell(id, Event::Download { number, name, from });
            }
            Ok(())
        }));
        webview.cast::<ICoreWebView2_4>()?.add_DownloadStarting(&loading, &mut token)?;

        if let Ok(webview) = webview.cast::<ICoreWebView2_15>() {
            let icon = FaviconChangedEventHandler::create(Box::new(move |webview, _| {
                let Some(webview) = webview else { return Ok(()) };
                let webview = webview.cast::<ICoreWebView2_15>()?;
                if text(|out| webview.FaviconUri(out)).is_empty() {
                    tell(id, Event::Icon(None));
                    return Ok(());
                }
                let ready = GetFaviconCompletedHandler::create(Box::new(move |result, stream| {
                    let icon = result.ok().and(stream).and_then(|stream| read(&stream).ok());
                    tell(id, Event::Icon(icon.filter(|icon| !icon.is_empty())));
                    Ok(())
                }));
                webview.GetFavicon(COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, &ready)
            }));
            webview.add_FaviconChanged(&icon, &mut token)?;
        }

        let broken = ProcessFailedEventHandler::create(Box::new(move |_, arguments| {
            let Some(arguments) = arguments else { return Ok(()) };
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED;
            arguments.ProcessFailedKind(&mut kind)?;
            match kind {
                COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED if with(id, |_| ()).is_some() => {
                    // Nothing of it is left to talk to, for no page.
                    let all: Vec<PageId> = host(|host| {
                        host.environment = Environment::None;
                        host.pages.keys().copied().collect()
                    });
                    all.into_iter().for_each(|id| give_up(id, "The browser stopped"));
                }
                COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => fail(id, "The page stopped"),
                _ => {}
            }
            Ok(())
        }));
        webview.add_ProcessFailed(&broken, &mut token)?;

        if let Ok(webview) = webview.cast::<ICoreWebView2_8>() {
            let playing = IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |webview, _| {
                let Some(webview) = webview else { return Ok(()) };
                let webview = webview.cast::<ICoreWebView2_8>()?;
                let audible = flag(|out| webview.IsDocumentPlayingAudio(out));
                update(id, |state| state.audible = audible);
                Ok(())
            }));
            webview.add_IsDocumentPlayingAudioChanged(&playing, &mut token)?;
            let muted = IsMutedChangedEventHandler::create(Box::new(move |webview, _| {
                let Some(webview) = webview else { return Ok(()) };
                let webview = webview.cast::<ICoreWebView2_8>()?;
                let muted = flag(|out| webview.IsMuted(out));
                update(id, |state| state.muted = muted);
                Ok(())
            }));
            webview.add_IsMutedChanged(&muted, &mut token)?;
        }

        let zoomed = ZoomFactorChangedEventHandler::create(Box::new(move |controller, _| {
            let Some(controller) = controller else { return Ok(()) };
            let mut factor = 1.0;
            controller.ZoomFactor(&mut factor)?;
            // It says 1.1000000000000001 for 110 %.
            update(id, |state| state.zoom = (factor * 100.0).round() / 100.0);
            Ok(())
        }));
        controller.add_ZoomFactorChanged(&zoomed, &mut token)?;

        let focused = FocusChangedEventHandler::create(Box::new(move |_, _| {
            got_keyboard(id);
            Ok(())
        }));
        controller.add_GotFocus(&focused, &mut token)?;

        let pressed = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, arguments| {
            arguments.map_or(Ok(()), |arguments| take_key(id, &arguments))
        }));
        controller.add_AcceleratorKeyPressed(&pressed, &mut token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, SendMessageW, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };

    fn make(class: PCWSTR, style: WINDOW_EX_STYLE, parent: Option<HWND>) -> HWND {
        let look = if parent.is_some() { WS_CHILD | WS_VISIBLE } else { WS_OVERLAPPEDWINDOW | WS_VISIBLE };
        unsafe { CreateWindowExW(style, class, PCWSTR::null(), look, 0, 0, 400, 300, parent, None, None, None) }
            .unwrap()
    }

    fn focus() -> HWND {
        unsafe { GetFocus() }
    }

    /// A window of the app with the frame of a page, and in that a window that stands for WebView2.
    fn window_with_page() -> (Window, PageId, HWND) {
        let window = make(w!("STATIC"), WINDOW_EX_STYLE::default(), None);
        let place = Window(window.0 as isize);
        watch(place).unwrap();
        let (id, frame) = (PageId::new(), make_frame(place).unwrap());
        let state = State {
            url: String::new(),
            title: String::new(),
            nav: Nav::Done,
            can_go_back: false,
            can_go_forward: false,
            zoom: 1.0,
            muted: false,
            audible: false,
        };
        let page = Page {
            window: place,
            frame,
            own: None,
            live: None,
            profile: Profile { name: "test".into(), private: true },
            waiting_url: None,
            waiting_focus: false,
            asked: None,
            place: Place { shown: true, ..Place::default() },
            usual: None,
            state,
            navigation: 0,
            downloads: HashMap::new(),
            permissions: HashMap::new(),
            find: None,
        };
        host(|host| host.pages.insert(id, page));
        unsafe { SetWindowPos(frame, Some(HWND_TOP), 0, 0, 200, 200, SWP_NOACTIVATE | SWP_SHOWWINDOW) }.unwrap();
        (place, id, make(w!("STATIC"), WINDOW_EX_STYLE::default(), Some(frame)))
    }

    /// The page takes the keyboard and does not say so.
    fn steal(inside: HWND) {
        unsafe { SetFocus(Some(inside)) }.unwrap();
        assert!(focus() == inside);
    }

    fn click_beside(window: Window) {
        unsafe { SendMessageW(handle(window), WM_LBUTTONDOWN, Some(WPARAM(1)), Some(LPARAM(0))) };
    }

    #[test]
    fn two_fingers_on_the_touchpad_are_no_wheel() {
        let (window, ..) = window_with_page();
        assert_eq!(fingers(window), Fingers::default());
        assert!(touchpad(window).is_some(), "Windows can tell what the touchpad does");
        let send = |held: usize, turned: i16| {
            let word = WPARAM(held | usize::from(turned as u16) << 16);
            unsafe { SendMessageW(handle(window), WM_MOUSEWHEEL, Some(word), Some(LPARAM(0))) };
        };
        send(CTRL_HELD, 30);
        send(CTRL_HELD, 30);
        send(0, 120);
        assert_eq!((pinched(window), pinched(window)), (0.5, 0.0));
        send(CTRL_HELD, -120);
        assert_eq!(pinched(window), -1.0);
    }

    /// What happened on the laptop: Windows has the keyboard in the page, and the app does not know it.
    #[test]
    fn a_click_beside_the_page_always_takes_the_keyboard() {
        let (window, id, inside) = window_with_page();
        steal(inside);
        assert!(!has_keyboard(id));
        click_beside(window);
        assert!(focus() == handle(window), "the click gives the keyboard to the window");
        // The same for a key of the app, a hidden page and a closed one.
        steal(inside);
        take_keyboard(window);
        assert!(focus() == handle(window), "after a key");
        steal(inside);
        place(id, window, Place::default());
        assert!(focus() == handle(window), "after the panel is gone");
        steal(inside);
        check_keyboard(window);
        assert!(focus() == handle(window), "a hidden page gives it back");
        steal(inside);
        close(id);
        assert!(focus() == handle(window), "after the page is closed");
    }

    fn read_messages() {
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&message) };
        }
    }

    /// The key to the message box: the window has the keyboard with the next message, without a picture between.
    #[test]
    fn a_key_out_of_the_page_gives_the_keyboard_to_the_window_at_once() {
        let (window, id, inside) = window_with_page();
        read_messages();
        steal(inside);
        check_keyboard(window);
        host(|host| host.gave = Some(Instant::now()));
        leave_page(id);
        read_messages();
        assert!(focus() == handle(window) && !has_keyboard(id));
        // A page that takes it now does so by itself, also when it was asked to a moment before.
        crate::news(id);
        steal(inside);
        check_keyboard(window);
        assert_eq!(crate::news(id), [Event::FocusAlone]);
        keep_keyboard(window);
        assert!(focus() == handle(window));
    }

    /// The key back to the main chat: the window has the keyboard when the handler of the key is done, so the next
    /// letter is the window's. A page that takes it by itself says so, and the app gets it back.
    #[test]
    fn letters_after_a_key_of_the_app_go_to_the_window() {
        let (window, id, inside) = window_with_page();
        steal(inside);
        check_keyboard(window);
        crate::news(id);
        take_keyboard(window);
        assert!(focus() == handle(window) && !has_keyboard(id));
        steal(inside);
        check_keyboard(window);
        assert_eq!(crate::news(id), [Event::FocusAlone]);
        take_keyboard(window);
        assert!(focus() == handle(window) && who_has_keyboard(window) == "app");
    }

    #[test]
    fn alt_alone_opens_no_menu() {
        let (window, _, _) = window_with_page();
        let word = Some(WPARAM(SC_KEYMENU as usize));
        let answer = unsafe { SendMessageW(handle(window), WM_SYSCOMMAND, word, Some(LPARAM(0))) };
        assert_eq!(answer, LRESULT(0));
    }

    #[test]
    fn a_page_that_took_the_keyboard_is_noticed() {
        let (window, id, inside) = window_with_page();
        steal(inside);
        assert_eq!(who_has_keyboard(window), "page that did not say so");
        check_keyboard(window);
        assert!(has_keyboard(id) && focus() == inside && who_has_keyboard(window) == "page");
        assert!(matches!(crate::news(id)[..], [Event::Focus | Event::FocusAlone]));
        check_keyboard(window);
        assert_eq!(crate::news(id), []);
    }

    #[test]
    fn the_frame_of_a_page_gives_the_keyboard_to_the_window() {
        let (window, _, inside) = window_with_page();
        let frame = unsafe { GetParent(inside) }.unwrap();
        let _ = unsafe { SetFocus(Some(frame)) };
        assert!(focus() == handle(window));
    }

    #[test]
    fn a_window_behind_another_one_stays_there() {
        let (window, _, _) = window_with_page();
        let front = make(w!("STATIC"), WINDOW_EX_STYLE::default(), None);
        let _ = unsafe { SetFocus(Some(front)) };
        assert!(unsafe { GetActiveWindow() } == front);
        take_keyboard(window);
        assert!(focus() == front);
    }
}
