use crate::{AUTH_HANDLE, ViewLocation, connection, fleet_view};
use objc2::{ClassType, DeclaredClass, declare_class, msg_send_id, mutability, rc::Retained, sel};
use objc2_app_kit::{
    NSApplication, NSImage, NSMenu, NSMenuItem, NSPasteboard, NSPasteboardTypeString, NSStatusBar,
    NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{MainThreadMarker, NSData, NSObject, NSProcessInfo, NSSize, NSString};
use std::cell::RefCell;

const OPEN: isize = 1;
const COPY_ENDPOINT: isize = 2;
const SHOW_QR: isize = 3;
const QUIT: isize = 4;

declare_class!(
    struct StatusTarget;
    unsafe impl ClassType for StatusTarget {
        type Super = NSObject;
        type Mutability = mutability::MainThreadOnly;
        const NAME: &'static str = "BealeDesktopStatusTarget";
    }
    impl DeclaredClass for StatusTarget { type Ivars = (); }
    unsafe impl StatusTarget {
        #[method(bealeStatusAction:)]
        fn perform(&self, sender: &NSMenuItem) {
            match unsafe { sender.tag() } {
                OPEN => {
                    if let Some(handle) = AUTH_HANDLE.get() { handle.open(); }
                }
                COPY_ENDPOINT => {
                    if let Ok(addr) = connection::configured_addr() {
                        let pasteboard = unsafe { NSPasteboard::generalPasteboard() };
                        unsafe {
                            pasteboard.clearContents();
                            pasteboard.setString_forType(
                                &NSString::from_str(&format!("http://{addr}")),
                                NSPasteboardTypeString,
                            );
                        }
                    }
                }
                SHOW_QR => {
                    if let Some(handle) = AUTH_HANDLE.get() {
                        handle.open();
                        handle.update(|state, _| {
                            state.navigate_to(ViewLocation::Fleet(
                                fleet_view::FleetSection::AppServers,
                                fleet_view::FleetTab::All,
                            ));
                            fleet_view::start_qr(state);
                        });
                    }
                }
                QUIT => {
                    if let Some(handle) = AUTH_HANDLE.get() { handle.quit(); }
                }
                _ => {}
            }
        }
    }
);

struct Status {
    _item: Retained<NSStatusItem>,
    _target: Retained<StatusTarget>,
}

thread_local! {
    static STATUS: RefCell<Option<Status>> = const { RefCell::new(None) };
}

pub(crate) fn set_process_name() {
    // A source launch has no bundle name for AppKit to pick up.
    unsafe {
        NSProcessInfo::processInfo().setProcessName(&NSString::from_str("Beale"));
    }
}

pub(crate) fn install() {
    STATUS.with(|status| {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        // The first unbundled Cargo launch can show macOS's generic executable tile.
        // Apply the image after Rune has created the native window as well as at startup.
        if let Some(dock_image) = NSImage::initWithData(
            NSImage::alloc(),
            &NSData::with_bytes(include_bytes!("../assets/app-icon.png")),
        ) {
            unsafe {
                NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&dock_image));
            }
        } else {
            beale_host_log::error!("Beale Dock icon could not be loaded");
        }
        if status.borrow().is_some() {
            return;
        }
        let Some(image) = NSImage::initWithData(
            NSImage::alloc(),
            &NSData::with_bytes(include_bytes!("../assets/menu-bar-icon.png")),
        ) else {
            beale_host_log::error!("Beale menu bar icon could not be loaded");
            return;
        };
        unsafe {
            image.setSize(NSSize {
                width: 18.0,
                height: 18.0,
            });
            image.setTemplate(true);
        }

        let bar = unsafe { NSStatusBar::systemStatusBar() };
        let item = unsafe { bar.statusItemWithLength(NSVariableStatusItemLength) };
        let target: Retained<StatusTarget> =
            unsafe { msg_send_id![super(mtm.alloc().set_ivars(())), init] };
        let menu = NSMenu::new(mtm);
        let endpoint = connection::configured_addr()
            .map(|addr| format!("Beale App Server — http://{addr}"))
            .unwrap_or_else(|_| "Beale App Server — address unavailable".to_owned());
        let heading = menu_item(mtm, &endpoint, None, &target);
        unsafe {
            heading.setEnabled(false);
        }
        menu.addItem(&heading);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        for (title, action) in [
            ("Open Beale", OPEN),
            ("Copy Endpoint URL", COPY_ENDPOINT),
            ("Show Authenticator QR Code", SHOW_QR),
        ] {
            menu.addItem(&menu_item(mtm, title, Some(action), &target));
        }
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&menu_item(mtm, "Quit Beale", Some(QUIT), &target));
        unsafe {
            if let Some(button) = item.button(mtm) {
                button.setImage(Some(&image));
                button.setToolTip(Some(&NSString::from_str("Beale")));
            }
            item.setMenu(Some(&menu));
        }
        *status.borrow_mut() = Some(Status {
            _item: item,
            _target: target,
        });
    });
}

fn menu_item(
    mtm: MainThreadMarker,
    title: &str,
    action: Option<isize>,
    target: &StatusTarget,
) -> Retained<NSMenuItem> {
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            mtm.alloc(),
            &NSString::from_str(title),
            action.map(|_| sel!(bealeStatusAction:)),
            &NSString::from_str(""),
        )
    };
    if let Some(action) = action {
        unsafe {
            item.setTarget(Some(target));
            item.setTag(action);
        }
    }
    item
}
