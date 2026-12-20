//! A main-thread WebKit child of eframe's AppKit view. Guest views are ephemeral.
//! No document-start scripts, messaging handlers, or access to the cookie store.
use block2::{DynBlock, RcBlock};
use eframe::egui;
use objc2::{
    AnyThread, DefinedClass, MainThreadOnly, available, define_class, msg_send,
    rc::{Retained, Weak},
    runtime::{AnyObject, ProtocolObject},
};
use objc2_app_kit::NSView;
use objc2_foundation::{
    MainThreadMarker, NSArray, NSDate, NSError, NSObject, NSObjectProtocol, NSPoint, NSRect,
    NSSize, NSString, NSTimer, NSURL, NSURLRequest, NSUUID,
};
use objc2_web_kit::{
    WKContentWorld, WKNavigation, WKNavigationAction, WKNavigationActionPolicy,
    WKNavigationDelegate, WKNavigationResponse, WKNavigationResponsePolicy, WKUIDelegate,
    WKWebView, WKWebViewConfiguration, WKWebsiteDataStore, WKWindowFeatures,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::{Cell, RefCell},
    ptr::NonNull,
};
use zitter_api::account::valid_path as readable;

#[path = "navigation_budget.rs"]
mod navigation_budget;
use std::{rc::Rc, time::Instant};
#[path = "outbound.rs"]
mod outbound;
#[path = "uploads.rs"]
mod uploads;

const APPLE: &str = "appleid.apple.com";
const APPLE_HELP: &str =
    "Apple sign-in couldn’t open. Use your X password or choose “Forgot password?”.";
const GOOGLE_HELP: &str =
    "Google can’t sign in here. Use your X password or choose Forgot password to set one.";
const OTHER_HELP: &str =
    "This sign-in window is unavailable. Use your X password or choose “Forgot password?”.";

// Before macOS 14 WebKit only has one persistent store per app. Reserve a
// binding for it so upgrading macOS doesn't orphan an existing session.
const LEGACY_STORE: &str = "00000000-0000-4000-8000-000000000001";
const INVALID_PROFILE: &str = "Invalid WebKit profile identifier.";
const NEEDS_PROFILES: &str = "This saved X profile needs macOS 14 or later.";

// Keep the desktop layout, including its sidebar and virtualized scroll
// window, independent of the Mac's display size. WebKit page zoom scales
// the rendered page. Scale both axes with it to keep the CSS dimensions
// while reducing the backing surfaces for the offscreen reader only.
// Home uses whole-page scrolling. Nested scrollers in conversations and
// Explore need the original scale to avoid rounding into neighboring rows.
const STAGED_ZOOM: f64 = 0.5;
const HOME_ZOOM: f64 = 0.15;

// A busy feed may never reach the idle timer. Count actual page advances
// and trim only between reads. Throttle by both activity and elapsed time.
#[derive(Default, Copy, Clone)]
struct HomeCache {
    advances: u8,
    last_trim: Option<Instant>,
}

impl HomeCache {
    fn advanced(&mut self) {
        self.advances = self.advances.saturating_add(1);
    }

    fn take_trim(&mut self, now: Instant, parked: bool) -> bool {
        let cooldown = if parked { 5 } else { 9 };
        if !parked && self.advances < 6
            || self
                .last_trim
                .is_some_and(|last| now.saturating_duration_since(last).as_secs() < cooldown)
        {
            return false;
        }
        self.advances = 0;
        self.last_trim = Some(now);
        true
    }
}

fn staged_frame(zoom: f64) -> NSRect {
    let size = NSSize::new(1220. * zoom, 1500. * zoom);
    NSRect::new(NSPoint::new(-size.width - 40., 0.), size)
}

// A media-heavy first post can occupy the entire resting reader. Give a
// user-requested Home batch room to lay out more rows, without scrolling
// or changing the column width. Never keep a discarded document alive.
pub struct HomeBatchFrame {
    view: Weak<WKWebView>,
    expanded: NSRect,
}

impl HomeBatchFrame {
    // A virtualized list can stop supplying rows at an enlarged size.
    // Reflow at the original size once, keeping the same document.
    pub fn restore_sample(&mut self) -> bool {
        let Some(view) = self.view.load() else {
            return false;
        };
        let normal = staged_frame(HOME_ZOOM);
        if self.expanded == normal || view.frame() != self.expanded || view.isHidden() {
            return false;
        }
        self.expanded = normal;
        view.setFrame(normal);
        true
    }

    pub fn restored(&self) -> bool {
        self.expanded == staged_frame(HOME_ZOOM)
    }

    // A small viewport can land entirely on a tall card. Let WebKit lay
    // out one more screen, without advancing past an unverified row.
    pub fn widen_sample(&mut self) -> bool {
        let Some(view) = self.view.load() else {
            return false;
        };
        let height = staged_frame(HOME_ZOOM).size.height;
        if self.expanded.size.height != height * 2.
            || view.frame() != self.expanded
            || view.isHidden()
        {
            return false;
        }
        self.expanded.size.height = height * 3.;
        view.setFrame(self.expanded);
        true
    }
}

impl Drop for HomeBatchFrame {
    fn drop(&mut self) {
        if !self.restored()
            && let Some(view) = self.view.load()
            && view.frame() == self.expanded
        {
            view.setFrame(staged_frame(HOME_ZOOM));
        }
    }
}

fn profile_id(profile: &str) -> Result<Retained<NSUUID>, String> {
    // WebKit raises an Objective-C exception for the nil UUID.
    if profile.len() != 36 || profile == "00000000-0000-0000-0000-000000000000" {
        return Err(INVALID_PROFILE.into());
    }
    NSUUID::initWithUUIDString(NSUUID::alloc(), &NSString::from_str(profile))
        .filter(|id| id.UUIDString().to_string().eq_ignore_ascii_case(profile))
        .ok_or_else(|| INVALID_PROFILE.into())
}

// Use WebKit's URL parser. Never inspect query strings, fragments or form data.
fn https_host(url: &NSURL) -> Option<String> {
    if url
        .scheme()
        .is_none_or(|s| !s.to_string().eq_ignore_ascii_case("https"))
        || url.port().is_some_and(|port| port.integerValue() != 443)
        || url.user().is_some()
        || url.password().is_some()
    {
        return None;
    }
    Some(url.host()?.to_string().to_ascii_lowercase())
}

fn allowed(url: &NSURL, main: bool) -> bool {
    https_host(url).is_some_and(|host| host == "x.com" || (!main && host.ends_with(".x.com")))
}

pub fn login_path(path: &str) -> bool {
    matches!(
        path,
        "/" | "/login"
            | "/signup"
            | "/i/flow/login"
            | "/i/flow/signup"
            | "/i/jf/onboarding"
            | "/i/jf/onboarding/web"
    )
}

fn signing_in(page: &NSURL) -> bool {
    allowed(page, true)
        && page
            .path()
            .is_some_and(|path| login_path(&path.to_string()))
}

fn apple_request(url: &NSURL) -> bool {
    https_host(url).as_deref() == Some(APPLE)
        && url
            .path()
            .is_some_and(|path| path.to_string() == "/auth/authorize")
}

fn apple_frame(url: &NSURL, main: bool) -> bool {
    match https_host(url).as_deref() {
        Some(APPLE) => true,
        Some("idmsa.apple.com" | "account.apple.com") => !main,
        _ => false,
    }
}

// X can require a reCAPTCHA during identity verification. Restrict it to
// documented challenge iframe paths. Google OAuth is never loaded in WebKit.
fn verification_frame(page: &NSURL, url: &NSURL) -> bool {
    (signing_in(page)
        || (allowed(page, true)
            && page.path().is_some_and(|p| {
                matches!(
                    p.to_string().as_str(),
                    "/account/access" | "/i/flow/password_reset"
                )
            })))
        && matches!(
            https_host(url).as_deref(),
            Some("www.google.com" | "recaptcha.google.com" | "www.recaptcha.net")
        )
        && url.path().is_some_and(|path| {
            let path = path.to_string();
            path.starts_with("/recaptcha/") && !path.contains("..")
        })
}

#[derive(Default)]
struct State {
    budget: Rc<RefCell<navigation_budget::Budget>>,
    popup: RefCell<Option<Retained<WKWebView>>>,
    notice: Cell<Option<&'static str>>,
    link: RefCell<Option<outbound::Link>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements. WebKit calls these
    // selectors on the main thread with the signatures of its two delegates.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = State]
    struct ZitterNavigationDelegate;

    unsafe impl NSObjectProtocol for ZitterNavigationDelegate {}

    unsafe impl WKNavigationDelegate for ZitterNavigationDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn action(
            &self,
            view: &WKWebView,
            action: &WKNavigationAction,
            decide: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            // A nil targetFrame requests a new window. Only the X login page
            // can open Apple's own authorization URL, and only by user gesture
            // (JavaScriptCanOpenWindowsAutomatically stays disabled).
            let allow = unsafe {
                let target = action.targetFrame();
                let url = action.request().URL();
                let download = available!(macos = 11.3) && action.shouldPerformDownload();
                let allow = !download
                    && url.as_deref().is_some_and(|url| match &target {
                        Some(frame) => self.permits(view, url, frame.isMainFrame()),
                        None => self.can_open(view, action, url),
                    });
                if target.is_none_or(|frame| frame.isMainFrame()) {
                    self.ivars().link.take();
                    if !allow {
                        self.blocked(view, url.as_deref());
                        // Cancel external navigation in WebKit even when offering
                        // a separate, explicit handoff in the native toolbar.
                        if !download
                            && self.ivars().popup.borrow().is_none()
                            && let Some(url) = url.as_deref()
                        {
                            self.ivars()
                                .link
                                .replace(outbound::Link::from_click(view, action, url));
                        }
                    }
                }
                allow
            };
            decide.call((if allow {
                WKNavigationActionPolicy::Allow
            } else {
                WKNavigationActionPolicy::Cancel
            },));
        }

        #[unsafe(method(webView:didReceiveServerRedirectForProvisionalNavigation:))]
        fn redirect(&self, view: &WKWebView, _navigation: Option<&WKNavigation>) {
            // SAFETY: WebKit supplies a live main-thread view during the callback.
            unsafe {
                let url = view.URL();
                if url
                    .as_deref()
                    .is_none_or(|url| !self.permits(view, url, true))
                {
                    self.blocked(view, url.as_deref());
                    view.stopLoading();
                }
            }
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn response(
            &self,
            view: &WKWebView,
            response: &WKNavigationResponse,
            decide: &DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            // Recheck the final destination before WebKit commits the document.
            let allow = unsafe {
                response.canShowMIMEType()
                    && response
                        .response()
                        .URL()
                        .is_some_and(|url| self.permits(view, &url, response.isForMainFrame()))
            };
            if allow && unsafe { response.isForMainFrame() } && !self.is_popup(view) {
                let reply = unsafe { response.response() };
                if let Some(http) = reply.downcast_ref::<objc2_foundation::NSHTTPURLResponse>() {
                    let code = http.statusCode();
                    let retry = matches!(code, 429 | 502..=504)
                        .then(|| {
                            http.valueForHTTPHeaderField(&NSString::from_str("Retry-After"))
                                .map(|value| value.to_string())
                        })
                        .flatten();
                    self.ivars().budget.borrow_mut().observe(
                        code,
                        retry.as_deref(),
                        Instant::now(),
                    );
                }
            }
            decide.call((if allow {
                WKNavigationResponsePolicy::Allow
            } else {
                WKNavigationResponsePolicy::Cancel
            },));
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn failed(&self, view: &WKWebView, _nav: Option<&WKNavigation>, error: &NSError) {
            self.navigation_error(view, error);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn interrupted(&self, view: &WKWebView, _nav: Option<&WKNavigation>, error: &NSError) {
            self.navigation_error(view, error);
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn terminated(&self, view: &WKWebView) {
            self.cannot_display(view, "This X page stopped responding. Reload to continue.");
        }
    }

    unsafe impl WKUIDelegate for ZitterNavigationDelegate {
        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn choose_files(
            &self,
            view: &WKWebView,
            parameters: &objc2_web_kit::WKOpenPanelParameters,
            frame: &objc2_web_kit::WKFrameInfo,
            completion: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            uploads::open(self, view, parameters, frame, completion);
        }

        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_window(
            &self,
            view: &WKWebView,
            config: &WKWebViewConfiguration,
            action: &WKNavigationAction,
            _features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            // WebKit supplies a related configuration and handles delivery back
            // to X's opener. Never reconstruct the authorization request.
            unsafe {
                let url = action.request().URL();
                if let Some(host) = view.superview()
                    && url
                        .as_deref()
                        .is_some_and(|url| self.can_open(view, action, url))
                {
                    let popup = WKWebView::initWithFrame_configuration(
                        WKWebView::alloc(self.mtm()),
                        view.frame(),
                        config,
                    );
                    popup.setNavigationDelegate(Some(ProtocolObject::from_ref(self)));
                    popup.setUIDelegate(Some(ProtocolObject::from_ref(self)));
                    self.ivars().popup.replace(Some(popup.clone()));
                    host.addSubview(&popup);
                    Some(popup)
                } else {
                    self.blocked(view, url.as_deref());
                    None
                }
            }
        }

        #[unsafe(method(webViewDidClose:))]
        fn closed(&self, view: &WKWebView) {
            if self.is_popup(view) {
                self.dismiss();
            }
        }
    }
);

impl ZitterNavigationDelegate {
    fn navigation_error(&self, view: &WKWebView, error: &NSError) {
        // Replaced navigations and intentionally blocked links aren't failures.
        if !matches!(error.code(), -999 | 102) {
            self.cannot_display(view, "Couldn’t load X. Check your connection and reload.");
        }
    }

    fn cannot_display(&self, view: &WKWebView, notice: &'static str) {
        self.ivars().link.take();
        if self.is_popup(view) {
            self.dismiss();
            self.ivars().notice.set(Some(APPLE_HELP));
        } else {
            self.ivars().notice.set(Some(notice));
        }
    }

    fn is_popup(&self, view: &WKWebView) -> bool {
        self.ivars()
            .popup
            .borrow()
            .as_deref()
            .is_some_and(|p| std::ptr::eq(p, view))
    }

    fn permits(&self, view: &WKWebView, url: &NSURL, main: bool) -> bool {
        if self.is_popup(view) {
            return apple_frame(url, main);
        }
        allowed(url, main)
            || (!main && unsafe { view.URL() }.is_some_and(|page| verification_frame(&page, url)))
    }

    fn can_open(&self, view: &WKWebView, action: &WKNavigationAction, url: &NSURL) -> bool {
        self.ivars().popup.borrow().is_none()
            && !view.isHidden()
            && apple_request(url)
            && unsafe {
                action.sourceFrame().is_some_and(|f| f.isMainFrame())
                    && view.URL().is_some_and(|page| signing_in(&page))
            }
    }

    fn blocked(&self, view: &WKWebView, url: Option<&NSURL>) {
        if self.is_popup(view) {
            self.ivars()
                .notice
                .set(Some("Use Back to leave Apple sign-in and return to X."));
        } else if unsafe { view.URL() }.is_some_and(|page| signing_in(&page)) {
            self.ivars()
                .notice
                .set(Some(match url.and_then(https_host).as_deref() {
                    Some("accounts.google.com") => GOOGLE_HELP,
                    Some(APPLE) => APPLE_HELP,
                    _ => OTHER_HELP,
                }));
        }
    }

    fn dismiss(&self) -> bool {
        let Some(popup) = self.ivars().popup.take() else {
            return false;
        };
        unsafe {
            popup.setNavigationDelegate(None);
            popup.setUIDelegate(None);
            popup.stopLoading();
        }
        popup.removeFromSuperview();
        true
    }
}

pub struct Surface {
    view: Retained<WKWebView>,
    // Fixed for each requested document. A redirect, tab change or
    // re-staging a paged reader must not resize it midway through a read.
    staged_zoom: Cell<f64>,
    media_suspended: Cell<bool>,
    // None only when an idle Home document was hidden by the reader itself.
    // A deliberately hidden sign-in or companion must never be auto-shown.
    last_home_use: Cell<Option<Instant>>,
    // Only browsing and playback can arm an idle cache release. A badge
    // poll, window resize or repaint alone must never flush the cache.
    cache_used: Cell<bool>,
    home_cache: Cell<HomeCache>,
    // WKWebView's navigationDelegate is a weak property.
    delegate: Retained<ZitterNavigationDelegate>,
}

thread_local! {
    static WEBKIT_STARTED: Cell<bool> = const { Cell::new(false) };
}

fn prepare_cleanup(mtm: MainThreadMarker) {
    // An interrupted login can leave a pending removal on cold launch.
    // On macOS, enumerating stores before a view has initialized WebKit can
    // crash when the worker dispatches its reply to the main run loop.
    if WEBKIT_STARTED.get() {
        return;
    }
    // SAFETY: Create an unattached, empty view on the main thread. No URL
    // is loaded, and the temporary store has no relationship to the login.
    unsafe {
        let config = WKWebViewConfiguration::new(mtm);
        config.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
        let _bootstrap = WKWebView::initWithFrame_configuration(
            WKWebView::alloc(mtm),
            NSRect::default(),
            &config,
        );
    }
    WEBKIT_STARTED.set(true);
}

// Clear the session even if WebKit temporarily refuses to remove the named
// profile. The callback must not keep the store alive.
fn clear_store(store: &WKWebsiteDataStore, callback: impl FnOnce() + 'static) {
    let callback = Cell::new(Some(callback));
    let done = RcBlock::new(move || {
        if let Some(callback) = callback.take() {
            callback();
        }
    });
    unsafe {
        store.removeDataOfTypes_modifiedSince_completionHandler(
            &WKWebsiteDataStore::allWebsiteDataTypes(store.mtm()),
            &NSDate::distantPast(),
            &done,
        );
    }
}

// WebKit's network process may retain a profile for a few run-loop turns
// after the last view closes. Never wait on the UI thread or retry forever.
fn remove_profile(
    mtm: MainThreadMarker,
    id: Retained<NSUUID>,
    attempt: u32,
    callback: impl FnOnce(Result<(), String>) + 'static,
) {
    let callback = Cell::new(Some(callback));
    let timer = RcBlock::new(move |_: NonNull<NSTimer>| {
        let Some(callback) = callback.take() else {
            return;
        };
        let callback = Cell::new(Some(callback));
        let retry_id = id.clone();
        let done = RcBlock::new(move |error: *mut NSError| {
            let Some(callback) = callback.take() else {
                return;
            };
            if error.is_null() {
                callback(Ok(()));
            } else if attempt < 5 {
                remove_profile(mtm, retry_id.clone(), attempt + 1, callback);
            } else {
                callback(Err(
                    "WebKit could not remove the X profile. Close other Zitter windows and retry."
                        .into(),
                ));
            }
        });
        unsafe {
            WKWebsiteDataStore::removeDataStoreForIdentifier_completionHandler(&id, &done, mtm);
        }
    });
    // SAFETY: The one-shot timer is scheduled only on the main run loop and
    // never leaves it. Delays are 50, 100, 200, 400, 800 and 1600 ms.
    unsafe {
        NSTimer::scheduledTimerWithTimeInterval_repeats_block(
            0.05 * f64::from(1 << attempt),
            false,
            &timer,
        );
    }
}

impl Surface {
    pub fn new_profile() -> String {
        if available!(macos = 14.0) {
            NSUUID::UUID().UUIDString().to_string().to_ascii_lowercase()
        } else {
            LEGACY_STORE.to_owned()
        }
    }

    pub fn valid_profile(profile: &str) -> bool {
        profile_id(profile).is_ok()
    }

    pub fn new(parent: &impl HasWindowHandle) -> Result<Self, String> {
        let mtm = MainThreadMarker::new().ok_or("Open X on the main thread.")?;
        let store = unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) };
        Self::with_store(parent, &store, Default::default())
    }

    pub fn persistent(parent: &impl HasWindowHandle, profile: &str) -> Result<Self, String> {
        let mtm = MainThreadMarker::new().ok_or("Open X on the main thread.")?;
        let id = profile_id(profile)?;
        // Never silently fall back to a different profile.
        let store = if profile == LEGACY_STORE {
            unsafe { WKWebsiteDataStore::defaultDataStore(mtm) }
        } else if available!(macos = 14.0) {
            unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&id, mtm) }
        } else {
            return Err(NEEDS_PROFILES.into());
        };
        Self::with_store(parent, &store, Default::default())
    }

    /// A separate page, including independent navigation and delegate, using
    /// the existing store even if it is an in-memory guest session.
    pub fn companion(&self, parent: &impl HasWindowHandle) -> Result<Self, String> {
        let store = unsafe { self.view.configuration().websiteDataStore() };
        Self::with_store(parent, &store, self.delegate.ivars().budget.clone())
    }

    /// Drop every Surface using this profile before calling. Keep the event
    /// loop running until completion, even if no X panel is open.
    pub fn forget(profile: &str, callback: impl FnOnce(Result<(), String>) + 'static) {
        let Some(mtm) = MainThreadMarker::new() else {
            return callback(Err("Disconnect X on the main thread.".into()));
        };
        let id = match profile_id(profile) {
            Ok(id) => id,
            Err(error) => return callback(Err(error)),
        };
        prepare_cleanup(mtm);
        if profile == LEGACY_STORE {
            // The default store itself cannot be removed. Clear this app's
            // website data, including storage for third-party sign-in frames.
            let store = unsafe { WKWebsiteDataStore::defaultDataStore(mtm) };
            clear_store(&store, move || callback(Ok(())));
        } else if available!(macos = 14.0) {
            // The asynchronous lookup also makes an interrupted deletion
            // idempotent. Only the requested profile is ever removed.
            let callback = Cell::new(Some(callback));
            let lookup = RcBlock::new(move |ids: NonNull<NSArray<NSUUID>>| {
                let Some(callback) = callback.take() else {
                    return;
                };
                // SAFETY: WebKit owns the list during this main-thread callback.
                if !unsafe { ids.as_ref() }.containsObject(&id) {
                    return callback(Ok(()));
                }
                let id = id.clone();
                let store = unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&id, mtm) };
                clear_store(&store, move || remove_profile(mtm, id, 0, callback));
            });
            unsafe { WKWebsiteDataStore::fetchAllDataStoreIdentifiers(&lookup, mtm) };
        } else {
            callback(Err(NEEDS_PROFILES.into()));
        }
    }

    fn with_store(
        parent: &impl HasWindowHandle,
        store: &WKWebsiteDataStore,
        budget: Rc<RefCell<navigation_budget::Budget>>,
    ) -> Result<Self, String> {
        let mtm = store.mtm();
        if !available!(macos = 11.0) {
            return Err("The X panel needs macOS 11 or later.".into());
        }
        let handle = parent
            .window_handle()
            .map_err(|_| "The window is unavailable.")?;
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
            return Err("The X panel needs an AppKit window.".into());
        };
        // SAFETY: The borrowed window handle guarantees a valid NSView for this call.
        // All operations run on the main thread. The view copies its configuration,
        // and we retain both view and delegate until the child is detached.
        unsafe {
            let host = appkit.ns_view.cast::<NSView>().as_ref();
            let config = WKWebViewConfiguration::new(mtm);
            config.setWebsiteDataStore(store);
            config
                .preferences()
                .setJavaScriptCanOpenWindowsAutomatically(false);
            let view = WKWebView::initWithFrame_configuration(
                WKWebView::alloc(mtm),
                staged_frame(STAGED_ZOOM),
                &config,
            );
            // Establish desktop metrics before the first navigation, even
            // while a restored session is still verifying its account.
            view.setPageZoom(STAGED_ZOOM);
            WEBKIT_STARTED.set(true);
            let delegate = ZitterNavigationDelegate::alloc(mtm).set_ivars(State {
                budget,
                ..State::default()
            });
            let delegate: Retained<ZitterNavigationDelegate> = msg_send![super(delegate), init];
            view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            view.setUIDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            view.setHidden(true);
            host.addSubview(&view);
            Ok(Self {
                view,
                delegate,
                staged_zoom: Cell::new(STAGED_ZOOM),
                media_suspended: Cell::new(false),
                last_home_use: Cell::new(Some(Instant::now())),
                cache_used: Cell::new(false),
                home_cache: Cell::default(),
            })
        }
    }

    fn popup(&self) -> Option<Retained<WKWebView>> {
        self.delegate.ivars().popup.borrow().clone()
    }

    pub fn popup_host(&self) -> Option<&'static str> {
        self.delegate.ivars().popup.borrow().as_ref().map(|_| APPLE)
    }

    pub fn take_notice(&self) -> Option<String> {
        self.delegate.ivars().notice.take().map(str::to_owned)
    }

    pub fn external_link(&self) -> Option<reqwest::Url> {
        let mut slot = self.delegate.ivars().link.borrow_mut();
        let link = slot.as_ref()?;
        if self.view.isHidden() || self.path().as_deref() != Some(&link.page) {
            slot.take();
            return None;
        }
        Some(link.url.clone())
    }

    pub fn dismiss_link(&self) {
        self.delegate.ivars().link.take();
    }

    pub fn show(&self, rect: egui::Rect, scale: f32) {
        self.last_home_use.set(Some(Instant::now()));
        if !rect.is_finite() || !rect.is_positive() || !scale.is_finite() || scale <= 0.0 {
            return self.hide();
        }
        // SAFETY: The retained main-thread child may already have been detached.
        let Some(host) = (unsafe { self.view.superview() }) else {
            return;
        };
        // The provider's interactive sign-in screen always uses normal zoom.
        self.suspend_home_media(false);
        self.set_zoom(1.);
        let frame = child_frame(rect, scale, host.bounds(), host.isFlipped());
        if self.view.frame() != frame {
            self.view.setFrame(frame);
            if let Some(popup) = self.popup() {
                popup.setFrame(frame);
            }
        }
        if self.view.isHidden() {
            self.view.setHidden(false);
        }
    }

    fn set_zoom(&self, zoom: f64) {
        // SAFETY: Surface requires macOS 11+ and owns a main-thread view.
        // Reapplying the zoom during a read could disrupt virtualized rows.
        unsafe {
            if self.view.pageZoom() != zoom {
                self.view.setPageZoom(zoom);
            }
        }
    }

    /// Keep a mounted layout viewport while X hydrates virtualized rows.
    /// WebKit suspends rendering for hidden views. Park the native child
    /// outside the host's bounds so it cannot cover or intercept the UI.
    pub fn stage(&self) {
        self.last_home_use.set(Some(Instant::now()));
        if unsafe { self.view.superview() }.is_none() {
            return;
        }
        self.apply_staged_frame();
        if self.view.isHidden() {
            self.view.setHidden(false);
        }
        self.return_staged_focus();
    }

    // WebKit can focus a descendant after loading a conversation, long
    // after stage() returned. Only reclaim focus from this offscreen
    // reader. Never steal it from a visible sign-in view or another field.
    pub fn return_staged_focus(&self) {
        if let Some(window) = self.view.window()
            && let Some(responder) = window.firstResponder()
            && let Some(focused) = responder.downcast_ref::<NSView>()
            && focused.isDescendantOf(&self.view)
            && self.view.frame().max().x <= 0.
            && let Some(host) = unsafe { self.view.superview() }
        {
            window.makeFirstResponder(Some(&host));
        }
    }

    fn apply_staged_frame(&self) {
        let zoom = self.staged_zoom.get();
        let frame = staged_frame(zoom);
        if self.view.frame() != frame {
            self.view.setFrame(frame);
        }
        self.set_zoom(zoom);
    }

    pub fn expand_home_batch(&self) -> Option<HomeBatchFrame> {
        self.expand_home(3.)
    }

    // Once the original top batch is behind us, two screens are enough
    // for an overlap and a new byline. Avoid mounting a third screen of
    // photos and video players on every subsequent wheel gesture.
    pub fn expand_home_page(&self) -> Option<HomeBatchFrame> {
        self.expand_home(2.)
    }

    fn expand_home(&self, screens: f64) -> Option<HomeBatchFrame> {
        let mut expanded = staged_frame(HOME_ZOOM);
        if self.staged_zoom.get() != HOME_ZOOM
            || self.view.frame() != expanded
            || self.view.isHidden()
            || self.loading()
            || self.path().as_deref() != Some("/home")
        {
            return None;
        }
        expanded.size.height *= screens;
        self.view.setFrame(expanded);
        Some(HomeBatchFrame {
            view: Weak::from_retained(&self.view),
            expanded,
        })
    }

    fn prepare_document(&self, home: bool) {
        self.use_home();
        self.suspend_home_media(false);
        let zoom = if home { HOME_ZOOM } else { STAGED_ZOOM };
        if self.staged_zoom.replace(zoom) != zoom {
            self.apply_staged_frame();
        }
    }

    /// Keep Home mounted for paging and badges, but prevent the offscreen
    /// page from running its own video players behind the native feed.
    pub fn suspend_home_media(&self, idle: bool) {
        if !available!(macos = 12.0) {
            return;
        }
        let suspended = idle && self.staged_zoom.get() == HOME_ZOOM;
        if self.media_suspended.replace(suspended) != suspended {
            // SAFETY: The main-thread view is retained. WebKit counts calls,
            // so only send transitions and balance any suspension on teardown.
            unsafe {
                self.view
                    .setAllMediaPlaybackSuspended_completionHandler(suspended, None);
            }
        }
    }

    // Hiding the offscreen child lets WebKit relinquish drawing surfaces.
    // Leave it attached to the window with the same scroll position and URL.
    pub fn idle_home(&self, ctx: &egui::Context, needed: bool) {
        if self.staged_zoom.get() != HOME_ZOOM {
            return;
        }
        if needed {
            if !self.media_suspended.get() {
                self.cache_used.set(true);
            }
            self.use_home();
        } else if let Some(last) = self.last_home_use.get() {
            let quiet = std::time::Duration::from_secs(5);
            let elapsed = last.elapsed();
            if elapsed < quiet {
                if self.media_suspended.get()
                    && self.home_cache.get().advances >= 6
                    && !self.loading()
                    && self.view.frame() == staged_frame(HOME_ZOOM)
                    && self.path().as_deref() == Some("/home")
                {
                    self.trim_home_cache(false);
                }
                ctx.request_repaint_after(quiet - elapsed);
            } else {
                self.park_idle_home();
            }
        }
    }

    pub fn park_idle_home(&self) {
        if self.staged_zoom.get() == HOME_ZOOM
            && !self.view.isHidden()
            && !self.loading()
            && self.view.frame().max().x <= 0.
            && self.path().as_deref() == Some("/home")
        {
            self.park_reader();
            self.last_home_use.set(None);
            if self.cache_used.get() {
                self.trim_home_cache(true);
            }
        }
    }

    fn trim_home_cache(&self, parked: bool) {
        let mut cache = self.home_cache.get();
        if cache.take_trim(Instant::now(), parked) {
            self.home_cache.set(cache);
            // Decoders can finish after an active trim. Release those
            // trailing resources once, when the reader is parked.
            self.cache_used.set(!parked);
            self.release_memory_cache();
        }
    }

    // Request eviction of in-memory resources from Zitter's own store.
    // No disk cache, cookies, local storage, or other website data types.
    pub fn release_memory_cache(&self) {
        use objc2_foundation::NSSet;
        use objc2_web_kit::WKWebsiteDataTypeMemoryCache;
        let finished = RcBlock::new(|| {});
        // SAFETY: The view owns a configured store. WebKit copies the block
        // and retains the requested data types for the asynchronous operation.
        unsafe {
            let types = NSSet::from_slice(&[WKWebsiteDataTypeMemoryCache]);
            self.view
                .configuration()
                .websiteDataStore()
                .removeDataOfTypes_modifiedSince_completionHandler(
                    &types,
                    &NSDate::distantPast(),
                    &finished,
                );
        }
    }

    pub fn home_parked(&self) -> bool {
        self.last_home_use.get().is_none()
    }

    fn use_home(&self) {
        if self.staged_zoom.get() == HOME_ZOOM
            && self.last_home_use.replace(Some(Instant::now())).is_none()
        {
            self.stage();
        }
    }

    pub fn paging_available(&self) -> bool {
        !self.loading()
            && self
                .delegate
                .ivars()
                .budget
                .borrow()
                .available(Instant::now())
    }

    /// Deliver the user's page-down gesture to the source viewport. No
    /// injected clicks, timers or site actions are used to advance a page.
    pub fn page_down(&self) -> bool {
        use objc2_app_kit::NSStandardKeyBindingResponding;
        if !self.paging_available()
            || self
                .path()
                .is_none_or(|p| !zitter_api::account::valid_feed_path(&p))
            || !self.view.respondsToSelector(objc2::sel!(scrollPageDown:))
        {
            return false;
        }
        // SAFETY: the main-thread WKWebView responds to the standard
        // AppKit scrollPageDown action and accepts a nil sender.
        unsafe {
            self.view.scrollPageDown(None);
        }
        if self.staged_zoom.get() == HOME_ZOOM {
            self.cache_used.set(true);
            let mut cache = self.home_cache.get();
            cache.advanced();
            self.home_cache.set(cache);
        }
        true
    }

    /// Stop drawing a retained, offscreen list while keeping its exact scroll
    /// position. Unlike leaving sign-in this must not steal keyboard focus.
    pub fn park_reader(&self) {
        if !self.view.isHidden() && self.view.frame().max().x <= 0. {
            self.return_staged_focus();
            self.view.setHidden(true);
        }
    }

    pub fn hide(&self) {
        self.last_home_use.set(Some(Instant::now()));
        self.dismiss_link();
        self.delegate.dismiss();
        if !self.view.isHidden() {
            self.view.setHidden(true);
            // Return keyboard events to eframe when leaving the web panel.
            if let Some(window) = self.view.window()
                && let Some(host) = unsafe { self.view.superview() }
            {
                window.makeFirstResponder(Some(&host));
            }
        }
    }

    pub fn navigation_count(&self) -> u64 {
        self.delegate.ivars().budget.borrow().total
    }

    pub fn load(&self, url: &str) -> Result<(), String> {
        self.dismiss_link();
        let home = url == zitter_api::actions::HOME;
        let url = NSURL::URLWithString(&NSString::from_str(url))
            .filter(|url| allowed(url, true))
            .ok_or("Only https://x.com pages can open in this panel.")?;
        self.delegate
            .ivars()
            .budget
            .borrow_mut()
            .reserve(Instant::now())?;
        self.delegate.dismiss();
        self.delegate.ivars().notice.take();
        self.prepare_document(home);
        let request = NSURLRequest::requestWithURL(&url);
        // SAFETY: The request contains a valid HTTPS URL. WebKit retains it as needed.
        unsafe { self.view.loadRequest(&request) }
            .map(|_| ())
            .ok_or_else(|| "WebKit could not start loading X.".into())
    }

    /// Local smoke tests only. Use on an empty view with trusted static markup.
    #[cfg(debug_assertions)]
    #[allow(dead_code)]
    pub fn load_fixture(&self, html: &str) {
        self.fixture_at("https://x.com/home", html);
    }

    #[cfg(debug_assertions)]
    #[allow(dead_code)]
    pub fn load_home_fixture(&self, html: &str) {
        self.prepare_document(true);
        self.load_fixture(html);
    }

    /// Offline notifications fixture. Never navigates to the base URL.
    #[cfg(debug_assertions)]
    #[allow(dead_code)]
    pub fn load_inbox_fixture(&self, html: &str) {
        self.fixture_at("https://x.com/notifications", html);
    }

    #[cfg(debug_assertions)]
    #[allow(dead_code)]
    fn fixture_at(&self, base: &str, html: &str) {
        let base = NSURL::URLWithString(&NSString::from_str(base));
        let html = NSString::from_str(&format!(
            r#"<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data: blob:; form-action 'none'; base-uri 'none'">{html}"#
        ));
        // SAFETY: Both arguments remain valid for the call. No URL is requested.
        unsafe { self.view.loadHTMLString_baseURL(&html, base.as_deref()) };
    }

    /// Offline video smoke test only. Use on an empty view with trusted static markup.
    #[cfg(debug_assertions)]
    #[allow(dead_code)]
    pub fn load_video_fixture(&self, html: &str) {
        self.prepare_document(true);
        let base = NSURL::URLWithString(&NSString::from_str("https://x.com/home"));
        let html = NSString::from_str(&format!(
            r#"<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:; media-src blob:; form-action 'none'; base-uri 'none'">{html}"#
        ));
        // SAFETY: Both arguments remain valid for the call. No URL is requested.
        unsafe { self.view.loadHTMLString_baseURL(&html, base.as_deref()) };
    }

    pub fn path(&self) -> Option<String> {
        if self.popup_host().is_some() {
            return None;
        }
        // SAFETY: Access to WebKit state is confined to the main thread by WKWebView.
        let url = unsafe { self.view.URL() }?;
        if !allowed(&url, true) {
            return None;
        }
        Some(
            url.path()
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "/".into()),
        )
    }

    pub fn loading(&self) -> bool {
        unsafe { self.popup().as_deref().unwrap_or(&self.view).isLoading() }
    }

    /// AppKit can occlude an otherwise focused window. WebKit may then
    /// suspend layout, so a virtualized list cannot be expected to advance.
    pub fn window_visible(&self) -> bool {
        !self.view.isHidden()
            && self.view.window().is_some_and(|window| {
                window
                    .occlusionState()
                    .contains(objc2_app_kit::NSWindowOcclusionState::Visible)
            })
    }

    pub fn back(&self) {
        self.dismiss_link();
        unsafe {
            if !self.delegate.dismiss() && self.view.canGoBack() {
                self.view.goBack();
            }
        }
    }

    /// Evaluate an app-supplied, read-only sidebar expression on Home only.
    /// Recheck inside the page because SPA navigation can race the request.
    pub fn evaluate_badge(
        &self,
        script: &str,
        callback: impl FnOnce(Result<String, String>) + 'static,
    ) {
        const INVALID: &str = "The X Home badge is unavailable.";
        if self.loading() || self.path().as_deref() != Some("/home") {
            return callback(Err(INVALID.into()));
        }
        let expression = script.trim().trim_end_matches(';');
        let guarded = format!(
            "location.origin === 'https://x.com' && location.pathname === '/home' ? (\n{expression}\n) : null"
        );
        // A pending badge callback must never keep a disconnected store alive.
        let weak = Weak::from_retained(&self.view);
        self.evaluate(&guarded, move |result| {
            let home = weak.load().is_some_and(|view| unsafe {
                !view.isLoading()
                    && view.URL().is_some_and(|url| {
                        allowed(&url, true) && url.path().is_some_and(|p| p.to_string() == "/home")
                    })
            });
            match result {
                Ok(text) if home && text.len() <= 4096 => callback(Ok(text)),
                _ => callback(Err(INVALID.into())),
            }
        });
    }

    /// Accept only app-owned, one-shot requests for a string in the isolated
    /// client world. No user scripts or native entry points are installed.
    pub fn evaluate(&self, script: &str, callback: impl FnOnce(Result<String, String>) + 'static) {
        if self.loading()
            || self.path().is_none_or(|path| {
                if zitter_api::account::profile_tab(&path).is_some() {
                    return script != zitter_api::account::SNAPSHOT;
                }
                path != "/notifications"
                    && !zitter_api::discover::valid_path(&path)
                    && !zitter_api::connections::valid_path(&path)
                    && !zitter_api::chat::is_inbox(&path)
                    && !zitter_api::chat::is_conversation(&path)
                    && !zitter_api::grok::valid_path(&path)
                    && !readable(&path)
            })
        {
            callback(Err("Wait for a readable X page to finish loading.".into()));
            return;
        }
        self.use_home();
        let callback = Cell::new(Some(callback));
        let completion = RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
            let Some(callback) = callback.take() else {
                return;
            };
            // SAFETY: WebKit owns the nullable result until this callback returns.
            // Only strings cross into the app. Never expose raw page errors.
            let text = unsafe { value.as_ref() }
                .filter(|_| error.is_null())
                .and_then(|v| v.downcast_ref::<NSString>())
                .map(|s| s.to_string());
            callback(text.ok_or_else(|| "Could not read this X page.".into()));
        });
        // SAFETY: macOS 11+ was checked at construction. A nil frame selects the
        // main frame. WebKit copies the block and calls it on the main thread.
        unsafe {
            let world = WKContentWorld::defaultClientWorld(self.view.mtm());
            self.view
                .evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                    &NSString::from_str(script),
                    None,
                    &world,
                    Some(&completion),
                );
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.hide();
        self.suspend_home_media(false);
        // SAFETY: Both the view and its delegate are retained during teardown.
        unsafe {
            self.view.stopLoading();
            self.view.setNavigationDelegate(None);
            self.view.setUIDelegate(None);
        }
        self.view.removeFromSuperview();
    }
}

fn child_frame(rect: egui::Rect, scale: f32, bounds: NSRect, flipped: bool) -> NSRect {
    let to_points = |value: f32| f64::from(value) * f64::from(scale);
    let y = if flipped {
        to_points(rect.top())
    } else {
        bounds.size.height - to_points(rect.bottom())
    };
    NSRect::new(
        NSPoint::new(
            bounds.origin.x + to_points(rect.left()),
            bounds.origin.y + y,
        ),
        NSSize::new(to_points(rect.width()), to_points(rect.height())),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trimming_bounds_continuous_paging_without_flushing_every_page() {
        let now = Instant::now();
        let mut cache = HomeCache::default();
        for _ in 0..6 {
            assert!(!cache.take_trim(now, false));
            cache.advanced();
        }
        assert!(cache.take_trim(now, false));
        for _ in 0..300 {
            cache.advanced();
        }
        assert!(!cache.take_trim(now, true));
        assert!(!cache.take_trim(now, false));
        let later = now + std::time::Duration::from_secs(12);
        assert!(cache.take_trim(later, false));
        let idle = later + std::time::Duration::from_secs(12);
        assert!(!cache.take_trim(idle, false));
        assert!(cache.take_trim(idle, true));
    }

    #[test]
    fn staged_pages_preserve_desktop_layout_and_nested_scroll_offsets() {
        for zoom in [HOME_ZOOM, STAGED_ZOOM] {
            let frame = staged_frame(zoom);
            assert!(frame.origin.x + frame.size.width < 0.);
            assert_eq!(frame.size.width / zoom, 1220.);
            assert_eq!(frame.size.height / zoom, 1500.);
        }
        assert_eq!(staged_frame(HOME_ZOOM).size, NSSize::new(183., 225.));
        assert_eq!(staged_frame(STAGED_ZOOM).size, NSSize::new(610., 750.));
    }

    #[test]
    fn profiles_are_canonical_and_never_use_a_nil_uuid() {
        assert!(Surface::valid_profile(LEGACY_STORE));
        let profile = Surface::new_profile();
        assert!(Surface::valid_profile(&profile));
        assert!(Surface::valid_profile(&profile.to_ascii_uppercase()));
        if available!(macos = 14.0) {
            assert_ne!(profile, LEGACY_STORE);
            assert_ne!(profile, Surface::new_profile());
        } else {
            assert_eq!(profile, LEGACY_STORE);
        }
        for invalid in [
            "",
            "guest",
            "00000000-0000-0000-0000-000000000000",
            "abcdefgh-1234-1234-1234-123456789012",
            "../00000000-0000-4000-8000-000000000001",
        ] {
            assert!(!Surface::valid_profile(invalid));
        }
    }

    #[test]
    fn webkit_delegate_registers_both_window_callbacks() {
        use objc2::{ClassType, sel};
        let class = ZitterNavigationDelegate::class();
        assert!(
            class
                .instance_method(
                    sel!(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:)
                )
                .is_some()
        );
        assert!(class.instance_method(sel!(webViewDidClose:)).is_some());
    }

    fn url(input: &str) -> Retained<NSURL> {
        NSURL::URLWithString(&NSString::from_str(input)).unwrap()
    }

    #[test]
    fn only_the_apple_authorization_endpoint_can_start_a_popup() {
        assert!(signing_in(&url("https://x.com/i/jf/onboarding")));
        assert!(signing_in(&url(
            "https://x.com/i/jf/onboarding/web?redirect_after_login=%2Fi%2Fgrok"
        )));
        assert!(!signing_in(&url("https://x.com/i/jf/onboarding/web/other")));
        assert!(!signing_in(&url("https://help.x.com/i/jf/onboarding/web")));
        assert!(!signing_in(&url("https://x.com/i/grok")));
        assert!(signing_in(&url(
            "https://x.com/i/flow/login?redirect_after_login=%2Fhome"
        )));
        for page in [
            "https://x.com/home",
            "https://x.com/login/status/123",
            "https://test.x.com/login",
        ] {
            assert!(!signing_in(&url(page)));
        }
        let apple = url("https://appleid.apple.com/auth/authorize?response_mode=web_message");
        assert!(apple_request(&apple));
        assert!(apple_frame(&apple, true));
        assert!(!allowed(&apple, true));
        for input in [
            "https://appleid.apple.com/auth/authorize-other",
            "https://appleid.apple.com/account",
            "https://idmsa.apple.com/auth/authorize",
            "https://account.apple.com/auth/authorize",
        ] {
            assert!(!apple_request(&url(input)));
        }
        for input in [
            "about:blank",
            "http://appleid.apple.com/auth/authorize",
            "https://appleid.apple.com:444/auth/authorize",
            "https://user@appleid.apple.com/auth/authorize",
            "https://appleid.apple.com.evil.org/auth/authorize",
            "https://appleid.apple.com@evil.org/auth/authorize",
            "https://accounts.google.com/o/oauth2/v2/auth",
            "https://x.com/i/flow/login",
        ] {
            let target = url(input);
            assert!(!apple_request(&target));
            assert!(!apple_frame(&target, true));
            assert!(!apple_frame(&target, false));
        }
        let frame = url("https://idmsa.apple.com/appleauth/auth/signin");
        assert!(apple_frame(&frame, false));
        assert!(!apple_frame(&frame, true));
    }

    #[test]
    fn verification_cannot_open_google_sign_in_or_run_on_the_timeline() {
        let login = url("https://x.com/i/flow/login");
        let challenge = url("https://www.google.com/recaptcha/api2/anchor");
        assert!(verification_frame(&login, &challenge));
        assert!(!allowed(&challenge, true));
        assert!(!verification_frame(&url("https://x.com/home"), &challenge));
        for input in [
            "https://accounts.google.com/o/oauth2/v2/auth",
            "https://accounts.google.com/recaptcha/api2/anchor",
            "https://www.google.com/recaptcha/../signin",
            "https://www.google.com/signin",
            "https://www.google.com.evil.org/recaptcha/api2/anchor",
            "http://www.google.com/recaptcha/api2/anchor",
        ] {
            let target = url(input);
            assert!(!verification_frame(&login, &target));
            assert!(!allowed(&target, true) && !allowed(&target, false));
        }
    }

    #[test]
    fn only_x_can_be_the_main_document() {
        let check = |s: &str, main| {
            NSURL::URLWithString(&NSString::from_str(s)).is_some_and(|url| allowed(&url, main))
        };
        assert!(check("https://x.com/home", true));
        assert!(check("https://challenge.x.com/check", false));
        assert!(!check("https://challenge.x.com/check", true));
        for url in [
            "https://evilx.com",
            "https://x.com.invalid/home",
            "https://x.com@evil.org",
            "http://x.com",
            "https://x.com:8080",
            "file:///tmp/photo",
            "javascript:void(0)",
        ] {
            assert!(!check(url, true) && !check(url, false));
        }
        assert!(!readable("/i/flow/login"));
        assert!(!readable("/i/jf/onboarding/web"));
        assert!(!readable("/account/access"));
        assert!(readable("/accounting/status/123"));
        assert!(readable("/home"));
    }

    #[test]
    fn frame_converts_zoom_and_parent_coordinates() {
        let bounds = NSRect::new(NSPoint::new(10., 25.), NSSize::new(800., 600.));
        let rect = egui::Rect::from_min_max(egui::pos2(20., 40.), egui::pos2(420., 240.));
        let normal = child_frame(rect, 1.25, bounds, false);
        assert_eq!(normal.size, NSSize::new(500., 250.));
        assert_eq!(normal.origin, NSPoint::new(35., 325.));
        assert_eq!(
            child_frame(rect, 1.25, bounds, true).origin,
            NSPoint::new(35., 75.)
        );
    }
}
