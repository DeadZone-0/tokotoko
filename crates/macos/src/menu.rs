use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSMenu, NSMenuItem, NSModalResponseOK, NSOpenPanel, NSStatusBar, NSStatusItem,
    NSVariableStatusItemLength,
};
use objc2_foundation::{MainThreadMarker, NSObject, NSString};

use crate::Event;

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

        #[unsafe(method(pickPet:))]
        fn pick(&self, _: &NSMenuItem) {
            let panel = NSOpenPanel::openPanel(self.mtm());
            panel.setCanChooseDirectories(true);
            panel.setCanChooseFiles(false);
            panel.setAllowsMultipleSelection(false);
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
