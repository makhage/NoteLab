//! Adapt the standard app menu to the editor's cancellable window-close flow.
use objc2::{sel, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSMenu};

pub(super) fn guard_menu_quit() {
    let Some(main_thread) = MainThreadMarker::new() else {
        return;
    };
    if let Some(menu) = NSApplication::sharedApplication(main_thread).mainMenu() {
        route_quit_to_window(&menu);
    }
}

fn route_quit_to_window(menu: &NSMenu) {
    for item in menu.itemArray() {
        if item.action() == Some(sel!(terminate:)) {
            // SAFETY: Both actions take one optional Objective-C sender. A nil
            // target uses Cocoa's responder chain, where NSWindow implements
            // performClose:. Winit delivers that close request to egui, allowing
            // the editor to cancel it until writing is saved or kept as drafts.
            unsafe {
                item.setTarget(None);
                item.setAction(Some(sel!(performClose:)));
            }
        }
        if let Some(submenu) = item.submenu() {
            route_quit_to_window(&submenu);
        }
    }
}
