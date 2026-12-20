use std::{
    cell::{Cell, RefCell},
    ptr,
};

use objc2::{
    define_class, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject},
    sel, DefinedClass, MainThreadOnly,
};
use objc2_app_kit::{
    NSControlStateValueOff, NSControlStateValueOn, NSMenu, NSMenuItem, NSModalResponseOK,
    NSOpenPanel, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{MainThreadMarker, NSObject, NSString, NSURL};

use crate::{paths::pet_dirs, Event};

#[link(name = "ServiceManagement", kind = "framework")]
extern "C" {}

const LOGIN_STATUS_ENABLED: isize = 1;

fn main_app_service() -> Option<Retained<AnyObject>> {
    let class = AnyClass::get(c"SMAppService")?;
    unsafe { msg_send![class, mainAppService] }
}

fn login_enabled() -> bool {
    let Some(service) = main_app_service() else {
        return false;
    };
    let status: isize = unsafe { msg_send![&service, status] };
    status == LOGIN_STATUS_ENABLED
}

fn set_login_enabled(enable: bool) -> Result<(), String> {
    let service = main_app_service().ok_or_else(|| "SMAppService unavailable".to_owned())?;
    let mut error: *mut AnyObject = ptr::null_mut();
    let ok: bool = if enable {
        unsafe { msg_send![&service, registerAndReturnError: &mut error] }
    } else {
        unsafe { msg_send![&service, unregisterAndReturnError: &mut error] }
    };
    if ok {
        return Ok(());
    }
    if !error.is_null() {
        let description: Option<Retained<NSString>> =
            unsafe { msg_send![error, localizedDescription] };
        if let Some(description) = description {
            return Err(description.to_string());
        }
    }
    Err("request failed".to_owned())
}

#[derive(Default)]
struct Actions {
    events: RefCell<Vec<Event>>,
    paused: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Actions]
    struct Target;

    impl Target {
        #[unsafe(method(togglePause:))]
        fn pause(&self, sender: &NSMenuItem) {
            let paused = !self.ivars().paused.get();
            self.ivars().paused.set(paused);
            sender.setTitle(&NSString::from_str(if paused { "Resume" } else { "Pause" }));
            self.ivars().events.borrow_mut().push(Event::Pause(paused));
        }

        #[unsafe(method(toggleLogin:))]
        fn login(&self, sender: &NSMenuItem) {
            let want = !login_enabled();
            if let Err(error) = set_login_enabled(want) {
                eprintln!("tokotoko: login item update failed: {error}");
            }
            sender.setState(if login_enabled() {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
        }

        #[unsafe(method(pickPet:))]
        fn pick(&self, _: &NSMenuItem) {
            let panel = NSOpenPanel::openPanel(self.mtm());
            panel.setCanChooseDirectories(true);
            panel.setCanChooseFiles(false);
            panel.setAllowsMultipleSelection(false);
            if let Some(dir) = pet_dirs().into_iter().find(|dir| dir.is_dir()) {
                let url = NSURL::fileURLWithPath(&NSString::from_str(&dir.to_string_lossy()));
                panel.setDirectoryURL(Some(&url));
            }
            if panel.runModal() == NSModalResponseOK {
                if let Some(path) = panel.URLs().firstObject().and_then(|url| url.path()) {
                    self.ivars().events.borrow_mut().push(Event::PickPet(path.to_string().into()));
                }
            }
        }

        #[unsafe(method(quitPet:))]
        fn quit(&self, _: &NSMenuItem) {
            self.ivars().events.borrow_mut().push(Event::Quit);
        }
    }
);

pub(crate) struct Menu {
    bar: Retained<NSStatusBar>,
    item: Retained<NSStatusItem>,
    target: Retained<Target>,
}

impl Menu {
    pub(crate) fn new(mtm: MainThreadMarker) -> Self {
        let target = Target::alloc(mtm).set_ivars(Actions::default());
        let target: Retained<Target> = unsafe { msg_send![super(target), init] };
        let bar = NSStatusBar::systemStatusBar();
        let item = bar.statusItemWithLength(NSVariableStatusItemLength);
        if let Some(button) = item.button(mtm) {
            button.setTitle(&NSString::from_str("tokotoko"));
        }

        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        for (title, action) in [
            ("Pause", sel!(togglePause:)),
            ("Launch at Login", sel!(toggleLogin:)),
            ("Pick Pet", sel!(pickPet:)),
            ("Quit", sel!(quitPet:)),
        ] {
            let entry = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(title),
                    Some(action),
                    &NSString::from_str(""),
                )
            };
            if title == "Launch at Login" {
                entry.setState(if login_enabled() {
                    NSControlStateValueOn
                } else {
                    NSControlStateValueOff
                });
            }
            unsafe { entry.setTarget(Some(&target)) };
            menu.addItem(&entry);
        }
        item.setMenu(Some(&menu));
        Self { bar, item, target }
    }

    pub(crate) fn drain(&self, events: &mut Vec<Event>) {
        events.append(&mut self.target.ivars().events.borrow_mut());
    }
}

impl Drop for Menu {
    fn drop(&mut self) {
        self.bar.removeStatusItem(&self.item);
    }
}
