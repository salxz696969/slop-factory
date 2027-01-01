//! The pages on a Mac: each is a WKWebView in a view of its own that lies over the view the app draws in. Tests and the
//! cloud use the stand-in there too.

pub use crate::stand_in::{Page, count, gets_keys, page, press, pretend, say, steal};

use crate::keyboard::{Holder as Holds, Next, compare};
use crate::wire::{Action, Area, Chord, Event, Hole, Nav, PageId, Place, Profile, State, Window, tell, wake_with};
use crate::{Fingers, Setup, rules, stand_in};
use block2::{DynBlock, RcBlock};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, available, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSApplication, NSBitmapImageFileType, NSBitmapImageRep, NSColor, NSEvent,
    NSEventMask, NSEventModifierFlags, NSEventType, NSImage, NSModalResponseOK, NSOpenPanel, NSPrintInfo, NSResponder,
    NSView, NSWorkspace,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGMutablePath;
use objc2_foundation::{
    NSArray, NSDate, NSDictionary, NSError, NSKeyValueChangeKey, NSKeyValueObservingOptions, NSNumber,
    NSObjectNSKeyValueCoding, NSObjectNSKeyValueObserverRegistration, NSString, NSURL, NSURLRequest, NSURLResponse,
    NSUUID, ns_string,
};
use objc2_quartz_core::{CAShapeLayer, kCAFillRuleEvenOdd};
use objc2_web_kit::{
    WKAudiovisualMediaTypes, WKContentRuleList, WKContentRuleListStore, WKContentWorld, WKDownload, WKDownloadDelegate,
    WKFindConfiguration, WKFindResult, WKFrameInfo, WKMediaCaptureType, WKNavigation, WKNavigationAction,
    WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationResponse, WKNavigationResponsePolicy, WKNavigationType,
    WKOpenPanelParameters, WKPermissionDecision, WKScriptMessage, WKScriptMessageHandler, WKSecurityOrigin,
    WKUIDelegate, WKUserContentController, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore, WKWindowFeatures,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;

#[path = "webkit_agent.rs"]
mod agent;

/// The name by which a page of the app itself talks with the window.
const TALK: &str = "slop";
/// What a page is asked about all the time.
const WATCHED: [&str; 5] = ["title", "URL", "loading", "canGoBack", "canGoForward"];

type SaveTo = RcBlock<dyn Fn(*mut NSURL)>;
type Decide = RcBlock<dyn Fn(WKPermissionDecision)>;

struct Live {
    view: Retained<WKWebView>,
    frame: Retained<Frame>,
    listener: Retained<Listener>,
}

struct Kept {
    window: Window,
    live: Live,
    /// The address of the server, for a page of the app itself.
    own: Option<String>,
    place: Place,
    state: State,
    failed: Option<String>,
    /// Loads once the rules are there.
    waits: Option<String>,
    next: u64,
    downloads: HashMap<u64, (Retained<WKDownload>, SaveTo)>,
    permissions: HashMap<u64, Decide>,
    searched: (String, i32, i32),
}

#[derive(Default)]
enum Rules {
    #[default]
    None,
    Coming,
    There(Retained<WKContentRuleList>),
}

#[derive(Default)]
struct Host {
    closed: Vec<rules::Closed>,
    pages: HashMap<PageId, Kept>,
    /// The views that the app draws in, by what it calls them.
    windows: HashMap<isize, Weak<NSView>>,
    keyboard: Option<PageId>,
    keys: HashMap<Chord, bool>,
    /// The same for the pages of the app itself.
    own_keys: HashMap<Chord, bool>,
    /// Hears keys and clicks before the pages do.
    monitor: Option<Retained<AnyObject>>,
    rules: Rules,
    /// What is kept of pages without traces, as long as one of them is open.
    private: Option<Retained<WKWebsiteDataStore>>,
}

thread_local! {
    static HOST: RefCell<Host> = RefCell::default();
}

fn host<T>(look: impl FnOnce(&mut Host) -> T) -> T {
    HOST.with_borrow_mut(look)
}

fn with<T>(id: PageId, look: impl FnOnce(&mut Kept) -> T) -> Option<T> {
    host(|host| host.pages.get_mut(&id).map(look))
}

fn view_of(id: PageId) -> Option<Retained<WKWebView>> {
    with(id, |page| page.live.view.clone())
}

fn ns(text: &str) -> Retained<NSString> {
    NSString::from_str(text)
}

// --- The view around a page ---

#[derive(Default)]
struct Shape {
    /// Where the window shows through, from the corner of the page.
    holes: RefCell<Vec<CGRect>>,
    covered: Cell<bool>,
}

define_class!(
    // SAFETY: NSView has no demands on what is made from it but the main thread, and this has no `Drop`.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SlopFactoryPageFrame"]
    #[ivars = Shape]
    struct Frame;

    // SAFETY: nothing has to be done for it.
    unsafe impl NSObjectProtocol for Frame {}

    impl Frame {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        /// What lies over the page takes the clicks there.
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, point: CGPoint) -> Option<Retained<NSView>> {
            // SAFETY: the same method of NSView, with what it was asked with.
            if self.is_open_at(point) { None } else { unsafe { msg_send![super(self), hitTest: point] } }
        }
    }
);

impl Frame {
    fn new(main: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(Shape::default());
        // SAFETY: `init` of NSView takes nothing and gives the view back.
        unsafe { msg_send![super(this), init] }
    }

    /// Whether the window has the mouse at this place of the view around it.
    fn is_open_at(&self, point: CGPoint) -> bool {
        let corner = self.frame().origin;
        let (x, y) = (point.x - corner.x, point.y - corner.y);
        let holds = |hole: &CGRect| {
            (hole.origin.x..hole.origin.x + hole.size.width).contains(&x)
                && (hole.origin.y..hole.origin.y + hole.size.height).contains(&y)
        };
        self.ivars().covered.get() || self.ivars().holes.borrow().iter().any(holds)
    }
}

// --- What a page tells ---

define_class!(
    // SAFETY: NSObject has no demands on what is made from it, and this has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SlopFactoryPageListener"]
    #[ivars = PageId]
    struct Listener;

    // SAFETY: nothing has to be done for it.
    unsafe impl NSObjectProtocol for Listener {}

    impl Listener {
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn changed(
            &self,
            _: Option<&NSString>,
            _: Option<&AnyObject>,
            _: Option<&NSDictionary<NSKeyValueChangeKey, AnyObject>>,
            _: *mut c_void,
        ) {
            refresh(*self.ivars());
        }
    }

    // SAFETY: the methods have the forms that the protocol gives them, and answer each question once.
    unsafe impl WKNavigationDelegate for Listener {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn may_go(
            &self,
            _: &WKWebView,
            action: &WKNavigationAction,
            decide: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            decide.call((where_to(*self.ivars(), action),));
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn may_show(
            &self,
            _: &WKWebView,
            response: &WKNavigationResponse,
            decide: &DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            // SAFETY: called on the main thread with an answer that is there.
            let shows = unsafe { response.canShowMIMEType() };
            decide.call((if shows { WKNavigationResponsePolicy::Allow } else { WKNavigationResponsePolicy::Download },));
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn started(&self, _: &WKWebView, _: Option<&WKNavigation>) {
            with(*self.ivars(), |page| page.failed = None);
            refresh(*self.ivars());
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn finished(&self, _: &WKWebView, _: Option<&WKNavigation>) {
            refresh(*self.ivars());
            find_icon(*self.ivars());
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_not_start(&self, _: &WKWebView, _: Option<&WKNavigation>, error: &NSError) {
            failed(*self.ivars(), error);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn broke_off(&self, _: &WKWebView, _: Option<&WKNavigation>, error: &NSError) {
            failed(*self.ivars(), error);
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn ended(&self, _: &WKWebView) {
            let id = *self.ivars();
            close(id);
            tell(id, Event::Gone("The page stopped working.".into()));
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn action_saves(&self, _: &WKWebView, _: &WKNavigationAction, download: &WKDownload) {
            // SAFETY: the listener lives as long as its page, and the download is given up with that.
            unsafe { download.setDelegate(Some(ProtocolObject::from_ref(self))) };
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn response_saves(&self, _: &WKWebView, _: &WKNavigationResponse, download: &WKDownload) {
            // SAFETY: as above.
            unsafe { download.setDelegate(Some(ProtocolObject::from_ref(self))) };
        }
    }

    // SAFETY: as above.
    unsafe impl WKDownloadDelegate for Listener {
        #[unsafe(method(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:))]
        fn where_to_save(
            &self,
            download: &WKDownload,
            response: &NSURLResponse,
            name: &NSString,
            answer: &DynBlock<dyn Fn(*mut NSURL)>,
        ) {
            let from = response.URL().and_then(|url| url.host()).map(|host| host.to_string()).unwrap_or_default();
            // SAFETY: the download is there, as it asks.
            let download = unsafe { Retained::retain(std::ptr::from_ref(download).cast_mut()) };
            let id = *self.ivars();
            let number = download.and_then(|download| {
                with(id, |page| {
                    page.next += 1;
                    page.downloads.insert(page.next, (download, answer.copy()));
                    page.next
                })
            });
            match number {
                Some(number) => tell(id, Event::Download { number, name: name.to_string(), from }),
                None => answer.call((std::ptr::null_mut(),)),
            }
        }
    }

    // SAFETY: as above.
    unsafe impl WKUIDelegate for Listener {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn opens(
            &self,
            _: &WKWebView,
            configuration: &WKWebViewConfiguration,
            action: &WKNavigationAction,
            _: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            open_other(*self.ivars(), configuration, action)
        }

        #[unsafe(method(webViewDidClose:))]
        fn closed(&self, _: &WKWebView) {
            tell(*self.ivars(), Event::Closed);
        }

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn says(&self, _: &WKWebView, words: &NSString, from: &WKFrameInfo, done: &DynBlock<dyn Fn()>) {
            ask(self.mtm(), words, from, false);
            done.call(());
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn asks(&self, _: &WKWebView, words: &NSString, from: &WKFrameInfo, done: &DynBlock<dyn Fn(Bool)>) {
            done.call((Bool::new(ask(self.mtm(), words, from, true)),));
        }

        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        fn wants_to_record(
            &self,
            _: &WKWebView,
            origin: &WKSecurityOrigin,
            _: &WKFrameInfo,
            what: WKMediaCaptureType,
            decide: &DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            let id = *self.ivars();
            let kind = if what == WKMediaCaptureType::Microphone { "microphone" } else { "camera" };
            // SAFETY: the site is there, as it asks.
            let from = unsafe { origin.host() }.to_string();
            let number = with(id, |page| {
                // The files of the person have nothing to record.
                page.own.is_none().then(|| {
                    page.next += 1;
                    page.permissions.insert(page.next, decide.copy());
                    page.next
                })
            });
            match number.flatten() {
                Some(number) => tell(id, Event::Permission { number, kind: kind.into(), from }),
                None => decide.call((WKPermissionDecision::Deny,)),
            }
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn wants_files(
            &self,
            _: &WKWebView,
            wanted: &WKOpenPanelParameters,
            _: &WKFrameInfo,
            answer: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            let panel = NSOpenPanel::openPanel(self.mtm());
            // SAFETY: what is wanted is there, as it asks.
            let (many, folders) = unsafe { (wanted.allowsMultipleSelection(), wanted.allowsDirectories()) };
            panel.setAllowsMultipleSelection(many);
            panel.setCanChooseDirectories(folders);
            let chosen = (panel.runModal() == NSModalResponseOK).then(|| panel.URLs());
            answer.call((chosen.as_deref().map_or(std::ptr::null_mut(), |it| std::ptr::from_ref(it).cast_mut()),));
        }
    }

    // SAFETY: as above.
    unsafe impl WKScriptMessageHandler for Listener {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn said(&self, _: &WKUserContentController, message: &WKScriptMessage) {
            // SAFETY: the message is there, and what it holds is looked at before it is taken for text.
            let (from_page, body) = unsafe { (message.frameInfo().isMainFrame(), message.body()) };
            // A file that is shown in a frame of the page has nothing to say.
            if let Some(words) = body.downcast_ref::<NSString>().filter(|_| from_page) {
                tell(*self.ivars(), Event::Said(words.to_string()));
            }
        }
    }
);

impl Listener {
    fn new(main: MainThreadMarker, id: PageId) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(id);
        // SAFETY: `init` of NSObject takes nothing and gives the object back.
        unsafe { msg_send![super(this), init] }
    }
}

fn address_of(action: &WKNavigationAction) -> String {
    // SAFETY: called on the main thread with an action that is there.
    let url = unsafe { action.request() }.URL().and_then(|url| url.absoluteString());
    url.map(|url| url.to_string()).unwrap_or_default()
}

fn may_open(address: &str) -> bool {
    host(|host| rules::may_open(address, &host.closed))
}

/// Whether a page may go to an address, or saves what is there.
fn where_to(id: PageId, action: &WKNavigationAction) -> WKNavigationActionPolicy {
    let url = address_of(action);
    // SAFETY: called on the main thread with an action that is there.
    let (saves, clicked, whole) = unsafe {
        let clicked = action.navigationType() == WKNavigationType::LinkActivated;
        (action.shouldPerformDownload(), clicked, action.targetFrame().is_none_or(|frame| frame.isMainFrame()))
    };
    if let Some(Some(server)) = with(id, |page| page.own.clone()) {
        let here = url.strip_prefix(&server).is_some_and(|rest| rest.starts_with("/viewer/") || !whole);
        let inside = !whole && ["blob:", "data:", "about:"].iter().any(|start| url.starts_with(start));
        if here || inside {
            return WKNavigationActionPolicy::Allow;
        }
        // A link in a file opens where links open.
        if clicked {
            tell(id, Event::Opened { page: id, url });
        }
        return WKNavigationActionPolicy::Cancel;
    }
    if !may_open(&url) {
        if clicked
            && rules::is_for_program(&url)
            && let Some(url) = NSURL::URLWithString(&ns(&url))
        {
            NSWorkspace::sharedWorkspace().openURL(&url);
        }
        return WKNavigationActionPolicy::Cancel;
    }
    if saves { WKNavigationActionPolicy::Download } else { WKNavigationActionPolicy::Allow }
}

/// Makes the page that another one opens. One of the app itself only tells where it wants to go.
fn open_other(
    id: PageId,
    configuration: &WKWebViewConfiguration,
    action: &WKNavigationAction,
) -> Option<Retained<WKWebView>> {
    let url = address_of(action);
    let (window, own, zoom) = with(id, |page| (page.window, page.own.is_some(), page.state.zoom))?;
    if own {
        tell(id, Event::Opened { page: id, url });
        return None;
    }
    if !url.is_empty() && !may_open(&url) {
        return None;
    }
    let new = PageId::new();
    let view = make(new, window, configuration, None, &url, zoom)?;
    tell(id, Event::Opened { page: new, url });
    Some(view)
}

/// Shows what a page says, and gives whether the person agreed.
fn ask(main: MainThreadMarker, words: &NSString, from: &WKFrameInfo, question: bool) -> bool {
    // SAFETY: the frame is there, as it asks.
    let site = unsafe { from.securityOrigin().host() }.to_string();
    let alert = NSAlert::new(main);
    alert.setMessageText(&ns(&format!("{} says", if site.is_empty() { "The page" } else { &site })));
    alert.setInformativeText(words);
    alert.addButtonWithTitle(ns_string!("OK"));
    if question {
        alert.addButtonWithTitle(ns_string!("Cancel"));
    }
    alert.runModal() == NSAlertFirstButtonReturn
}

/// Looks at the page again and tells when something changed.
fn refresh(id: PageId) {
    let Some(view) = view_of(id) else { return };
    // SAFETY: called on the main thread, and all of it only reads.
    let (url, title, loading, back, forward) =
        unsafe { (view.URL(), view.title(), view.isLoading(), view.canGoBack(), view.canGoForward()) };
    let url = url.and_then(|url| url.absoluteString()).map(|url| url.to_string());
    let state = with(id, |page| {
        let before = page.state.clone();
        let state = &mut page.state;
        state.nav = match &page.failed {
            Some(reason) => Nav::Failed(reason.clone()),
            // Its first address waits for the rules.
            None if loading || page.waits.is_some() => Nav::Loading,
            None => Nav::Done,
        };
        if page.failed.is_none()
            && let Some(url) = url.filter(|url| !url.is_empty())
        {
            state.url = url;
        }
        state.title = title.map(|title| title.to_string()).unwrap_or_default();
        (state.can_go_back, state.can_go_forward) = (back, forward);
        (*state != before).then(|| state.clone())
    });
    if let Some(state) = state.flatten() {
        tell(id, Event::State(state));
    }
}

/// The name that Chromium has for what went wrong.
fn reason(code: isize) -> &'static str {
    match code {
        -1001 => "ERR_CONNECTION_TIMED_OUT",
        -1003 | -1006 => "ERR_NAME_NOT_RESOLVED",
        -1004 => "ERR_CONNECTION_REFUSED",
        -1005 => "ERR_CONNECTION_RESET",
        -1007 => "ERR_TOO_MANY_REDIRECTS",
        -1009 => "ERR_INTERNET_DISCONNECTED",
        -1201 | -1204 => "ERR_CERT_DATE_INVALID",
        -1202 | -1203 => "ERR_CERT_COMMON_NAME_INVALID",
        -1200 => "ERR_SSL_PROTOCOL_ERROR",
        _ => "ERR_FAILED",
    }
}

fn failed(id: PageId, error: &NSError) {
    let code = error.code();
    // Given up for another address, or it became a download.
    if code == -999 || (error.domain().to_string() == "WebKitErrorDomain" && code == 102) {
        return refresh(id);
    }
    let address = error.userInfo().objectForKey(ns_string!("NSErrorFailingURLStringKey"));
    let address = address.and_then(|address| address.downcast::<NSString>().ok()).map(|address| address.to_string());
    with(id, |page| {
        page.failed = Some(reason(code).into());
        if let Some(address) = address {
            page.state.url = address;
        }
    });
    refresh(id);
}

/// Asks the page for its icon as a PNG.
fn find_icon(id: PageId) {
    const ICON: &str = "const link = document.querySelector('link[rel~=\"icon\"]'); \
        const from = link ? link.href : location.origin + '/favicon.ico'; \
        const picture = new Image(); picture.crossOrigin = 'anonymous'; picture.src = from; await picture.decode(); \
        const canvas = document.createElement('canvas'); canvas.width = canvas.height = 32; \
        canvas.getContext('2d').drawImage(picture, 0, 0, 32, 32); return canvas.toDataURL('image/png')";
    if with(id, |page| page.own.is_none()) == Some(true) {
        run(id, ICON, move |found| {
            let png = found.ok().and_then(|url| from_base64(url.split_once(',')?.1));
            tell(id, Event::Icon(png.filter(|png| !png.is_empty())));
        });
    }
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut held, mut bits) = (0_u32, 0);
    for sign in text.bytes().filter(|sign| *sign != b'=') {
        let value = match sign {
            b'A'..=b'Z' => sign - b'A',
            b'a'..=b'z' => sign - b'a' + 26,
            b'0'..=b'9' => sign - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        held = held << 6 | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
        }
    }
    Some(out)
}

/// Runs the body of a function in the page, apart from its own scripts, and gives the text that it returns.
fn run(id: PageId, body: &str, then: impl Fn(Result<String, String>) + 'static) {
    let (Some(view), Some(main)) = (view_of(id), MainThreadMarker::new()) else { return };
    let done = RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
        // SAFETY: both are there or null for as long as this runs.
        let (value, error) = unsafe { (value.as_ref(), error.as_ref()) };
        then(match (error, value.and_then(|value| value.downcast_ref::<NSString>())) {
            (Some(error), _) => Err(error.localizedDescription().to_string()),
            (None, words) => Ok(words.map(|words| words.to_string()).unwrap_or_default()),
        });
    });
    // SAFETY: called on the main thread, and there are no arguments whose type could be wrong.
    unsafe {
        view.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
            &ns(body),
            None,
            None,
            &WKContentWorld::defaultClientWorld(main),
            Some(&done),
        );
    }
}

// --- What the app asks for ---

pub fn configure(setup: Setup) {
    if std::env::var_os("SLOP_FACTORY_STAND_IN_PAGES").is_some() {
        pretend();
    }
    if stand_in::pretends() {
        return stand_in::configure(setup);
    }
    wake_with(setup.wake);
    host(|host| {
        if host.closed != setup.closed {
            host.rules = Rules::None;
        }
        host.closed = setup.closed;
    });
}

pub fn want_keys(keys: impl IntoIterator<Item = (Chord, bool)>) {
    if stand_in::pretends() {
        return stand_in::want_keys(keys);
    }
    host(|host| host.keys = keys.into_iter().collect());
}

pub fn want_own_keys(keys: impl IntoIterator<Item = (Chord, bool)>) {
    if !stand_in::pretends() {
        host(|host| host.own_keys = keys.into_iter().collect());
    }
}

/// Whether there are pages of the app itself.
pub fn shows_files() -> bool {
    !stand_in::pretends()
}

pub fn has_keyboard(id: PageId) -> bool {
    if stand_in::pretends() {
        return stand_in::has_keyboard(id);
    }
    host(|host| host.keyboard == Some(id))
}

pub fn has_person(id: PageId) -> bool {
    if stand_in::pretends() { stand_in::has_person(id) } else { has_keyboard(id) }
}

/// No fingers here: a Mac tells the window itself what they do.
pub fn fingers(window: Window) -> Fingers {
    if stand_in::pretends() { stand_in::fingers(window) } else { Fingers::default() }
}

/// The view that is being drawn in with OpenGL. Only while a picture of it is made.
pub fn window_being_drawn() -> Option<Window> {
    if stand_in::pretends() {
        return stand_in::window_being_drawn();
    }
    let main = MainThreadMarker::new()?;
    #[allow(deprecated)]
    let view = objc2_app_kit::NSOpenGLContext::currentContext()?.view(main)?;
    let window = Window(Retained::as_ptr(&view) as isize);
    host(|host| host.windows.insert(window.0, Weak::from_retained(&view)));
    Some(window)
}

fn canvas(window: Window) -> Option<Retained<NSView>> {
    host(|host| host.windows.get(&window.0).and_then(Weak::load))
}

/// The page that a view or a part of a view belongs to.
fn page_with(view: &NSView) -> Option<PageId> {
    host(|host| host.pages.iter().find(|(_, page)| view.isDescendantOf(&page.live.frame)).map(|(id, _)| *id))
}

fn holder(window: Window) -> Option<PageId> {
    let first = canvas(window)?.window()?.firstResponder()?;
    page_with(first.downcast_ref::<NSView>()?)
}

pub fn take_keyboard(window: Window) {
    if stand_in::pretends() {
        return stand_in::take_keyboard(window);
    }
    host(|host| host.keyboard = None);
    if holder(window).is_some()
        && let Some(view) = canvas(window)
        && let Some(around) = view.window()
    {
        around.makeFirstResponder(Some(&view));
    }
}

pub fn keep_keyboard(window: Window) {
    if stand_in::pretends() { stand_in::keep_keyboard(window) } else { take_keyboard(window) }
}

pub fn check_keyboard(window: Window) {
    if stand_in::pretends() {
        return stand_in::check_keyboard(window);
    }
    let holds = holder(window)
        .and_then(|page| with(page, |kept| Holds { page, seen: kept.place.shown && !kept.place.covered }));
    match compare(host(|host| host.keyboard), holds) {
        Next::Nothing if holds.is_none() => host(|host| host.keyboard = None),
        Next::Nothing => {}
        Next::Take => take_keyboard(window),
        Next::Note(id) => {
            host(|host| host.keyboard = Some(id));
            tell(id, Event::FocusAlone);
        }
    }
}

pub fn who_has_keyboard(window: Window) -> &'static str {
    if stand_in::pretends() {
        return stand_in::who_has_keyboard(window);
    }
    if holder(window).is_some() { "page" } else { "app" }
}

/// Brings the window of the system that holds this one to the front.
pub(crate) fn raise(window: Window) {
    let Some(around) = canvas(window).and_then(|view| view.window()) else { return };
    let app = NSApplication::sharedApplication(around.mtm());
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
    if around.isMiniaturized() {
        around.deminiaturize(None);
    }
    around.makeKeyAndOrderFront(None);
}

/// A line of the menu for editing, for the page that has the keyboard. Gives whether there is one.
pub fn edit(what: &str) -> bool {
    let action = match what {
        "copy" => sel!(copy:),
        "cut" => sel!(cut:),
        "paste" => sel!(paste:),
        _ => return false,
    };
    let Some(view) = host(|host| host.keyboard).and_then(view_of) else { return false };
    send(&view, action);
    true
}

fn send(view: &WKWebView, action: Sel) {
    let app = NSApplication::sharedApplication(view.mtm());
    // SAFETY: these actions take anybody who sends them, and one that is not known does nothing.
    unsafe { app.sendAction_to_from(action, Some(view), None) };
}

/// Hears keys and clicks before the pages, as the app has keys that count there too.
fn listen() {
    if host(|host| host.monitor.is_some()) {
        return;
    }
    let hears = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: the event is there for as long as this runs.
        if takes(unsafe { event.as_ref() }) { std::ptr::null_mut() } else { event.as_ptr() }
    });
    let mask = NSEventMask::KeyDown | NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown;
    // SAFETY: what is given back is the event itself or nothing.
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &hears) };
    host(|host| host.monitor = monitor);
}

/// Whether the app keeps this event for itself.
fn takes(event: &NSEvent) -> bool {
    let Some(main) = MainThreadMarker::new() else { return false };
    let Some(window) = event.window(main) else { return false };
    if event.r#type() != NSEventType::KeyDown {
        let hit = window.contentView().and_then(|view| {
            // SAFETY: called on the main thread, and the view around it is only asked.
            let point = unsafe { view.superview() }.map_or(event.locationInWindow(), |around| {
                around.convertPoint_fromView(event.locationInWindow(), None)
            });
            view.hitTest(point)
        });
        if let Some(id) = hit.and_then(|view| page_with(&view)) {
            host(|host| host.keyboard = Some(id));
            tell(id, Event::Focus);
        }
        return false;
    }
    let first = window.firstResponder();
    let Some(id) = first.as_deref().and_then(|first| page_with(first.downcast_ref::<NSView>()?)) else {
        return false;
    };
    let Some(chord) = chord_of(event) else { return false };
    let own = with(id, |page| page.own.is_some()).unwrap_or(false);
    let keys = |host: &mut Host| if own { host.own_keys.get(&chord).copied() } else { host.keys.get(&chord).copied() };
    if let Some(leaves) = host(keys) {
        if leaves && let Some(window) = with(id, |page| page.window) {
            take_keyboard(window);
        }
        tell(id, Event::Key { chord, repeat: event.isARepeat() });
        return true;
    }
    // The menus only show their keys, so nobody else does this for a page.
    let action = match (chord.ctrl && !chord.alt, chord.shift, char::from_u32(chord.key)) {
        (true, false, Some('C')) => sel!(copy:),
        (true, false, Some('X')) => sel!(cut:),
        (true, _, Some('V')) => sel!(paste:),
        _ => return false,
    };
    if let Some(view) = view_of(id) {
        send(&view, action);
    }
    true
}

/// The number Windows has for a key, by its place on the keyboard of a Mac or by its sign.
pub(crate) fn number_of(code: u16, sign: Option<char>) -> Option<u32> {
    let sign = sign.map(|sign| sign.to_ascii_uppercase());
    Some(match code {
        36 | 76 => 0x0d,
        48 => 0x09,
        49 => 0x20,
        51 => 0x08,
        53 => 0x1b,
        115 => 0x24,
        116 => 0x21,
        117 => 0x2e,
        119 => 0x23,
        121 => 0x22,
        123 => 0x25,
        124 => 0x27,
        125 => 0x28,
        126 => 0x26,
        122 => 0x70,
        120 => 0x71,
        99 => 0x72,
        118 => 0x73,
        96 => 0x74,
        97 => 0x75,
        98 => 0x76,
        100 => 0x77,
        101 => 0x78,
        109 => 0x79,
        103 => 0x7a,
        111 => 0x7b,
        // The keys of the numbers, also where Shift gives another sign.
        code @ (18..=21 | 23 | 22 | 26 | 28 | 25 | 29) => {
            let number = [(18, 1), (19, 2), (20, 3), (21, 4), (23, 5), (22, 6), (26, 7), (28, 8), (25, 9), (29, 0)];
            0x30 + number.iter().find(|(known, _)| *known == code)?.1
        }
        _ => match sign? {
            sign @ 'A'..='Z' => u32::from(sign),
            '=' | '+' => 0xbb,
            '-' | '_' => 0xbd,
            ',' | '<' => 0xbc,
            '.' | '>' => 0xbe,
            '/' | '?' => 0xbf,
            ';' | ':' => 0xba,
            '`' | '~' => 0xc0,
            '[' | '{' => 0xdb,
            '\\' | '|' => 0xdc,
            ']' | '}' => 0xdd,
            '\'' | '"' => 0xde,
            _ => return None,
        },
    })
}

/// A key as Windows numbers it, with Command in the place of Ctrl.
fn chord_of(event: &NSEvent) -> Option<Chord> {
    let held = event.modifierFlags();
    // Command and Tab are for the programs, so only this one is with Control, as everywhere on a Mac.
    let tabs = event.keyCode() == 48 && !held.contains(NSEventModifierFlags::Command);
    if held.contains(NSEventModifierFlags::Control) && !tabs {
        return None;
    }
    let sign = event.charactersIgnoringModifiers().and_then(|signs| signs.to_string().chars().next());
    let key = number_of(event.keyCode(), sign)?;
    Some(Chord {
        key,
        ctrl: held.contains(NSEventModifierFlags::Command) || held.contains(NSEventModifierFlags::Control),
        alt: held.contains(NSEventModifierFlags::Option),
        shift: held.contains(NSEventModifierFlags::Shift),
    })
}

/// Where the pages of a profile keep their data. Before macOS 14 all but those without traces share one place.
fn store_of(main: MainThreadMarker, profile: &Profile) -> Retained<WKWebsiteDataStore> {
    // SAFETY: called on the main thread. The name of a store may be any number.
    unsafe {
        if profile.private {
            let known = host(|host| host.private.clone());
            return known.unwrap_or_else(|| {
                let made = WKWebsiteDataStore::nonPersistentDataStore(main);
                host(|host| host.private = Some(made.clone()));
                made
            });
        }
        if !available!(macos = 14.0) {
            return WKWebsiteDataStore::defaultDataStore(main);
        }
        let hash = |start: u64| {
            profile.name.bytes().fold(start, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3))
        };
        let (one, two) = (hash(0xcbf2_9ce4_8422_2325).to_be_bytes(), hash(0x9ae1_6a3b_2f90_404f).to_be_bytes());
        let hex: String = one.iter().chain(&two).map(|byte| format!("{byte:02x}")).collect();
        let name = format!("{}-{}-4{}-a{}-{}", &hex[..8], &hex[8..12], &hex[13..16], &hex[17..20], &hex[20..]);
        match NSUUID::initWithUUIDString(objc2::AllocAnyThread::alloc(), &ns(&name)) {
            Some(name) => WKWebsiteDataStore::dataStoreForIdentifier(&name, main),
            None => WKWebsiteDataStore::defaultDataStore(main),
        }
    }
}

/// Makes the view of a page and puts it into the window, where it shows once it has a place.
fn make(
    id: PageId,
    window: Window,
    configuration: &WKWebViewConfiguration,
    own: Option<String>,
    url: &str,
    zoom: f64,
) -> Option<Retained<WKWebView>> {
    let main = MainThreadMarker::new()?;
    let below = canvas(window)?;
    listen();
    let listener = Listener::new(main, id);
    let size = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(800.0, 600.0));
    let frame = Frame::new(main);
    frame.setFrame(size);
    frame.setWantsLayer(true);
    frame.setHidden(true);
    // SAFETY: called on the main thread. The listener lives as long as the view, and is taken off it before.
    let view = unsafe {
        if own.is_some() {
            let talks = ProtocolObject::from_ref(&*listener);
            configuration.userContentController().addScriptMessageHandler_name(talks, &ns(TALK));
        }
        let view = WKWebView::initWithFrame_configuration(WKWebView::alloc(main), size, configuration);
        view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*listener)));
        view.setUIDelegate(Some(ProtocolObject::from_ref(&*listener)));
        for name in WATCHED {
            let options = NSKeyValueObservingOptions::empty();
            view.addObserver_forKeyPath_options_context(&listener, &ns(name), options, std::ptr::null_mut());
        }
        if own.is_some() {
            // The window shows through where the page has no color, so it wears the look of the app.
            view.setValue_forKey(Some(&NSNumber::new_bool(false)), ns_string!("drawsBackground"));
            view.setUnderPageBackgroundColor(Some(&NSColor::clearColor()));
        } else {
            view.setAllowsBackForwardNavigationGestures(true);
            view.setAllowsMagnification(true);
            if available!(macos = 13.3) {
                view.setInspectable(true);
            }
        }
        view.setPageZoom(zoom);
        view
    };
    // It is as large as the view around it.
    view.setAutoresizingMask(
        objc2_app_kit::NSAutoresizingMaskOptions::ViewWidthSizable
            | objc2_app_kit::NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    frame.addSubview(&view);
    below.addSubview(&frame);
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
    let page = Kept {
        window,
        live: Live { view: view.clone(), frame, listener },
        own,
        place: Place::default(),
        state: state.clone(),
        failed: None,
        waits: None,
        next: 0,
        downloads: HashMap::new(),
        permissions: HashMap::new(),
        searched: (String::new(), 0, 0),
    };
    host(|host| host.pages.insert(id, page));
    tell(id, Event::State(state));
    Some(view)
}

const NO_WINDOW: &str = "The page has no window.";

/// Opens a page in this window. It shows once it has a place.
pub fn open(window: Window, url: &str, profile: Profile, zoom: f64) -> PageId {
    if stand_in::pretends() {
        return stand_in::open(window, url, profile, zoom);
    }
    let id = PageId::new();
    let made = MainThreadMarker::new().and_then(|main| {
        // SAFETY: called on the main thread.
        let configuration = unsafe {
            let configuration = WKWebViewConfiguration::new(main);
            configuration.setWebsiteDataStore(&store_of(main, &profile));
            configuration.setApplicationNameForUserAgent(Some(ns_string!("Version/18.3 Safari/605.1.15")));
            configuration.preferences().setElementFullscreenEnabled(true);
            configuration
                .preferences()
                .setValue_forKey(Some(&NSNumber::new_bool(true)), ns_string!("developerExtrasEnabled"));
            configuration
        };
        make(id, window, &configuration, None, url, zoom)
    });
    if made.is_none() {
        tell(id, Event::Gone(NO_WINDOW.into()));
        return id;
    }
    with(id, |page| page.waits = Some(url.to_owned()));
    go_with_rules();
    id
}

/// A page of the app itself, which may reach the servers of the app and talk with the window. It shows nothing but what
/// is under `/viewer/` there, and keeps nothing.
pub fn open_own(window: Window, url: &str) -> PageId {
    if stand_in::pretends() {
        return stand_in::open_own(window, url);
    }
    let id = PageId::new();
    let server = url.find("/viewer/").map(|end| url[..end].to_owned());
    let made = MainThreadMarker::new().zip(server).and_then(|(main, server)| {
        // SAFETY: called on the main thread.
        let configuration = unsafe {
            let configuration = WKWebViewConfiguration::new(main);
            configuration.setWebsiteDataStore(&store_of(main, &Profile { name: "own".into(), private: true }));
            configuration.setMediaTypesRequiringUserActionForPlayback(WKAudiovisualMediaTypes::empty());
            configuration.preferences().setElementFullscreenEnabled(true);
            configuration
        };
        make(id, window, &configuration, Some(server), url, 1.0)
    });
    match made {
        Some(view) => load(&view, url),
        None => tell(id, Event::Gone(NO_WINDOW.into())),
    }
    id
}

fn load(view: &WKWebView, url: &str) {
    if let Some(url) = NSURL::URLWithString(&ns(url)) {
        // SAFETY: called on the main thread.
        unsafe { view.loadRequest(&NSURLRequest::requestWithURL(&url)) };
    }
}

/// The addresses of the servers of the app, as WebKit wants them: it asks nobody else before a page loads something.
fn blocked(closed: &[rules::Closed]) -> String {
    // A slash or nothing comes after the port in every address that WebKit asks about. It knows no "or" in a filter.
    let ends = |closed: &rules::Closed| ["/", "$"].map(|end| format!("{}{end}", closed.port()));
    let rule =
        |end: String| format!(r#"{{"trigger":{{"url-filter":"^[a-z]+://[^/]*:{end}"}},"action":{{"type":"block"}}}}"#);
    format!("[{}]", closed.iter().flat_map(ends).map(rule).collect::<Vec<_>>().join(","))
}

/// Loads the pages that wait, once no page can get to the servers of the app.
fn go_with_rules() {
    let Some(main) = MainThreadMarker::new() else { return };
    let (known, closed) = host(|host| match &host.rules {
        Rules::There(rules) => (Some(rules.clone()), Vec::new()),
        Rules::Coming => (None, Vec::new()),
        Rules::None => (None, host.closed.clone()),
    });
    if known.is_none() && closed.is_empty() && host(|host| !host.closed.is_empty()) {
        return;
    }
    if known.is_none() && !closed.is_empty() {
        host(|host| host.rules = Rules::Coming);
        let ready = RcBlock::new(|list: *mut WKContentRuleList, _: *mut NSError| {
            // SAFETY: it is there or null, and is kept from here on.
            match unsafe { Retained::retain(list) } {
                Some(list) => {
                    host(|host| host.rules = Rules::There(list));
                    go_with_rules();
                }
                None => {
                    host(|host| host.rules = Rules::None);
                    for (id, _) in take_waiting() {
                        close(id);
                        tell(id, Event::Gone("The page could not be closed off from the app.".into()));
                    }
                }
            }
        });
        // SAFETY: called on the main thread, and `ready` takes what the store gives.
        unsafe {
            let Some(store) = WKContentRuleListStore::defaultStore(main) else { return };
            store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
                Some(ns_string!("slop-factory-servers")),
                Some(&ns(&blocked(&closed))),
                Some(&ready),
            );
        }
        return;
    }
    for (id, url) in take_waiting() {
        let Some(view) = view_of(id) else { continue };
        if let Some(rules) = &known {
            // SAFETY: called on the main thread.
            unsafe { view.configuration().userContentController().addContentRuleList(rules) };
        }
        load(&view, if may_open(&url) { &url } else { "about:blank" });
    }
}

fn take_waiting() -> Vec<(PageId, String)> {
    host(|host| host.pages.iter_mut().filter_map(|(id, page)| Some((*id, page.waits.take()?))).collect())
}

pub fn act(id: PageId, action: Action) {
    if stand_in::pretends() {
        return stand_in::act(id, action);
    }
    let (Some(view), Some(main)) = (view_of(id), MainThreadMarker::new()) else { return };
    // SAFETY: all of it is called on the main thread with a view that is there.
    unsafe {
        match action {
            Action::Navigate(url) => {
                if with(id, |page| page.waits.as_mut().map(|waits| waits.clone_from(&url))).flatten().is_none()
                    && may_open(&url)
                {
                    load(&view, &url);
                }
            }
            Action::Back => drop(view.goBack()),
            Action::Forward => drop(view.goForward()),
            Action::Reload if view.URL().is_none() => {
                if let Some(url) = with(id, |page| page.state.url.clone()) {
                    load(&view, &url);
                }
            }
            Action::Reload => drop(view.reload()),
            Action::HardReload => drop(view.reloadFromOrigin()),
            Action::Stop => view.stopLoading(),
            Action::Zoom(zoom) => {
                let state = with(id, |page| {
                    page.state.zoom = zoom;
                    page.state.clone()
                });
                view.setPageZoom(zoom);
                tell(id, Event::State(state.unwrap_or_else(|| unreachable!("the page is there"))));
            }
            Action::Mute(muted) => {
                let words = format!("document.querySelectorAll('video,audio').forEach(it => it.muted = {muted})");
                view.evaluateJavaScript_completionHandler(&ns(&words), None);
                if let Some(state) = with(id, |page| {
                    page.state.muted = muted;
                    page.state.clone()
                }) {
                    tell(id, Event::State(state));
                }
            }
            Action::Focus => {
                if let Some(window) = view.window() {
                    host(|host| host.keyboard = Some(id));
                    window.makeFirstResponder(Some(&view));
                    tell(id, Event::Focus);
                }
            }
            Action::ClearCookies => {
                forget(&view, main, |name| name.contains("Cookies") || name.contains("Storage") || name.contains("DB"));
            }
            Action::ClearCache => forget(&view, main, |name| name.contains("Cache")),
            Action::Find(words) => find(id, &view, main, words, false),
            Action::FindNext { back } => {
                if let Some(words) = with(id, |page| page.searched.0.clone()) {
                    find(id, &view, main, words, back);
                }
            }
            Action::Picture => {
                let done = RcBlock::new(move |picture: *mut NSImage, _: *mut NSError| {
                    if let Some(png) = picture.as_ref().and_then(png_of) {
                        tell(id, Event::Picture(png));
                    }
                });
                view.takeSnapshotWithConfiguration_completionHandler(None, &done);
            }
            Action::Download { number, allowed } => {
                let Some((download, answer)) = with(id, |page| page.downloads.remove(&number)).flatten() else {
                    return;
                };
                let name = download.originalRequest().and_then(|request| request.URL()?.lastPathComponent());
                let place = allowed.then(|| free_place(&name.map(|name| name.to_string()).unwrap_or_default()));
                let place = place.flatten().map(|place| NSURL::fileURLWithPath(&ns(&place)));
                answer.call((place.as_deref().map_or(std::ptr::null_mut(), |it| std::ptr::from_ref(it).cast_mut()),));
            }
            Action::Permission { number, allowed } => {
                if let Some(decide) = with(id, |page| page.permissions.remove(&number)).flatten() {
                    decide.call((if allowed { WKPermissionDecision::Grant } else { WKPermissionDecision::Deny },));
                }
            }
            // No header names these two, so they are only asked when they are there. Safari has the same tools.
            Action::DevTools if view.respondsToSelector(sel!(_inspector)) => {
                let tools: Option<Retained<NSObject>> = msg_send![&view, _inspector];
                if let Some(tools) = tools.filter(|tools| tools.respondsToSelector(sel!(show))) {
                    let () = msg_send![&tools, show];
                }
            }
            Action::DevTools => {}
            Action::Print => {
                let operation = view.printOperationWithPrintInfo(&NSPrintInfo::sharedPrintInfo());
                // Without a size the page is printed as nothing.
                if let Some(paper) = operation.view() {
                    paper.setFrame(view.bounds());
                }
                if let Some(window) = view.window() {
                    let nobody: Option<&AnyObject> = None;
                    operation.runOperationModalForWindow_delegate_didRunSelector_contextInfo(
                        &window,
                        nobody,
                        None,
                        std::ptr::null_mut(),
                    );
                }
            }
            Action::Run(script) => {
                if with(id, |page| page.own.is_some()) == Some(true) {
                    view.evaluateJavaScript_completionHandler(&ns(&script), None);
                }
            }
            Action::Protocol { number, method, parameters } => agent::act(id, number, &method, &parameters),
        }
    }
}

fn png_of(picture: &NSImage) -> Option<Vec<u8>> {
    let dots = NSBitmapImageRep::imageRepWithData(&*picture.TIFFRepresentation()?)?;
    // SAFETY: there are no properties whose type could be wrong.
    let png = unsafe { dots.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) };
    png.map(|png| png.to_vec())
}

/// A name in the folder for downloads that no file has.
fn free_place(name: &str) -> Option<String> {
    let folder = std::path::PathBuf::from(std::env::var_os("HOME")?).join("Downloads");
    let clean: String =
        name.chars().map(|sign| if "/:\\".contains(sign) || sign.is_control() { '_' } else { sign }).collect();
    let clean = clean.trim_start_matches('.');
    let clean = if clean.is_empty() { "download" } else { clean };
    let (start, end) = clean.rsplit_once('.').map_or((clean, String::new()), |(start, end)| (start, format!(".{end}")));
    let named = |number: u32| match number {
        0 => folder.join(clean),
        _ => folder.join(format!("{start} ({number}){end}")),
    };
    (0..1000).map(named).find(|place| !place.exists()).map(|place| place.to_string_lossy().into_owned())
}

/// Deletes what the pages of the profile of this one keep.
fn forget(view: &WKWebView, main: MainThreadMarker, wanted: impl Fn(&str) -> bool) {
    // SAFETY: called on the main thread.
    unsafe {
        let kinds = WKWebsiteDataStore::allWebsiteDataTypes(main);
        let kinds: Vec<_> = kinds.iter().filter(|kind| wanted(&kind.to_string())).collect();
        view.configuration().websiteDataStore().removeDataOfTypes_modifiedSince_completionHandler(
            &objc2_foundation::NSSet::from_retained_slice(&kinds),
            &NSDate::distantPast(),
            &RcBlock::new(|| {}),
        );
    }
}

/// Goes to the next place with these words. WebKit does not say how many there are, so the page counts them.
fn find(id: PageId, view: &WKWebView, main: MainThreadMarker, words: String, back: bool) {
    if words.is_empty() {
        with(id, |page| page.searched = (String::new(), 0, 0));
        // SAFETY: called on the main thread.
        unsafe { view.evaluateJavaScript_completionHandler(ns_string!("getSelection().removeAllRanges()"), None) };
        return;
    }
    let new = with(id, |page| {
        let new = page.searched.0 != words;
        if new {
            page.searched = (words.clone(), 0, 0);
        }
        new
    });
    let done = RcBlock::new(move |found: NonNull<WKFindResult>| {
        // SAFETY: it is there for as long as this runs.
        let found = unsafe { found.as_ref().matchFound() };
        let told = with(id, |page| {
            let (_, place, count) = &mut page.searched;
            let step = if back { -1 } else { 1 };
            *place = if !found { 0 } else { (*place - 1 + step).rem_euclid((*count).max(1)) + 1 };
            (*place, if found { (*count).max(1) } else { 0 })
        });
        if let Some((place, count)) = told {
            tell(id, Event::Found { place, count });
        }
    });
    // SAFETY: called on the main thread.
    let how = unsafe {
        let how = WKFindConfiguration::new(main);
        how.setBackwards(back);
        how.setWraps(true);
        how
    };
    let search = {
        let (view, words): (Retained<WKWebView>, _) = (objc2::Message::retain(view), ns(&words));
        move || {
            // SAFETY: called on the main thread, as the page answers there.
            unsafe { view.findString_withConfiguration_completionHandler(&words, Some(&how), &done) }
        }
    };
    if new != Some(true) {
        return search();
    }
    let quoted: String = words.chars().map(|sign| format!("\\u{{{:x}}}", u32::from(sign))).collect();
    let count =
        format!("return String(document.body.innerText.toLowerCase().split('{quoted}'.toLowerCase()).length - 1)");
    run(id, &count, move |count| {
        with(id, |page| page.searched.2 = count.ok().and_then(|count| count.parse().ok()).unwrap_or(0));
        search();
    });
}

/// Pictures for the zoom are not needed: a Mac makes the page larger with the window at once.
pub fn look(window: Window, area: Area) -> Option<(Area, Vec<u8>)> {
    if stand_in::pretends() { stand_in::look(window, area) } else { None }
}

pub(crate) fn area_of(id: PageId) -> Option<Area> {
    if stand_in::pretends() { stand_in::area_of(id) } else { with(id, |page| page.place.area) }
}

/// The holes without what an earlier one covers already, as two over each other would close again.
fn apart(holes: &[Hole]) -> Vec<Hole> {
    let mut out: Vec<Hole> = Vec::new();
    for hole in holes {
        let mut parts = vec![*hole];
        for known in &out {
            let cut = known.area;
            parts = parts
                .into_iter()
                .flat_map(|part| {
                    let it = part.area;
                    let (left, right) = (it.x.max(cut.x), it.right().min(cut.right()));
                    let (top, bottom) = (it.y.max(cut.y), it.bottom().min(cut.bottom()));
                    if left >= right || top >= bottom {
                        return vec![part];
                    }
                    let area =
                        |x: i32, y: i32, right: i32, bottom: i32| Area { x, y, width: right - x, height: bottom - y };
                    let rest = [
                        area(it.x, it.y, it.right(), top),
                        area(it.x, bottom, it.right(), it.bottom()),
                        area(it.x, top, left, bottom),
                        area(right, top, it.right(), bottom),
                    ];
                    let rest = rest.into_iter().filter(|area| area.width > 0 && area.height > 0);
                    rest.map(|area| Hole { area, radius: 0 }).collect()
                })
                .collect();
        }
        out.extend(parts);
    }
    out
}

pub fn place(id: PageId, window: Window, place: Place) {
    if stand_in::pretends() {
        return stand_in::place(id, window, place);
    }
    let known = with(id, |page| {
        let same = page.window == window && page.place == place;
        let before = (page.window, std::mem::replace(&mut page.place, place.clone()));
        page.window = window;
        (!same).then(|| (page.live.frame.clone(), page.live.view.clone(), page.state.zoom, before))
    });
    let Some((frame, view, zoom, (old_window, before))) = known.flatten() else { return };
    let Some(below) = canvas(window) else { return };
    if old_window != window {
        frame.removeFromSuperview();
        below.addSubview(&frame);
    }
    if !place.shown && host(|host| host.keyboard) == Some(id) {
        take_keyboard(window);
    }
    let dots = below.window().map_or(1.0, |window| window.backingScaleFactor());
    let points = |value: i32| f64::from(value) / dots;
    let Area { x, y, width, height } = place.area;
    if width > 0 && height > 0 && (place.area != before.area || old_window != window) {
        let top = if below.isFlipped() { points(y) } else { below.bounds().size.height - points(y + height) };
        frame.setFrame(CGRect::new(CGPoint::new(points(x), top), CGSize::new(points(width), points(height))));
    }
    if place.grown != before.grown && place.grown > 0 {
        // SAFETY: called on the main thread.
        unsafe { view.setPageZoom(zoom * f64::from(place.grown) / 1000.0) };
    }
    frame.setHidden(!place.shown);
    frame.setAlphaValue(if place.covered { 0.0 } else { 1.0 });
    frame.ivars().covered.set(place.covered);
    if place.holes == before.holes && place.area == before.area {
        return;
    }
    let holes: Vec<(CGRect, f64)> = apart(&place.holes)
        .iter()
        .map(|Hole { area, radius }| {
            let corner = CGPoint::new(points(area.x - x), points(area.y - y));
            (CGRect::new(corner, CGSize::new(points(area.width), points(area.height))), points(*radius))
        })
        .collect();
    let Some(layer) = frame.layer() else { return };
    // SAFETY: the paths and the layers are there, and the measures of a corner are never more than half of its side.
    unsafe {
        if holes.is_empty() {
            layer.setMask(None);
        } else {
            let path = CGMutablePath::new();
            CGMutablePath::add_rect(Some(&path), std::ptr::null(), frame.bounds());
            for (hole, radius) in &holes {
                let radius = radius.min(hole.size.width / 2.0).min(hole.size.height / 2.0);
                CGMutablePath::add_rounded_rect(Some(&path), std::ptr::null(), *hole, radius, radius);
            }
            let mask = CAShapeLayer::new();
            mask.setFrame(frame.bounds());
            mask.setFillRule(kCAFillRuleEvenOdd);
            mask.setPath(Some(&path));
            layer.setMask(Some(&mask));
        }
    }
    *frame.ivars().holes.borrow_mut() = holes.into_iter().map(|(hole, _)| hole).collect();
}

pub fn close(id: PageId) {
    if stand_in::pretends() {
        return stand_in::close(id);
    }
    let Some(page) = host(|host| host.pages.remove(&id)) else { return };
    if host(|host| host.keyboard) == Some(id) {
        host(|host| host.keyboard = None);
        if let Some(view) = canvas(page.window)
            && let Some(window) = view.window()
        {
            window.makeFirstResponder(Some(&view));
        }
    }
    let Live { view, frame, listener } = page.live;
    // SAFETY: called on the main thread, and the listener watches these since the view was made.
    unsafe {
        for (_, (_, answer)) in page.downloads {
            answer.call((std::ptr::null_mut(),));
        }
        for (_, decide) in page.permissions {
            decide.call((WKPermissionDecision::Deny,));
        }
        for name in WATCHED {
            view.removeObserver_forKeyPath(&listener, &ns(name));
        }
        if page.own.is_some() {
            view.configuration().userContentController().removeScriptMessageHandlerForName(&ns(TALK));
        }
        view.stopLoading();
        view.setNavigationDelegate(None);
        view.setUIDelegate(None);
    }
    frame.removeFromSuperview();
    host(|host| {
        if host.pages.is_empty() {
            host.private = None;
        }
    });
    crate::wire::news(id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holes_never_lie_over_each_other() {
        let hole = |x, y, width, height| Hole { area: Area { x, y, width, height }, radius: 4 };
        let holes = [hole(0, 0, 10, 10), hole(5, 5, 10, 10), hole(40, 0, 5, 5)];
        let apart = apart(&holes);
        for y in 0..20 {
            for x in 0..50 {
                let within = |hole: &&Hole| hole.area.holds(&Area { x, y, width: 1, height: 1 });
                let (before, now) = (holes.iter().filter(within).count(), apart.iter().filter(within).count());
                assert_eq!(now, before.min(1), "{x} {y}");
            }
        }
    }

    #[test]
    fn no_page_gets_to_the_servers_of_the_app() {
        let closed = [rules::Closed::here(14073)];
        let rule = |end: &str| {
            format!(r#"{{"trigger":{{"url-filter":"^[a-z]+://[^/]*:14073{end}"}},"action":{{"type":"block"}}}}"#)
        };
        assert_eq!(blocked(&closed), format!("[{},{}]", rule("/"), rule("$")));
    }

    #[test]
    fn a_picture_comes_out_of_its_text() {
        assert_eq!(from_base64("aGVsbG8=").as_deref(), Some(b"hello".as_slice()));
        assert_eq!(from_base64("a!"), None);
    }
}
