//! What a Mac shows outside the windows: the menus at the top of the screen, an item in the menu bar, the number on
//! the Dock icon, and notifications. It is here because that needs `unsafe`. All but a click on a notification belongs
//! to the main thread; on another one, as in tests, nothing is shown.

use crate::notices::{Choice, Clicked, Notice};
use crate::tray::{self, Action};
use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSCellImagePosition, NSEventModifierFlags, NSImage, NSMenu, NSMenuDelegate, NSMenuItem, NSStatusBar,
    NSStatusItem,
};
use objc2_foundation::{NSArray, NSBundle, NSSet, NSString, ns_string};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification, UNNotificationAction,
    UNNotificationActionOptions, UNNotificationCategory, UNNotificationCategoryOptions,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The keys of a line as a Mac writes them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    pub key: String,
    pub command: bool,
    pub control: bool,
    pub shift: bool,
    pub option: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// Says `id` when it is chosen.
    Own {
        id: String,
        name: String,
        keys: Option<Keys>,
    },
    /// What macOS does itself with the window in front.
    Minimize,
    Zoom,
    Rule,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    pub name: String,
    pub lines: Vec<Line>,
}

/// What the item in the menu bar offers.
const OPEN: isize = -1;
const QUIT: isize = -2;

#[derive(Default)]
struct Shown {
    target: Option<Retained<Target>>,
    /// What the lines say, by their tag.
    ids: Vec<String>,
    chosen: Vec<String>,
    wake: Option<Rc<dyn Fn()>>,
    /// How many of the menus are ours.
    menus: usize,
    settings: Option<Retained<NSMenuItem>>,
    status: Option<Retained<NSStatusItem>>,
    waiting: usize,
}

thread_local! {
    static SHOWN: RefCell<Shown> = RefCell::default();
}

define_class!(
    // SAFETY: NSObject has no demands on what is made from it, and this has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SlopFactoryMenuTarget"]
    struct Target;

    // SAFETY: nothing has to be done for these.
    unsafe impl NSObjectProtocol for Target {}
    unsafe impl NSMenuDelegate for Target {}

    impl Target {
        #[unsafe(method(choose:))]
        fn choose(&self, item: &NSMenuItem) {
            match item.tag() {
                OPEN => tray::trigger(Action::Open),
                QUIT => tray::trigger(Action::Quit),
                tag => {
                    let wake = SHOWN.with_borrow_mut(|shown| {
                        let id = shown.ids.get(usize::try_from(tag).ok()?)?.clone();
                        shown.chosen.push(id);
                        shown.wake.clone()
                    });
                    if let Some(wake) = wake {
                        wake();
                    }
                }
            }
        }

        /// The menus only show the keys. The app knows itself when they count, as they are not for a terminal.
        #[unsafe(method(menuHasKeyEquivalent:forEvent:target:action:))]
        fn has_key(&self, _: &NSMenu, _: &AnyObject, _: *mut *mut AnyObject, _: *mut *const std::ffi::c_void) -> Bool {
            Bool::NO
        }
    }
);

impl Target {
    fn shared(main: MainThreadMarker) -> Retained<Self> {
        let known = SHOWN.with_borrow(|shown| shown.target.clone());
        known.unwrap_or_else(|| {
            // SAFETY: `init` of NSObject takes nothing and gives the object back.
            let made: Retained<Self> = unsafe { msg_send![Self::alloc(main), init] };
            SHOWN.with_borrow_mut(|shown| shown.target = Some(made.clone()));
            made
        })
    }
}

fn line(main: MainThreadMarker, name: &str, tag: isize, keys: Option<&Keys>) -> Retained<NSMenuItem> {
    let key = NSString::from_str(keys.map_or("", |keys| &keys.key));
    let target = Target::shared(main);
    // SAFETY: the target has `choose:`, takes a menu item there, and lives as long as the program.
    let item = unsafe {
        let item = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(main),
            &NSString::from_str(name),
            Some(sel!(choose:)),
            &key,
        );
        item.setTarget(Some(&target));
        item
    };
    if let Some(keys) = keys {
        let held = [
            (keys.command, NSEventModifierFlags::Command),
            (keys.control, NSEventModifierFlags::Control),
            (keys.shift, NSEventModifierFlags::Shift),
            (keys.option, NSEventModifierFlags::Option),
        ];
        let held = held.into_iter().filter(|(held, _)| *held);
        item.setKeyEquivalentModifierMask(held.fold(NSEventModifierFlags::empty(), |all, (_, one)| all | one));
    }
    item.setTag(tag);
    item
}

/// A line for what macOS does itself. It finds the window in front without a target.
fn native(main: MainThreadMarker, name: &str, action: objc2::runtime::Sel, key: &str) -> Retained<NSMenuItem> {
    // SAFETY: both actions are those of a window, which takes them from any sender.
    unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(main),
            &NSString::from_str(name),
            Some(action),
            &NSString::from_str(key),
        )
    }
}

/// Puts these menus beside that of the program, in place of those from before. `settings` goes into the first one.
pub fn show_menus(menus: &[Menu], settings: &Line, wake: impl Fn() + 'static) {
    let Some(main) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(main);
    let Some(bar) = app.mainMenu() else { return };
    let (old, last) = SHOWN.with_borrow_mut(|shown| {
        shown.ids.clear();
        shown.wake = Some(Rc::new(wake));
        (std::mem::replace(&mut shown.menus, menus.len()), shown.settings.take())
    });
    for _ in 0..old {
        bar.removeItemAtIndex(1);
    }
    let own = |id: &str, name: &str, keys: Option<&Keys>| {
        let tag = SHOWN.with_borrow_mut(|shown| {
            shown.ids.push(id.to_owned());
            shown.ids.len() as isize - 1
        });
        line(main, name, tag, keys)
    };
    if let Some(first) = bar.itemAtIndex(0).and_then(|item| item.submenu()) {
        if let Some(last) = last {
            first.removeItem(&last);
        }
        if let Line::Own { id, name, keys } = settings {
            let item = own(id, name, keys.as_ref());
            first.insertItem_atIndex(&item, 1.min(first.numberOfItems()));
            SHOWN.with_borrow_mut(|shown| shown.settings = Some(item));
        }
    }
    let target = Target::shared(main);
    for (place, menu) in menus.iter().enumerate() {
        let made = NSMenu::initWithTitle(NSMenu::alloc(main), &NSString::from_str(&menu.name));
        for one in &menu.lines {
            let item = match one {
                Line::Own { id, name, keys } => own(id, name, keys.as_ref()),
                Line::Minimize => native(main, "Minimize", sel!(performMiniaturize:), "m"),
                Line::Zoom => native(main, "Zoom", sel!(performZoom:), ""),
                Line::Rule => NSMenuItem::separatorItem(main),
            };
            made.addItem(&item);
        }
        let holder = NSMenuItem::new(main);
        holder.setSubmenu(Some(&made));
        bar.insertItem_atIndex(&holder, place as isize + 1);
        match menu.name.as_str() {
            // macOS adds the open windows here, and has Minimize with its key.
            "Window" => app.setWindowsMenu(Some(&made)),
            "Help" => {
                app.setHelpMenu(Some(&made));
                made.setDelegate(Some(ProtocolObject::from_ref(&*target)));
            }
            _ => made.setDelegate(Some(ProtocolObject::from_ref(&*target))),
        }
    }
}

/// What was chosen in the menus since the last time.
pub fn chosen() -> Vec<String> {
    SHOWN.with_borrow_mut(|shown| std::mem::take(&mut shown.chosen))
}

/// How many agents wait for an answer: on the Dock icon and in the menu bar.
pub fn show_waiting(count: usize) {
    let Some(main) = MainThreadMarker::new() else { return };
    let status = SHOWN.with_borrow_mut(|shown| {
        let changed = std::mem::replace(&mut shown.waiting, count) != count;
        changed.then(|| shown.status.clone())
    });
    let Some(status) = status else { return };
    let words = NSString::from_str(&count.to_string());
    NSApplication::sharedApplication(main).dockTile().setBadgeLabel((count > 0).then_some(&*words));
    if let Some(button) = status.and_then(|item| item.button(main)) {
        button.setTitle(if count > 0 { &words } else { ns_string!("") });
    }
}

pub fn show_status(title: &str) {
    let Some(main) = MainThreadMarker::new() else { return };
    clear_status();
    let item = NSStatusBar::systemStatusBar().statusItemWithLength(-1.0);
    if let Some(button) = item.button(main) {
        let words = NSString::from_str(title);
        let picture =
            NSImage::imageWithSystemSymbolName_accessibilityDescription(ns_string!("tray.fill"), Some(&words));
        if let Some(picture) = &picture {
            picture.setTemplate(true);
        }
        button.setImage(picture.as_deref());
        button.setImagePosition(NSCellImagePosition::ImageLeading);
    }
    let menu = NSMenu::new(main);
    menu.addItem(&line(main, &format!("Open {title}"), OPEN, None));
    menu.addItem(&NSMenuItem::separatorItem(main));
    menu.addItem(&line(main, "Quit", QUIT, None));
    item.setMenu(Some(&menu));
    SHOWN.with_borrow_mut(|shown| shown.status = Some(item));
}

pub fn clear_status() {
    if let Some(item) = SHOWN.with_borrow_mut(|shown| shown.status.take()) {
        NSStatusBar::systemStatusBar().removeStatusItem(&item);
    }
}

// --- Notifications ---

/// Notifications with the buttons Allow and No.
const ASKS: &str = "asks";
const ALLOW: &str = "allow";
const NO: &str = "no";

static CLICKED: Mutex<Option<HashMap<String, Clicked>>> = Mutex::new(None);

fn clicked() -> MutexGuard<'static, Option<HashMap<String, Clicked>>> {
    CLICKED.lock().unwrap_or_else(PoisonError::into_inner)
}

define_class!(
    // SAFETY: NSObject has no demands on what is made from it, and this has no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "SlopFactoryNoticeDelegate"]
    struct Listener;

    // SAFETY: nothing has to be done for it.
    unsafe impl NSObjectProtocol for Listener {}

    // SAFETY: the methods have the form that the protocol gives them, and always call what they were given.
    unsafe impl UNUserNotificationCenterDelegate for Listener {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn shows(
            &self,
            _: &UNUserNotificationCenter,
            _: &UNNotification,
            done: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            done.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn was_clicked(
            &self,
            _: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            done: &DynBlock<dyn Fn()>,
        ) {
            let key = response.notification().request().identifier().to_string();
            let choice = match response.actionIdentifier().to_string().as_str() {
                ALLOW => Choice::Allow,
                NO => Choice::No,
                _ => Choice::Open,
            };
            // Not called while the list is held, as it may show or hide others.
            let known = clicked().as_ref().and_then(|all| all.get(&key).cloned());
            if let Some(known) = known {
                known.lock().unwrap_or_else(PoisonError::into_inner)(choice);
            }
            done.call(());
        }
    }
);

/// Only a program in an app bundle may have notifications. macOS ends any other that asks for them.
fn center() -> Option<Retained<UNUserNotificationCenter>> {
    MainThreadMarker::new()?;
    NSBundle::mainBundle().bundleIdentifier()?;
    Some(UNUserNotificationCenter::currentNotificationCenter())
}

/// Sets up what is needed once. macOS then asks the person whether the app may show notifications.
fn prepare(center: &UNUserNotificationCenter) {
    if clicked().is_some() {
        return;
    }
    *clicked() = Some(HashMap::new());
    // SAFETY: `init` of NSObject takes nothing and gives the object back.
    let listener: Retained<Listener> = unsafe { msg_send![Listener::alloc(), init] };
    center.setDelegate(Some(ProtocolObject::from_ref(&*listener)));
    // The center does not keep it, and it is needed until the program ends.
    std::mem::forget(listener);
    let action = |id, name: &str, options| {
        UNNotificationAction::actionWithIdentifier_title_options(ns(id).as_ref(), ns(name).as_ref(), options)
    };
    let actions = NSArray::from_retained_slice(&[
        // Not from a locked screen.
        action(ALLOW, "Allow", UNNotificationActionOptions::AuthenticationRequired),
        action(NO, "No", UNNotificationActionOptions::empty()),
    ]);
    let category = UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
        &ns(ASKS),
        &actions,
        &NSArray::new(),
        UNNotificationCategoryOptions::empty(),
    );
    center.setNotificationCategories(&NSSet::from_retained_slice(&[category]));
    let answered = RcBlock::new(|_: Bool, _| {});
    center.requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert, &answered);
}

fn ns(text: &str) -> Retained<NSString> {
    NSString::from_str(text)
}

pub fn show_notice(notice: &Notice, on_click: Clicked) {
    let Some(center) = center() else { return };
    prepare(&center);
    if let Some(all) = clicked().as_mut() {
        all.insert(notice.key.to_owned(), on_click);
    }
    let content = UNMutableNotificationContent::new();
    content.setTitle(&ns(notice.title));
    content.setSubtitle(&ns(notice.from));
    content.setBody(&ns(notice.text));
    if notice.asks {
        content.setCategoryIdentifier(&ns(ASKS));
    }
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&ns(notice.key), &content, None);
    center.addNotificationRequest_withCompletionHandler(&request, None);
}

pub fn hide_notice(key: &str) {
    if clicked().as_mut().and_then(|all| all.remove(key)).is_none() {
        return;
    }
    if let Some(center) = center() {
        center.removeDeliveredNotificationsWithIdentifiers(&NSArray::from_retained_slice(&[ns(key)]));
    }
}
