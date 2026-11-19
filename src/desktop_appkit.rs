//! Shell slice: the AppKit side of the shell (macOS, not in tests).
//!
//! - The menu bar is built from `menu::Menu` with NSMenu and NSMenuItem.
//!   Items that run commands target one small object whose action only
//!   puts the item's tag on the app's queue (`deliver`).
//! - Links (`kAEGetURL`) and documents (`kAEOpenDocuments`) arrive as Apple
//!   Events through NSAppleEventManager; the handlers only read the event's
//!   text or file URLs and queue them.
//!
//! Nothing here reads or changes the app's state. NSAppleEventManager and
//! the item modifier mask are reached with `msg_send!`, as their typed
//! bindings are in objc2 features this build does not compile.
use super::menu::{self, Action, Menu};
use super::{deliver, Event};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject, Sel};
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem, NSWorkspace};
use objc2_foundation::{NSAppleEventDescriptor, NSString, NSURL};
use std::cell::RefCell;
use std::path::PathBuf;

const fn code(b: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*b)
}
const INTERNET_EVENT_CLASS: u32 = code(b"GURL");
const GET_URL: u32 = code(b"GURL");
const CORE_EVENT_CLASS: u32 = code(b"aevt");
const OPEN_DOCUMENTS: u32 = code(b"odoc");
const DIRECT_OBJECT: u32 = code(b"----");
/// `NSEventTypeKeyDown`.
const KEY_DOWN: usize = 10;
/// Files taken from one open-documents event, at most.
const MAX_FILES: isize = 16;

define_class!(
    // SAFETY: NSObject has no subclassing requirements; no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NoteLabShellTarget"]
    struct Target;

    impl Target {
        #[unsafe(method(noteLabMenuAction:))]
        fn menu_action(&self, sender: Option<&NSMenuItem>) {
            if let Some(tag) = sender.and_then(|s| usize::try_from(s.tag()).ok()) {
                deliver(Event::Menu(tag));
            }
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: Option<&NSMenuItem>) -> Bool {
            Bool::new(item_enabled(item))
        }

        #[unsafe(method(handleGetURLEvent:withReplyEvent:))]
        fn get_url(
            &self,
            event: Option<&NSAppleEventDescriptor>,
            _reply: Option<&NSAppleEventDescriptor>,
        ) {
            let Some(event) = event else {
                return;
            };
            // SAFETY: paramDescriptorForKeyword: takes an AEKeyword (UInt32)
            // and returns a descriptor or nil.
            let direct: Option<Retained<NSAppleEventDescriptor>> =
                unsafe { msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT] };
            let Some(text) = direct.and_then(|d| d.stringValue()) else {
                return;
            };
            let text = text.to_string();
            if text.len() > crate::uri::MAX_URI_BYTES {
                return;
            }
            let background = MainThreadMarker::new()
                .is_none_or(|mtm| !NSApplication::sharedApplication(mtm).isActive());
            deliver(Event::Uri { text, background });
        }

        #[unsafe(method(handleOpenDocumentsEvent:withReplyEvent:))]
        fn open_documents(
            &self,
            event: Option<&NSAppleEventDescriptor>,
            _reply: Option<&NSAppleEventDescriptor>,
        ) {
            let Some(event) = event else {
                return;
            };
            // SAFETY: as above.
            let direct: Option<Retained<NSAppleEventDescriptor>> =
                unsafe { msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT] };
            let Some(list) = direct else {
                return;
            };
            let count = list.numberOfItems().clamp(0, MAX_FILES);
            for i in 1..=count {
                let path = list
                    .descriptorAtIndex(i)
                    .and_then(|d| d.fileURLValue())
                    .and_then(|url| url.path())
                    .map(|p| PathBuf::from(p.to_string()));
                if let Some(path) = path {
                    deliver(Event::OpenFile(path));
                }
            }
        }
    }
);

thread_local! {
    static TARGET: RefCell<Option<Retained<Target>>> = const { RefCell::new(None) };
    /// Whether each menu item (by tag) can run now.
    static ENABLED: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
    /// The menu bar last built, to rebuild only when it changes.
    static BUILT: RefCell<Option<Vec<Menu>>> = const { RefCell::new(None) };
}

/// Whether a menu item of ours can run now. While AppKit matches a typed
/// key equivalent, decline: the key then reaches the window, where Note
/// Lab's own key handling (custom shortcuts included) runs the command.
fn item_enabled(item: Option<&NSMenuItem>) -> bool {
    if matching_key() {
        return false;
    }
    let Some(tag) = item.and_then(|i| usize::try_from(i.tag()).ok()) else {
        return false;
    };
    ENABLED.with(|e| e.borrow().get(tag).copied().unwrap_or(false))
}

fn target(mtm: MainThreadMarker) -> Retained<Target> {
    TARGET.with(|t| {
        t.borrow_mut()
            .get_or_insert_with(|| {
                let this = Target::alloc(mtm).set_ivars(());
                // SAFETY: NSObject's init on a fresh allocation.
                unsafe { msg_send![super(this), init] }
            })
            .clone()
    })
}

/// Whether AppKit is matching a typed key against menu key equivalents.
fn matching_key() -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: currentEvent returns the event being handled, or nil; `type`
    // returns its NSEventType (an NSUInteger).
    unsafe {
        let event: *mut AnyObject = msg_send![&*app, currentEvent];
        if event.is_null() {
            return false;
        }
        let kind: usize = msg_send![event, type];
        kind == KEY_DOWN
    }
}

/// Listen for `notelab://` links and documents to open. Safe to call more
/// than once (the second call replaces AppKit's own document handler).
pub(in crate::desktop) fn install_handlers() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(class) = AnyClass::get(c"NSAppleEventManager") else {
        return;
    };
    let handler = target(mtm);
    // SAFETY: sharedAppleEventManager returns the shared manager;
    // setEventHandler:andSelector:forEventClass:andEventID: takes an object,
    // a selector and two FourCharCodes. The handler object is kept alive
    // for the process in TARGET.
    unsafe {
        let manager: *mut AnyObject = msg_send![class, sharedAppleEventManager];
        if manager.is_null() {
            return;
        }
        let _: () = msg_send![
            manager,
            setEventHandler: &*handler,
            andSelector: sel!(handleGetURLEvent:withReplyEvent:),
            forEventClass: INTERNET_EVENT_CLASS,
            andEventID: GET_URL
        ];
        let _: () = msg_send![
            manager,
            setEventHandler: &*handler,
            andSelector: sel!(handleOpenDocumentsEvent:withReplyEvent:),
            forEventClass: CORE_EVENT_CLASS,
            andEventID: OPEN_DOCUMENTS
        ];
    }
}

fn standard(selector: &str) -> Option<Sel> {
    Some(match selector {
        "orderFrontStandardAboutPanel:" => sel!(orderFrontStandardAboutPanel:),
        "hide:" => sel!(hide:),
        "performClose:" => sel!(performClose:),
        "performMiniaturize:" => sel!(performMiniaturize:),
        _ => return None,
    })
}

fn fill(
    mtm: MainThreadMarker,
    menu: &NSMenu,
    items: &[menu::Item],
    handler: &Target,
    enabled: &mut Vec<bool>,
) {
    for item in items {
        if item.action.is_none() && item.submenu.is_empty() {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
            continue;
        }
        let title = NSString::from_str(&item.title);
        let (key, mask) = item
            .chord
            .as_ref()
            .and_then(menu::key_equivalent)
            .unwrap_or_default();
        let selector = match &item.action {
            Some(Action::Standard(s)) => standard(s),
            Some(_) => Some(sel!(noteLabMenuAction:)),
            None => None,
        };
        // SAFETY: the selector is a real action selector or none.
        let ns_item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &title,
                selector,
                &NSString::from_str(&key),
            )
        };
        if !key.is_empty() {
            // SAFETY: setKeyEquivalentModifierMask: takes NSEventModifierFlags
            // (an NSUInteger).
            let _: () = unsafe { msg_send![&*ns_item, setKeyEquivalentModifierMask: mask] };
        }
        match &item.action {
            Some(Action::Standard(_)) | None => {
                if !item.enabled {
                    ns_item.setEnabled(false);
                }
            }
            Some(_) => {
                ns_item.setTag(enabled.len() as isize);
                enabled.push(item.enabled);
                // SAFETY: the target is kept alive for the process (TARGET).
                unsafe { ns_item.setTarget(Some(handler)) };
            }
        }
        if !item.submenu.is_empty() {
            let sub = NSMenu::initWithTitle(NSMenu::alloc(mtm), &title);
            fill(mtm, &sub, &item.submenu, handler, enabled);
            ns_item.setSubmenu(Some(&sub));
        }
        menu.addItem(&ns_item);
    }
}

/// Show this menu bar: rebuilt when its titles, shortcuts or items change,
/// otherwise only the availability AppKit asks about is updated.
pub(in crate::desktop) fn apply_menu(menus: &[Menu]) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let shape: Vec<Menu> = menus
        .iter()
        .map(|m| Menu {
            title: m.title,
            items: m.items.iter().map(without_state).collect(),
        })
        .collect();
    if BUILT.with(|b| b.borrow().as_ref() == Some(&shape)) {
        let mut enabled = Vec::new();
        for m in menus {
            collect_enabled(&m.items, &mut enabled);
        }
        ENABLED.with(|e| *e.borrow_mut() = enabled);
        return;
    }
    let handler = target(mtm);
    let app = NSApplication::sharedApplication(mtm);
    let bar = NSMenu::new(mtm);
    let mut enabled = Vec::new();
    for m in menus {
        let top = NSMenuItem::new(mtm);
        let sub = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(m.title));
        fill(mtm, &sub, &m.items, &handler, &mut enabled);
        top.setSubmenu(Some(&sub));
        bar.addItem(&top);
        match m.title {
            "Window" => app.setWindowsMenu(Some(&sub)),
            "Help" => app.setHelpMenu(Some(&sub)),
            _ => {}
        }
    }
    app.setMainMenu(Some(&bar));
    ENABLED.with(|e| *e.borrow_mut() = enabled);
    BUILT.with(|b| *b.borrow_mut() = Some(shape));
}

/// An item without its availability (which changes without a rebuild).
fn without_state(item: &menu::Item) -> menu::Item {
    menu::Item {
        enabled: matches!(item.action, Some(Action::Standard(_)) | None) && item.enabled,
        submenu: item.submenu.iter().map(without_state).collect(),
        ..item.clone()
    }
}

fn collect_enabled(items: &[menu::Item], out: &mut Vec<bool>) {
    for item in items {
        if matches!(item.action, Some(Action::Standard(_)) | None) {
            collect_enabled(&item.submenu, out);
            continue;
        }
        out.push(item.enabled);
        collect_enabled(&item.submenu, out);
    }
}

/// Open a callback link with the system (the caller checked its scheme).
pub(in crate::desktop) fn open_link(url: &str) -> bool {
    let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) else {
        return false;
    };
    NSWorkspace::sharedWorkspace().openURL(&url)
}
