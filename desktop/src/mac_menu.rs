//! Extend winit's application menu after the first window is available. The
//! menu owns no App references. AppKit consumes key equivalents and queues
//! native commands for the next egui input pass, including mouse selections.
use crate::{App, Desk, Dialog, model::View, palette::Command};
use eframe::egui::{Context, Event, Id, Key, Modifiers, RawInput, ViewportCommand};
use objc2::{
    DefinedClass, MainThreadOnly, define_class, msg_send,
    rc::{Retained, Weak},
    runtime::Sel,
    sel,
};
use objc2_app_kit::{
    NSApplication, NSEventModifierFlags as Flags, NSMenu, NSMenuItem, NSMenuItemValidation, NSView,
};
use objc2_foundation::{MainThreadMarker, NSObject, NSObjectProtocol, NSString};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::{Cell, RefCell};
use zitter_api::home::Tab;

#[derive(Default)]
pub struct Menu {
    target: Option<Retained<ZitterMenuTarget>>,
    paste_into: Option<Id>,
}

#[derive(Clone, Copy)]
enum Action {
    Shortcut(Key),
    Timeline(Tab),
    Choose(Command),
    Refresh,
    Keys,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

impl Action {
    fn responder(self) -> Option<Sel> {
        Some(match self {
            Self::Undo => sel!(undo:),
            Self::Redo => sel!(redo:),
            Self::Cut => sel!(cut:),
            Self::Copy => sel!(copy:),
            Self::Paste => sel!(paste:),
            Self::SelectAll => sel!(selectAll:),
            _ => return None,
        })
    }
}

#[derive(Default, Clone, Copy)]
struct Access {
    web: bool,
    dialog: bool,
    editing: bool,
    label_selected: bool,
    feed: bool,
    home: bool,
    paste_posts: bool,
    saving: bool,
    closing: bool,
}

impl Access {
    fn allows(self, action: Action) -> bool {
        if self.web || self.closing {
            return false;
        }
        if matches!(action, Action::Copy) && self.label_selected {
            return true;
        }
        if matches!(action, Action::Paste) && self.paste_posts && !self.dialog {
            return true;
        }
        if action.responder().is_some() {
            return self.editing;
        }
        if self.dialog {
            return false;
        }
        match action {
            Action::Shortcut(Key::K | Key::Comma) => true,
            Action::Shortcut(_) => !self.editing,
            Action::Timeline(_) => self.home && !self.editing,
            Action::Refresh => self.feed && !self.editing,
            Action::Choose(Command::Focus) => self.feed,
            _ => true,
        }
    }
}

struct State {
    ctx: Context,
    host: Weak<NSView>,
    quit: Option<Retained<NSMenuItem>>,
    access: Cell<Access>,
    bindings: RefCell<Vec<(Retained<NSMenuItem>, Action)>>,
    pending: RefCell<Vec<Action>>,
}

impl State {
    // Secure fields, sheets, other windows and embedded views must never
    // cause a menu command to operate on a background egui editor.
    fn host_focused(&self) -> bool {
        let Some(host) = self.host.load() else {
            return false;
        };
        host.window().is_some_and(|window| {
            window.isKeyWindow()
                && window
                    .firstResponder()
                    .is_some_and(|first| *first == **host)
        })
    }

    fn action(&self, sender: &NSMenuItem) -> Option<Action> {
        let action = self
            .bindings
            .try_borrow()
            .ok()?
            .iter()
            .find(|(item, _)| std::ptr::eq(&**item, sender))?
            .1;
        (self.access.get().allows(action) && self.host_focused()).then_some(action)
    }
}

define_class!(
    // SAFETY: The target is a main-thread NSObject. AppKit invokes its
    // action and validation selectors with an NSMenuItem sender.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = State]
    struct ZitterMenuTarget;

    unsafe impl NSObjectProtocol for ZitterMenuTarget {}
    unsafe impl NSMenuItemValidation for ZitterMenuTarget {
        #[unsafe(method(validateMenuItem:))]
        fn validate(&self, item: &NSMenuItem) -> bool {
            self.ivars().action(item).is_some()
        }
    }
    impl ZitterMenuTarget {
        #[unsafe(method(zitterMenuAction:))]
        fn choose(&self, sender: &NSMenuItem) {
            let state = self.ivars();
            if let Some(action) = state.action(sender) {
                state.pending.borrow_mut().push(action);
                state.ctx.request_repaint();
            }
        }
    }
);

fn submenu(bar: &NSMenu, label: &str) -> Retained<NSMenu> {
    let title = NSString::from_str(label);
    let root = NSMenuItem::new(bar.mtm());
    let menu = NSMenu::initWithTitle(NSMenu::alloc(bar.mtm()), &title);
    root.setTitle(&title);
    root.setSubmenu(Some(&menu));
    bar.addItem(&root);
    menu
}

fn item(mtm: MainThreadMarker, title: &str, key: &str, action: Sel) -> Retained<NSMenuItem> {
    // SAFETY: Only AppKit's standard single-sender actions or the matching
    // zitterMenuAction: selector are used.
    unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            Some(action),
            &NSString::from_str(key),
        )
    }
}

impl ZitterMenuTarget {
    fn bind(&self, title: &str, key: &str, action: Action) -> Retained<NSMenuItem> {
        let row = item(self.mtm(), title, key, sel!(zitterMenuAction:));
        // SAFETY: Menu holds the target strongly. NSMenuItem.target is weak.
        unsafe { row.setTarget(Some(self)) };
        self.ivars()
            .bindings
            .borrow_mut()
            .push((row.clone(), action));
        row
    }

    fn sync(&self, access: Access) {
        let state = self.ivars();
        let previous = state.access.replace(access);
        // Fresh logins need the same brief saving period on Cmd-Q as on
        // Cmd-W. performClose: enters winit's ordinary CloseRequested path.
        if previous.saving != access.saving
            && let Some(quit) = &state.quit
        {
            // SAFETY: Both are AppKit single-sender actions. Restore winit's
            // original nil-target terminate: as soon as the grace period ends.
            unsafe {
                if access.saving {
                    if let Some(window) = state.host.load().and_then(|host| host.window()) {
                        quit.setAction(Some(sel!(performClose:)));
                        quit.setTarget(Some(&window));
                    }
                } else {
                    quit.setTarget(None);
                    quit.setAction(Some(sel!(terminate:)));
                }
            }
        }
        if previous.web == access.web {
            return;
        }
        for (row, action) in state.bindings.borrow().iter() {
            let Some(selector) = action.responder() else {
                continue;
            };
            // SAFETY: In a web pane, nil target delegates validation and
            // execution to the actual AppKit responder chain. In particular
            // WebKit handles secure fields and rich paste without Rust
            // inspecting the pasteboard or falling back to an egui editor.
            unsafe {
                if access.web {
                    row.setTarget(None);
                    row.setAction(Some(selector));
                } else {
                    row.setAction(Some(sel!(zitterMenuAction:)));
                    row.setTarget(Some(self));
                }
            }
        }
    }

    fn install(ctx: &Context, frame: &eframe::Frame) -> Option<Retained<Self>> {
        use Action::*;
        let mtm = MainThreadMarker::new()?;
        let app = NSApplication::sharedApplication(mtm);
        let bar = app.mainMenu()?;
        if bar.numberOfItems() == 0 {
            return None;
        }
        let application = bar.itemAtIndex(0)?.submenu()?;
        let handle = frame.window_handle().ok()?;
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return None;
        };
        // winit uses the executable name ("zitter") in these titles.
        let mut quit = None;
        for row in (0..application.numberOfItems()).filter_map(|i| application.itemAtIndex(i)) {
            let title = match row.action() {
                Some(s) if s == sel!(orderFrontStandardAboutPanel:) => "About Zitter",
                Some(s) if s == sel!(hide:) => "Hide Zitter",
                Some(s) if s == sel!(terminate:) && row.target().is_none() => {
                    quit = Some(row.clone());
                    "Quit Zitter"
                }
                _ => continue,
            };
            row.setTitle(&NSString::from_str(title));
        }
        // SAFETY: eframe lends its live main-thread NSView for this call.
        // Only a zeroing weak reference survives it.
        let host = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        let target = Self::alloc(mtm).set_ivars(State {
            ctx: ctx.clone(),
            host: Weak::new(host),
            quit,
            access: Cell::default(),
            bindings: RefCell::default(),
            pending: RefCell::default(),
        });
        // SAFETY: The superclass NSObject takes no init arguments.
        let target: Retained<Self> = unsafe { msg_send![super(target), init] };
        let sep = || NSMenuItem::separatorItem(mtm);
        let add =
            |menu: &NSMenu, title, key, action| menu.addItem(&target.bind(title, key, action));

        // Keep winit's About, Services, Hide and Quit (including Cmd-Q).
        let at = application.numberOfItems().min(2);
        application.insertItem_atIndex(&target.bind("Settings…", ",", Shortcut(Key::Comma)), at);
        application.insertItem_atIndex(&sep(), at + 1);

        let file = submenu(&bar, "File");
        add(&file, "New Draft", "n", Choose(Command::Post));
        add(&file, "New Smart Feed…", "N", Choose(Command::NewFeed));
        file.addItem(&sep());
        file.addItem(&item(mtm, "Close Window", "w", sel!(performClose:)));

        let edit = submenu(&bar, "Edit");
        add(&edit, "Undo", "z", Undo);
        add(&edit, "Redo", "Z", Redo);
        edit.addItem(&sep());
        add(&edit, "Cut", "x", Cut);
        add(&edit, "Copy", "c", Copy);
        add(&edit, "Paste", "v", Paste);
        add(&edit, "Select All", "a", SelectAll);
        edit.addItem(&sep());
        add(&edit, "Find in Zitter…", "f", Choose(Command::Search));

        let view = submenu(&bar, "View");
        add(&view, "Command Palette…", "k", Shortcut(Key::K));
        add(&view, "Refresh", "r", Refresh);
        add(&view, "Toggle Focus Mode", "F", Choose(Command::Focus));
        view.addItem(&sep());
        let full = item(mtm, "Enter Full Screen", "f", sel!(toggleFullScreen:));
        full.setKeyEquivalentModifierMask(Flags::Control | Flags::Command);
        view.addItem(&full);

        let go = submenu(&bar, "Go");
        // Reuse App::shortcuts for these destinations so keyboard and menu
        // navigation follow the same account and modal rules.
        for (title, key, code) in [
            ("Home", "1", Key::Num1),
            ("Explore", "2", Key::Num2),
            ("Notifications", "3", Key::Num3),
            ("Chat", "4", Key::Num4),
            ("Bookmarks", "6", Key::Num6),
            ("Profile", "7", Key::Num7),
            ("Analytics", "8", Key::Num8),
            ("More…", "9", Key::Num9),
            ("Lists", "0", Key::Num0),
        ] {
            add(&go, title, key, Shortcut(code));
        }
        go.addItem(&sep());
        for (tab, key) in [(Tab::ForYou, "1"), (Tab::Following, "2")] {
            let row = target.bind(tab.title(), key, Timeline(tab));
            row.setKeyEquivalentModifierMask(Flags::Option | Flags::Command);
            go.addItem(&row);
        }
        go.addItem(&sep());
        add(&go, "Drafts", "", Choose(Command::Navigate(View::Drafts)));
        add(&go, "Account…", "", Choose(Command::Account));

        let window = submenu(&bar, "Window");
        window.addItem(&item(mtm, "Minimize", "m", sel!(performMiniaturize:)));
        window.addItem(&item(mtm, "Zoom", "", sel!(performZoom:)));
        window.addItem(&sep());
        window.addItem(&item(mtm, "Bring All to Front", "", sel!(arrangeInFront:)));
        app.setWindowsMenu(Some(&window));
        let help = submenu(&bar, "Help");
        add(&help, "Keyboard Shortcuts", "/", Keys);
        app.setHelpMenu(Some(&help));
        Some(target)
    }
}

fn key_press(input: &mut RawInput, key: Key, shift: bool) {
    // A menu invoked with the mouse has no hardware key-up. Send a complete
    // pair, unless the backend already delivered this command in this pass.
    let modifiers = Modifiers {
        command: true,
        mac_cmd: true,
        shift,
        ..Modifiers::NONE
    };
    if input.events.iter().any(|event| {
        matches!(event,
        Event::Key { key: k, pressed: true, modifiers: m, .. }
        if *k == key && m.command && m.shift == shift && !m.alt && !m.ctrl)
    }) {
        return;
    }
    for pressed in [true, false] {
        input.events.push(Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        });
    }
}

impl App {
    fn menu_access(&self, ctx: &Context) -> Access {
        Access {
            web: self.x.pane.is_some() || self.welcome.is_some(),
            dialog: self.dialog != Dialog::None || eframe::egui::Popup::is_any_open(ctx),
            editing: ctx.wants_keyboard_input(),
            label_selected: ctx
                .with_plugin::<eframe::egui::text_selection::LabelSelectionState, _>(|s| {
                    s.has_selection()
                })
                .unwrap_or(false),
            feed: self.desk == Desk::Feed,
            home: self.can_switch_home(),
            paste_posts: self.browser() && self.desk == Desk::Feed && self.view == View::Timeline,
            saving: self.login.saving().is_some(),
            closing: self.login.closing,
        }
    }

    pub(crate) fn sync_mac_menu(&mut self, ctx: &Context, frame: &eframe::Frame) {
        if self.menu.target.is_none() {
            self.menu.target = ZitterMenuTarget::install(ctx, frame);
        }
        if let Some(wait) = self.login.saving() {
            ctx.request_repaint_after(wait);
        }
        if let Some(target) = &self.menu.target {
            let access = self.menu_access(ctx);
            if !access.web && !access.closing && !target.ivars().host_focused() {
                for reader in self.x.surface.iter().chain(self.x.pages.home.iter()) {
                    reader.return_staged_focus();
                }
            }
            target.sync(access);
            // Issue this *during* the frame so eframe repaints for its
            // delayed clipboard response. Cancel if the editor lost focus.
            if let Some(id) = self.menu.paste_into.take()
                && access.allows(Action::Paste)
                && ctx.memory(|memory| memory.has_focus(id))
                && target.ivars().host_focused()
            {
                ctx.send_viewport_cmd(ViewportCommand::RequestPaste);
            }
        }
    }

    pub(crate) fn mac_menu_input(&mut self, ctx: &Context, input: &mut RawInput) {
        use Action::*;
        let Some(target) = &self.menu.target else {
            return;
        };
        let pending = target.ivars().pending.take();
        if pending.is_empty()
            || input.viewport().close_requested()
            || !target.ivars().host_focused()
        {
            return;
        }
        for action in pending {
            if !self.menu_access(ctx).allows(action) {
                continue;
            }
            match action {
                Shortcut(key) => key_press(input, key, false),
                Timeline(tab) => self.switch_home(tab),
                Choose(Command::Search) => self.search_current_view(),
                Choose(command) => self.palette_action(command),
                Refresh => self.refresh(false),
                Keys => self.dialog = Dialog::Keys,
                Undo | Redo => key_press(input, Key::Z, matches!(action, Redo)),
                SelectAll => key_press(input, Key::A, false),
                Cut if !input.events.contains(&Event::Cut) => input.events.push(Event::Cut),
                Copy if !input.events.contains(&Event::Copy) => input.events.push(Event::Copy),
                Paste if !input.events.iter().any(|e| matches!(e, Event::Paste(_))) => {
                    if ctx.wants_keyboard_input() {
                        self.menu.paste_into = ctx.memory(|m| m.focused());
                    } else if self.menu_access(ctx).paste_posts {
                        self.paste_posts();
                    }
                }
                Cut | Copy | Paste => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_posts_is_limited_to_browser_home_outside_dialogs_and_webkit() {
        let home = Access {
            feed: true,
            paste_posts: true,
            ..Default::default()
        };
        assert!(home.allows(Action::Paste));
        assert!(!home.allows(Action::Copy));
        for access in [
            Access {
                dialog: true,
                ..home
            },
            Access { web: true, ..home },
            Access {
                closing: true,
                ..home
            },
            Access {
                paste_posts: false,
                ..home
            },
        ] {
            assert!(!access.allows(Action::Paste));
        }
    }

    #[test]
    fn appkit_can_find_both_menu_callbacks() {
        use objc2::ClassType;
        let class = ZitterMenuTarget::class();
        assert!(class.instance_method(sel!(validateMenuItem:)).is_some());
        assert!(class.instance_method(sel!(zitterMenuAction:)).is_some());
    }

    #[test]
    fn timeline_commands_are_limited_to_a_ready_home_outside_text_entry() {
        let active = Access {
            home: true,
            feed: true,
            ..Default::default()
        };
        for tab in [Tab::ForYou, Tab::Following] {
            let command = Action::Timeline(tab);
            assert!(active.allows(command));
            for blocked in [
                Access {
                    home: false,
                    ..active
                },
                Access {
                    editing: true,
                    ..active
                },
                Access {
                    web: true,
                    ..active
                },
                Access {
                    dialog: true,
                    ..active
                },
                Access {
                    closing: true,
                    ..active
                },
            ] {
                assert!(!blocked.allows(command));
            }
        }
    }

    #[test]
    fn web_and_closing_never_dispatch_to_egui() {
        let active = Access {
            feed: true,
            editing: true,
            ..Default::default()
        };
        for (action, selector) in [
            (Action::Cut, sel!(cut:)),
            (Action::Copy, sel!(copy:)),
            (Action::Paste, sel!(paste:)),
            (Action::SelectAll, sel!(selectAll:)),
            (Action::Undo, sel!(undo:)),
            (Action::Redo, sel!(redo:)),
        ] {
            assert_eq!(action.responder(), Some(selector));
            assert!(active.allows(action));
            assert!(
                !Access {
                    web: true,
                    ..active
                }
                .allows(action)
            );
            assert!(
                !Access {
                    closing: true,
                    ..active
                }
                .allows(action)
            );
        }
        let web = Access {
            web: true,
            ..active
        };
        assert!(!web.allows(Action::Choose(Command::Search)));
        assert!(!web.allows(Action::Shortcut(Key::K)));
    }

    #[test]
    fn dialog_and_text_focus_protect_the_current_draft() {
        let dialog = Access {
            dialog: true,
            editing: true,
            ..Default::default()
        };
        assert!(dialog.allows(Action::Copy));
        assert!(!dialog.allows(Action::Choose(Command::Post)));
        assert!(!dialog.allows(Action::Shortcut(Key::K)));
        let feed = Access {
            feed: true,
            ..Default::default()
        };
        assert!(feed.allows(Action::Refresh));
        assert!(!feed.allows(Action::Paste));
        assert!(feed.allows(Action::Shortcut(Key::Num5)));
        let editing = Access {
            editing: true,
            ..feed
        };
        assert!(!editing.allows(Action::Refresh));
        assert!(!editing.allows(Action::Shortcut(Key::Num5)));
        assert!(editing.allows(Action::Shortcut(Key::K)));
        let chat = Access {
            feed: false,
            ..editing
        };
        assert!(chat.allows(Action::Choose(Command::Search)));
        assert!(!chat.allows(Action::Choose(Command::Focus)));
    }

    #[test]
    fn selecting_read_only_text_only_enables_copy() {
        let access = Access {
            label_selected: true,
            ..Default::default()
        };
        assert!(access.allows(Action::Copy));
        for action in [Action::Cut, Action::Paste, Action::Undo, Action::Redo] {
            assert!(!access.allows(action));
        }
        assert!(
            !Access {
                web: true,
                ..access
            }
            .allows(Action::Copy)
        );
    }

    #[test]
    fn menu_key_equivalents_are_consumed_once_and_released() {
        let ctx = Context::default();
        let mut input = RawInput::default();
        key_press(&mut input, Key::K, false);
        key_press(&mut input, Key::K, false);
        key_press(&mut input, Key::Z, true);
        assert_eq!(input.events.len(), 4);
        let _ = ctx.run(input, |ctx| {
            ctx.input_mut(|i| {
                assert!(i.consume_key(Modifiers::COMMAND, Key::K));
                assert!(!i.consume_key(Modifiers::COMMAND, Key::K));
                assert!(i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z));
                assert!(!i.key_down(Key::K));
                assert!(!i.key_down(Key::Z));
            })
        });
    }
}
