//! Local notifications owned by the Zitter app bundle. No helper process, APNs,
//! account token, or notification permission request at startup.
use eframe::egui;
use std::time::Instant;

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Unsupported,
    Checking,
    NotDetermined,
    Denied,
    Authorized,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    Status(Status),
    Opened(String),
    PreviewAccepted,
    PreviewPresented,
    #[cfg(target_os = "macos")]
    Undelivered(String, Instant),
    Error(String),
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::*;

    pub fn install() {}

    pub struct Center;
    impl Center {
        pub fn new(_: &egui::Context) -> Self {
            Self
        }
        pub fn status(&self) -> Status {
            Status::Unsupported
        }
        pub fn refresh(&mut self) {}
        pub fn request(&mut self) {}
        pub fn send(&self, _: &str, _: &str, _: &str, _: &str, _: bool) -> Result<Instant, String> {
            Err("Desktop notifications require Zitter.app on macOS.".into())
        }
        pub fn badge(&self, _: usize) {}
        pub fn clear(&mut self) {}
        pub fn poll(&mut self) -> Option<Event> {
            None
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use block2::{DynBlock, RcBlock};
    use objc2::{
        AnyThread, DefinedClass, available, define_class, msg_send,
        rc::{Retained, autoreleasepool},
        runtime::{Bool, ProtocolObject},
    };
    use objc2_app_kit::NSApplication;
    use objc2_foundation::{
        MainThreadMarker, NSBundle, NSError, NSObject, NSObjectProtocol, NSOperationQueue, NSString,
    };
    use objc2_user_notifications::{
        UNAuthorizationOptions as Options, UNAuthorizationStatus as Authorization,
        UNMutableNotificationContent, UNNotification, UNNotificationDefaultActionIdentifier,
        UNNotificationPresentationOptions as Presentation, UNNotificationRequest,
        UNNotificationResponse, UNNotificationSetting as Setting, UNNotificationSettings,
        UNNotificationSound, UNUserNotificationCenter as System, UNUserNotificationCenterDelegate,
    };
    use std::{
        cell::RefCell,
        ptr::NonNull,
        sync::{
            Arc, OnceLock,
            atomic::{AtomicU64, Ordering},
            mpsc,
        },
        time::SystemTime,
    };

    const BUNDLE: &str = "dev.zitter.Zitter";
    const PREFIX: &str = "zitter.activity.";

    #[derive(Clone, Copy, PartialEq, Eq)]
    struct Permissions {
        status: Status,
        sound: bool,
        badge: bool,
    }

    impl Permissions {
        fn read(settings: &UNNotificationSettings) -> Self {
            let status = match settings.authorizationStatus() {
                Authorization::NotDetermined => Status::NotDetermined,
                Authorization::Authorized => Status::Authorized,
                _ => Status::Denied,
            };
            Self {
                status,
                sound: settings.soundSetting() == Setting::Enabled,
                badge: settings.badgeSetting() == Setting::Enabled,
            }
        }
    }

    // The OS can deliver a previous run's notification during a cold launch.
    // Once clear() starts a new session, ignore work from all earlier sessions.
    fn route(raw: &str, session: u64) -> Option<&str> {
        let (generation, id) = raw.strip_prefix(PREFIX)?.split_once('.')?;
        let generation = generation.parse::<u64>().ok()?;
        ((session == 0 || generation == session) && !id.is_empty()).then_some(id)
    }

    enum Message {
        Settings(u64, Permissions),
        Click(String),
        PreviewAccepted(u64),
        PreviewPresented(u64),
        Undelivered(u64, String, Instant),
        Error(u64, &'static str),
    }

    struct Relay {
        ctx: OnceLock<egui::Context>,
        tx: mpsc::Sender<Message>,
        session: AtomicU64,
    }

    impl Relay {
        fn post(&self, message: Message) {
            if self.tx.send(message).is_ok()
                && let Some(ctx) = self.ctx.get()
            {
                ctx.request_repaint();
            }
        }
        fn session(&self) -> u64 {
            self.session.load(Ordering::Acquire)
        }
    }

    fn on_main(f: impl Fn(MainThreadMarker) + Send + Sync + 'static) {
        let block = RcBlock::new(move || {
            if let Some(mtm) = MainThreadMarker::new() {
                f(mtm);
            }
        });
        // SAFETY: the captures are Send + Sync and the main queue owns a copy.
        unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&block) };
    }

    fn restore(mtm: MainThreadMarker) {
        let app = NSApplication::sharedApplication(mtm);
        if app.isHidden() {
            app.unhide(None);
        }
        if available!(macos = 14.0) {
            app.activate();
        } else {
            #[allow(deprecated)]
            app.activateIgnoringOtherApps(true);
        }
        let window = app.mainWindow().or_else(|| {
            let windows = app.windows();
            (0..windows.count())
                .map(|i| windows.objectAtIndex(i))
                .find(|w| w.canBecomeMainWindow())
        });
        if let Some(window) = window {
            if window.isMiniaturized() {
                window.deminiaturize(None);
            }
            window.makeKeyAndOrderFront(None);
        }
    }

    define_class!(
        // SAFETY: NSObject has no subclassing requirements. The callback signatures
        // match UNUserNotificationCenterDelegate. Only thread-safe Rust state is
        // shared with notification queues. AppKit work goes through the main queue.
        #[unsafe(super(NSObject))]
        #[ivars = Arc<Relay>]
        struct ZitterNotificationDelegate;

        unsafe impl NSObjectProtocol for ZitterNotificationDelegate {}

        unsafe impl UNUserNotificationCenterDelegate for ZitterNotificationDelegate {
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn present(
                &self,
                _: &System,
                notification: &UNNotification,
                done: &DynBlock<dyn Fn(Presentation)>,
            ) {
                let request = notification.request();
                let mut options = Presentation::empty();
                let id = request.identifier().to_string();
                let session = self.ivars().session();
                if let Some(destination) = route(&id, session) {
                    if destination == "preview" {
                        self.ivars().post(Message::PreviewPresented(session));
                    }
                    if available!(macos = 11.0) {
                        options |= Presentation::Banner | Presentation::List;
                    } else {
                        #[allow(deprecated)]
                        { options |= Presentation::Alert; }
                    }
                    if request.content().sound().is_some() { options |= Presentation::Sound; }
                }
                done.call((options,));
            }

            #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
            fn received(
                &self,
                _: &System,
                response: &UNNotificationResponse,
                done: &DynBlock<dyn Fn()>,
            ) {
                // SAFETY: Apple's immutable constant is available on macOS 10.14+.
                if &*response.actionIdentifier() == unsafe { UNNotificationDefaultActionIdentifier } {
                    let raw = response.notification().request().identifier().to_string();
                    let relay = self.ivars().clone();
                    on_main(move |mtm| {
                        if route(&raw, relay.session()).is_some() {
                            restore(mtm);
                            relay.post(Message::Click(raw.clone()));
                        }
                    });
                }
                done.call(());
            }
        }
    );

    struct Native {
        system: Retained<System>,
        // UNUserNotificationCenter only holds a weak reference to the delegate.
        delegate: Retained<ZitterNotificationDelegate>,
        events: mpsc::Receiver<Message>,
        mtm: MainThreadMarker,
    }

    impl Native {
        fn attach() -> Option<Self> {
            let mtm = MainThreadMarker::new()?;
            if cfg!(test) || !available!(macos = 10.14) {
                return None;
            }
            // Accessing currentNotificationCenter from an unbundled binary can
            // raise an Objective-C exception. Never borrow another bundle's identity.
            let bundle = NSBundle::mainBundle();
            if bundle.bundleIdentifier()?.to_string() != BUNDLE
                || !bundle.bundlePath().to_string().ends_with(".app")
            {
                return None;
            }
            let (tx, events) = mpsc::channel();
            let relay = Arc::new(Relay {
                ctx: OnceLock::new(),
                tx,
                session: AtomicU64::new(0),
            });
            let allocated = ZitterNotificationDelegate::alloc().set_ivars(relay);
            // SAFETY: NSObject's designated initializer is invoked exactly once.
            let delegate: Retained<ZitterNotificationDelegate> =
                unsafe { msg_send![super(allocated), init] };
            let system = System::currentNotificationCenter();
            system.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            Some(Self {
                system,
                delegate,
                events,
                mtm,
            })
        }

        fn relay(&self) -> &Arc<Relay> {
            self.delegate.ivars()
        }
    }

    thread_local! {
        static EARLY: RefCell<Option<Native>> = const { RefCell::new(None) };
    }

    /// Called before run_native, so notification clicks during launch are queued
    /// even before eframe creates the first window.
    pub fn install() {
        EARLY.with_borrow_mut(|slot| {
            if slot.is_none() {
                *slot = autoreleasepool(|_| Native::attach());
            }
        });
    }

    pub struct Center {
        native: Option<Native>,
        permissions: Permissions,
        revision: u64,
        requesting: bool,
    }

    fn settings(f: impl Fn(Permissions) + Send + Sync + 'static) {
        let block = RcBlock::new(move |ptr: NonNull<UNNotificationSettings>| {
            // SAFETY: Apple supplies a non-null settings object for this callback.
            f(Permissions::read(unsafe { ptr.as_ref() }));
        });
        System::currentNotificationCenter().getNotificationSettingsWithCompletionHandler(&block);
    }

    fn query(relay: Arc<Relay>, revision: u64) {
        settings(move |p| relay.post(Message::Settings(revision, p)));
    }

    impl Center {
        pub fn new(ctx: &egui::Context) -> Self {
            let native = EARLY.with_borrow_mut(Option::take).or_else(Native::attach);
            let status = if let Some(n) = &native {
                let _ = n.relay().ctx.set(ctx.clone());
                Status::Checking
            } else {
                Status::Unsupported
            };
            let mut center = Self {
                native,
                permissions: Permissions {
                    status,
                    badge: false,
                    sound: false,
                },
                revision: 0,
                requesting: false,
            };
            center.refresh();
            center
        }

        pub fn status(&self) -> Status {
            self.permissions.status
        }

        /// Check current macOS settings without presenting a permission prompt.
        pub fn refresh(&mut self) {
            if !self.requesting
                && let Some(n) = &self.native
            {
                self.revision += 1;
                query(n.relay().clone(), self.revision);
            }
        }

        /// Only call from an explicit user action in notification preferences.
        pub fn request(&mut self) {
            let Some(n) = &self.native else { return };
            if self.requesting {
                return;
            }
            self.requesting = true;
            self.permissions.status = Status::Checking;
            self.revision += 1;
            let revision = self.revision;
            let relay = n.relay().clone();
            let done = RcBlock::new(move |_: Bool, error: *mut NSError| {
                if !error.is_null() {
                    relay.post(Message::Error(
                        relay.session(),
                        "macOS could not enable notifications for Zitter.",
                    ));
                }
                query(relay.clone(), revision);
            });
            n.system.requestAuthorizationWithOptions_completionHandler(
                Options::Alert | Options::Sound | Options::Badge,
                &done,
            );
        }

        pub fn send(
            &self,
            id: &str,
            title: &str,
            body: &str,
            group: &str,
            sound: bool,
        ) -> Result<Instant, String> {
            let n = self
                .native
                .as_ref()
                .ok_or("Desktop notifications require Zitter.app on macOS.")?;
            if self.status() != Status::Authorized {
                return Err("Allow notifications for Zitter in System Settings.".into());
            }
            if id.is_empty() || id.chars().any(char::is_control) || title.trim().is_empty() {
                return Err("A notification needs a title and an identifier.".into());
            }
            let session = n.relay().session();
            let submitted = Instant::now();
            let revision = self.revision;
            let previous = self.permissions;
            let relay = n.relay().clone();
            let content = Arc::new(Delivery {
                id: format!("{PREFIX}{session}.{id}"),
                title: title.into(),
                body: body.into(),
                group: group.into(),
                sound,
            });
            // Settings can change while the app is running. Serialize the final
            // submission with clear() on the main thread after the async check.
            settings(move |permissions| {
                // Return only the opaque channel and issue time. An activity
                // excerpt must never be carried over to a fallback banner.
                if permissions.status != Status::Authorized && content.group != "preview" {
                    relay.post(Message::Undelivered(
                        session,
                        content.group.clone(),
                        submitted,
                    ));
                }
                if permissions != previous {
                    relay.post(Message::Settings(revision, permissions));
                }
                if permissions.status != Status::Authorized {
                    return;
                }
                let relay = relay.clone();
                let content = content.clone();
                on_main(move |_| {
                    if relay.session() == session {
                        content.deliver(&relay, session, permissions.sound, submitted);
                    }
                });
            });
            Ok(submitted)
        }

        pub fn badge(&self, count: usize) {
            let Some(n) = &self.native else { return };
            let label = if self.status() == Status::Authorized && self.permissions.badge {
                badge_label(count).map(|s| NSString::from_str(&s))
            } else {
                None
            };
            NSApplication::sharedApplication(n.mtm)
                .dockTile()
                .setBadgeLabel(label.as_deref());
        }

        pub fn clear(&mut self) {
            let Some(n) = &self.native else { return };
            // Avoid reusing generation 1 after each relaunch. A click from the
            // previous process could still be queued when an account changes.
            let now = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64;
            let next = now.max(n.relay().session() + 1);
            n.relay().session.store(next, Ordering::Release);
            n.system.removeAllPendingNotificationRequests();
            n.system.removeAllDeliveredNotifications();
            self.badge(0);
        }

        pub fn poll(&mut self) -> Option<Event> {
            let n = self.native.as_ref()?;
            while let Ok(message) = n.events.try_recv() {
                match message {
                    Message::Settings(revision, settings) if revision == self.revision => {
                        self.requesting = false;
                        self.permissions = settings;
                        if settings.status != Status::Authorized || !settings.badge {
                            self.badge(0);
                        }
                        return Some(Event::Status(settings.status));
                    }
                    Message::PreviewAccepted(session) if session == n.relay().session() => {
                        return Some(Event::PreviewAccepted);
                    }
                    Message::PreviewPresented(session) if session == n.relay().session() => {
                        return Some(Event::PreviewPresented);
                    }
                    Message::Undelivered(session, group, when)
                        if session == n.relay().session() =>
                    {
                        return Some(Event::Undelivered(group, when));
                    }
                    Message::Click(raw) => {
                        if let Some(id) = route(&raw, n.relay().session()) {
                            return Some(Event::Opened(id.into()));
                        }
                    }
                    Message::Error(session, msg) if session == n.relay().session() => {
                        return Some(Event::Error(msg.into()));
                    }
                    _ => {}
                }
            }
            None
        }
    }

    fn badge_label(count: usize) -> Option<String> {
        match count {
            0 => None,
            1..=99 => Some(count.to_string()),
            _ => Some("99+".into()),
        }
    }

    struct Delivery {
        id: String,
        title: String,
        body: String,
        group: String,
        sound: bool,
    }

    impl Delivery {
        fn request(&self, sound_allowed: bool) -> Retained<UNNotificationRequest> {
            let content = UNMutableNotificationContent::new();
            content.setTitle(&NSString::from_str(&self.title));
            content.setBody(&NSString::from_str(&self.body));
            content.setThreadIdentifier(&NSString::from_str(&self.group));
            if self.sound && sound_allowed {
                content.setSound(Some(&UNNotificationSound::defaultSound()));
            }
            UNNotificationRequest::requestWithIdentifier_content_trigger(
                &NSString::from_str(&self.id),
                &content,
                None,
            )
        }

        fn deliver(
            &self,
            relay: &Arc<Relay>,
            session: u64,
            sound_allowed: bool,
            submitted: Instant,
        ) {
            let request = self.request(sound_allowed);
            let preview = route(&self.id, session) == Some("preview");
            let group = self.group.clone();
            let relay = relay.clone();
            let done = RcBlock::new(move |error: *mut NSError| {
                if !error.is_null() {
                    if !preview {
                        relay.post(Message::Undelivered(session, group.clone(), submitted));
                    }
                    relay.post(Message::Error(
                        session,
                        "macOS could not deliver a Zitter notification.",
                    ));
                } else if preview {
                    relay.post(Message::PreviewAccepted(session));
                }
            });
            System::currentNotificationCenter()
                .addNotificationRequest_withCompletionHandler(&request, Some(&done));
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn native_delegate_registers_with_the_expected_protocol() {
            use objc2::{ClassType, ProtocolType};
            let protocol = <dyn UNUserNotificationCenterDelegate>::protocol().unwrap();
            assert!(ZitterNotificationDelegate::class().conforms_to(protocol));
        }

        #[test]
        fn notification_clicks_are_namespaced_and_isolated_after_disconnect() {
            assert_eq!(route("zitter.activity.8.reply.42", 0), Some("reply.42"));
            assert_eq!(route("zitter.activity.8.reply.42", 8), Some("reply.42"));
            assert_eq!(route("zitter.activity.8.reply.42", 9), None);
            assert_eq!(route("zitter.activity.0.old", 1), None);
            assert_eq!(route("zitter.activity.4.", 4), None);
            assert_eq!(route("unrelated.4.event", 4), None);
        }

        #[test]
        fn native_request_is_immediate_and_respects_both_sound_settings() {
            // Build the in-memory payload only. Don't access a notification center.
            autoreleasepool(|_| {
                let mut delivery = Delivery {
                    id: "zitter.activity.9.reply.42".into(),
                    title: "A new reply".into(),
                    body: "Thanks for reading!".into(),
                    group: "replies".into(),
                    sound: true,
                };
                let request = delivery.request(true);
                assert!(request.trigger().is_none());
                assert_eq!(request.identifier().to_string(), delivery.id);
                let content = request.content();
                assert_eq!(content.title().to_string(), delivery.title);
                assert_eq!(content.body().to_string(), delivery.body);
                assert_eq!(content.threadIdentifier().to_string(), delivery.group);
                assert!(content.sound().is_some());
                assert!(delivery.request(false).content().sound().is_none());
                delivery.sound = false;
                assert!(delivery.request(true).content().sound().is_none());
            });
        }

        #[test]
        fn dock_badge_is_capped_and_removable() {
            assert_eq!(badge_label(0), None);
            assert_eq!(badge_label(9).as_deref(), Some("9"));
            assert_eq!(badge_label(99).as_deref(), Some("99"));
            assert_eq!(badge_label(100).as_deref(), Some("99+"));
        }
    }
}

pub use platform::{Center, install};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tests_never_query_request_or_deliver_real_notifications() {
        install();
        let mut center = Center::new(&egui::Context::default());
        assert_eq!(center.status(), Status::Unsupported);
        center.request();
        center.refresh();
        assert!(center.send("local", "Test", "", "test", false).is_err());
        center.badge(2);
        center.clear();
        assert_eq!(center.poll(), None);
    }
}
