//! WebKit owns all website credentials. The launch record contains only a data
//! store identifier, account binding, scripting preference and cleanup state.
use super::*;
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Owner {
    handle: String,
    id: String,
}
impl Owner {
    fn matches(&self, who: &Author) -> bool {
        self.handle.eq_ignore_ascii_case(&who.handle) && (self.id.is_empty() || self.id == who.id)
    }
}
/// Base access only. Keep the previous on-disk spelling so that older
/// builds interpret a new record as read-only, even when posting is on.
#[derive(Default, Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Scripting {
    #[default]
    #[serde(alias = "interactive")]
    Off,
    #[serde(rename = "read_only")]
    Read,
}
impl Scripting {
    fn disabled(&self) -> bool {
        *self == Self::Off
    }
}

/// Independent, optional features. Existing sign-ins must never inherit
/// additional permissions when a new capability ships.
#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub(crate) struct Extras {
    pub chats: bool,
    pub chat_send: bool,
    pub grok: bool,
    pub bookmarks: bool,
    pub reposts: bool,
    #[serde(rename = "follow_only", alias = "follows")]
    pub follows: bool,
    pub unfollows: bool,
    pub likes: bool,
    pub quotes: bool,
    pub posts: bool,
    pub replies: bool,
    pub photos: bool,
}

impl Extras {
    fn disabled(&self) -> bool {
        *self == Self::default()
    }

    #[cfg(target_os = "macos")]
    fn normalized(mut self) -> Self {
        // Restoring conversation access must never revive a prior Send grant.
        self.chat_send &= self.chats;
        self.photos &= self.posts || self.replies;
        self
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
struct Record {
    profile: String,
    library: String,
    owner: Option<Owner>,
    #[serde(default)]
    erase: bool,
    #[serde(default, skip_serializing_if = "Scripting::disabled")]
    scripting: Scripting,
    // An older bundled permission is never proof of per-action consent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    access_reviewed: bool,
    #[serde(default, skip_serializing_if = "Extras::disabled")]
    extras: Extras,
}

#[derive(Default)]
pub struct Login {
    #[cfg(any(test, target_os = "macos"))]
    pub remember: bool,
    path: Option<PathBuf>,
    record: Option<Record>,
    #[cfg(target_os = "macos")]
    permission: Scripting,
    #[cfg(target_os = "macos")]
    pub(crate) extras: Extras,
    lease: Option<fs::File>,
    clearing: Option<ResultRx<()>>,
    pub fault: Option<String>,
    // A short grace period for WebKit's asynchronous cookie writes, only
    // when a user quits immediately after first sign-in or reauthentication.
    saving_until: Option<Instant>,
    #[cfg(target_os = "macos")]
    pub(crate) closing: bool,
    reauth: bool,
}

#[derive(Default, Copy, Clone)]
pub enum Launch {
    #[default]
    Home,
    Analytics,
    Grok,
    #[cfg(target_os = "macos")]
    Service(actions::Service),
    Alerts,
    #[cfg(target_os = "macos")]
    CheckPost,
    #[cfg(target_os = "macos")]
    CheckReply,
    #[cfg(target_os = "macos")]
    CheckProfile,
    Compose,
    Prompt,
}
impl Launch {
    pub fn read() -> Self {
        std::env::args()
            .find_map(|s| match s.as_str() {
                "--notifications" => Some(Self::Alerts),
                "--analytics" => Some(Self::Analytics),
                "--grok" => Some(Self::Grok),
                "--compose" => Some(Self::Compose),
                "--prompt" => Some(Self::Prompt),
                _ => None,
            })
            .unwrap_or_default()
    }
}

impl Login {
    #[cfg(target_os = "macos")]
    pub fn open() -> Self {
        let Some(root) = Store::root() else {
            return Self {
                fault: Some("No local settings folder. Sign in privately for this session.".into()),
                ..Self::default()
            };
        };
        match Self::load(root.join("login.json")) {
            Ok(login) => login,
            Err(error) => Self {
                fault: Some(error),
                ..Self::default()
            },
        }
    }
    #[cfg(any(target_os = "macos", test))]
    fn load(path: PathBuf) -> Result<Self, String> {
        let read = || -> Result<Option<Record>, ()> {
            match fs::symlink_metadata(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Ok(meta) if meta.is_file() && meta.len() <= 4096 => (),
                _ => return Err(()),
            }
            let rec: Record =
                serde_json::from_slice(&fs::read(&path).map_err(|_| ())?).map_err(|_| ())?;
            #[cfg(target_os = "macos")]
            if !webkit::Surface::valid_profile(&rec.profile)
                || !webkit::Surface::valid_profile(&rec.library)
            {
                return Err(());
            }
            if [&rec.profile, &rec.library].into_iter().any(|id| {
                id == "00000000-0000-0000-0000-000000000000"
                    || id.len() != 36
                    || !id.bytes().enumerate().all(|(n, c)| {
                        if matches!(n, 8 | 13 | 18 | 23) {
                            c == b'-'
                        } else {
                            c.is_ascii_hexdigit()
                        }
                    })
            }) || rec.owner.as_ref().is_some_and(|o| {
                reader::handles(&o.handle).ok().as_deref() != Some(std::slice::from_ref(&o.handle))
                    || (!o.id.is_empty()
                        && (o.id.len() > 20 || !o.id.chars().all(|c| c.is_ascii_digit())))
            }) {
                return Err(());
            }
            Ok(Some(rec))
        };
        let record=read().map_err(|_|"Couldn’t read the saved login. The file was left untouched. Private sign-in is available.")?;
        Ok(Self {
            remember: true,
            path: Some(path),
            #[cfg(target_os = "macos")]
            permission: record
                .as_ref()
                .filter(|r| r.access_reviewed && !r.erase && r.owner.is_some())
                .map_or(Scripting::Off, |r| r.scripting),
            #[cfg(target_os = "macos")]
            extras: record
                .as_ref()
                .filter(|r| {
                    r.access_reviewed
                        && !r.erase
                        && r.owner.is_some()
                        && r.scripting != Scripting::Off
                })
                .map_or_else(Extras::default, |r| r.extras.normalized()),
            record,
            ..Self::default()
        })
    }
    #[cfg(any(test, target_os = "macos"))]
    pub fn saving(&self) -> Option<Duration> {
        self.saving_until?.checked_duration_since(Instant::now())
    }
    #[cfg(target_os = "macos")]
    pub fn reauthenticating(&mut self) {
        self.reauth = true;
    }
    #[cfg(target_os = "macos")]
    pub fn can_save(&self) -> bool {
        self.path.is_some()
    }
    #[cfg(any(test, target_os = "macos"))]
    pub fn profile(&self) -> Option<&str> {
        self.record
            .as_ref()
            .filter(|r| !r.erase)
            .map(|r| r.profile.as_str())
    }
    #[cfg(target_os = "macos")]
    pub(crate) fn scripting_allowed(&self) -> bool {
        self.permission != Scripting::Off && !self.erasing() && !self.clearing()
    }
    #[cfg(all(test, target_os = "macos"))]
    pub(crate) fn grant_for_test(&mut self, actions: bool) {
        self.permission = Scripting::Read;
        self.extras.posts = actions;
        self.extras.replies = actions;
        self.extras.likes = actions;
        self.extras.quotes = actions;
    }
    #[cfg(target_os = "macos")]
    pub(super) fn set_scripting(&mut self, choice: Scripting) -> Result<(), String> {
        self.set_permissions(choice, self.extras)
    }
    #[cfg(target_os = "macos")]
    pub(super) fn set_permissions(
        &mut self,
        choice: Scripting,
        mut extras: Extras,
    ) -> Result<(), String> {
        if choice == Scripting::Off {
            extras = Extras::default();
        }
        extras = extras.normalized();
        self.extras.chats &= extras.chats;
        self.extras.chat_send &= extras.chat_send;
        self.extras.grok &= extras.grok;
        self.extras.bookmarks &= extras.bookmarks;
        self.extras.reposts &= extras.reposts;
        self.extras.follows &= extras.follows;
        self.extras.unfollows &= extras.unfollows;
        self.extras.likes &= extras.likes;
        self.extras.posts &= extras.posts;
        self.extras.replies &= extras.replies;
        self.extras.quotes &= extras.quotes;
        self.extras.photos &= extras.photos;
        // Restrictions apply in memory even when the file can't be updated.
        // Never expand permissions if the saved profile changed or is busy.
        self.permission = self.permission.min(choice);
        if self.erasing() || self.clearing() {
            return Err("Wait for the previous login to finish clearing.".into());
        }
        if self.remembered() {
            self.claim()?;
            if let Some(mut rec) = self.record.clone()
                && (!rec.access_reviewed || rec.scripting != choice || rec.extras != extras)
            {
                rec.access_reviewed = true;
                rec.scripting = choice;
                rec.extras = extras;
                self.save(rec)?;
            }
        }
        // For a new login, persist only after X confirms its owner. A private
        // session never writes these choices to an account library or demo.
        self.permission = choice;
        self.extras = extras;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    pub(super) fn clear_unbound_permission(&mut self) {
        if !self.remembered() {
            self.permission = Scripting::Off;
            self.extras = Extras::default();
        }
    }
    pub fn remembered(&self) -> bool {
        self.record
            .as_ref()
            .is_some_and(|r| !r.erase && r.owner.is_some())
    }
    pub fn erasing(&self) -> bool {
        self.record.as_ref().is_some_and(|r| r.erase)
    }
    pub fn clearing(&self) -> bool {
        self.clearing.is_some()
    }
    // Never let a second instance mistake an unfinished sign-in for an
    // abandoned profile. Use a separate inode because login.json is replaced
    // atomically. The OS releases this lock even if the application crashes.
    #[cfg(any(target_os = "macos", test))]
    fn claim(&mut self) -> Result<(), String> {
        if self.lease.is_some() {
            return Ok(());
        }
        let path = self.path.as_ref().ok_or("No writable login directory.")?;
        let lease_path = path.with_file_name("login.lock");
        let failure = "Zitter could not reserve the login on this Mac.";
        fs::create_dir_all(path.parent().ok_or(failure)?).map_err(|_| failure)?;
        if lease_path.symlink_metadata().is_ok_and(|m| !m.is_file()) {
            return Err(failure.into());
        }
        let mut options = fs::OpenOptions::new();
        options.create(true).read(true).write(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(lease_path).map_err(|_| failure)?;
        file.try_lock()
            .map_err(|_| "Another Zitter window is using this login. Close it and try again.")?;
        if Self::load(path.to_owned())?.record != self.record {
            return Err(
                "The saved login changed in another window. Reopen Zitter before continuing."
                    .into(),
            );
        }
        self.lease = Some(file);
        Ok(())
    }

    fn save(&mut self, next: Record) -> Result<(), String> {
        let path = self
            .path
            .as_ref()
            .ok_or("Persistent login is unavailable in this window.")?;
        model::write_private(path, &next)
            .map_err(|e| format!("Couldn’t save login preferences. {e}"))?;
        self.record = Some(next);
        Ok(())
    }
    #[cfg(target_os = "macos")]
    fn prepare(&mut self) -> Result<(), String> {
        if !self.scripting_allowed() {
            return Err("Choose whether to allow website scripting before connecting.".into());
        }
        if self.erasing() {
            return Err("Finish removing the previous sign-in first.".into());
        }
        if self.remember || self.record.is_some() {
            self.claim()?;
        }
        if self.remember && self.record.is_none() {
            self.save(Record {
                profile: webkit::Surface::new_profile(),
                // Older macOS versions reuse the app's WebKit store. Never
                // reuse a handle-only library after sign-out or account changes.
                library: objc2_foundation::NSUUID::UUID()
                    .UUIDString()
                    .to_string()
                    .to_ascii_lowercase(),
                ..Default::default()
            })?;
        }
        Ok(())
    }
    /// Only bind the current WebKit profile after X actually rendered its
    /// signed-in Home page. Never load somebody else's local library on launch.
    pub fn accept(&mut self, who: &Author, active: Option<&str>) -> Result<Store, String> {
        if active.is_none() {
            return if who.id.is_empty() {
                Ok(Store::temporary_account())
            } else {
                Store::for_account(&who.id)
            };
        }
        let mut rec = self
            .record
            .clone()
            .filter(|r| !r.erase && Some(r.profile.as_str()) == active)
            .ok_or("The login changed. Close the panel and try again.")?;
        if rec.owner.as_ref().is_some_and(|o| !o.matches(who)) {
            return Err("This X account doesn’t match the saved login. Close this panel and choose Forget login before switching accounts.".into());
        }
        // Some X layouts omit the numeric ID. Keep this library isolated
        // behind a separate UUID and its verified account binding.
        let owner = rec.owner.get_or_insert_with(|| Owner {
            handle: who.handle.clone(),
            id: who.id.clone(),
        });
        let store = if owner.id.is_empty() {
            let path = self
                .path
                .as_ref()
                .ok_or("Login folder unavailable.")?
                .with_file_name(format!("profile-{}.json", rec.library));
            if path.symlink_metadata().is_ok_and(|meta| !meta.is_file()) {
                return Err("This account’s library must be a regular file.".into());
            }
            let store = Store::from_path(path, false);
            if let Some(err) = store.error.as_ref() {
                return Err(err.clone());
            }
            store
        } else {
            Store::for_account(&owner.id)?
        };
        let first = !self.remembered();
        if first {
            #[cfg(target_os = "macos")]
            {
                rec.access_reviewed = self.scripting_allowed();
                rec.scripting = self.permission;
                rec.extras = self.extras;
            }
            self.save(rec)?;
        }
        if first || self.reauth {
            self.saving_until = Some(Instant::now() + Duration::from_secs(6));
            self.reauth = false;
        }
        Ok(store)
    }
    fn mark_erasing(&mut self) -> Result<Option<String>, String> {
        self.saving_until = None;
        self.reauth = false;
        let Some(mut rec) = self.record.clone() else {
            #[cfg(target_os = "macos")]
            {
                self.permission = Scripting::Off;
                self.extras = Extras::default();
            }
            return Ok(None);
        };
        #[cfg(any(target_os = "macos", test))]
        self.claim()?;
        let id = rec.profile.clone();
        if !rec.erase {
            rec.erase = true;
            rec.scripting = Scripting::Off;
            rec.extras = Extras::default();
            self.save(rec)?;
        }
        #[cfg(target_os = "macos")]
        {
            self.permission = Scripting::Off;
            self.extras = Extras::default();
        }
        Ok(Some(id))
    }
    fn complete_erasure(&mut self, result: Result<(), String>) -> Result<(), String> {
        result?;
        if !self.erasing() {
            return Err("Login cleanup was interrupted.".into());
        }
        if let Some(path) = self.path.as_ref() {
            fs::remove_file(path)
                .or_else(|e| {
                    if e.kind() == std::io::ErrorKind::NotFound {
                        Ok(())
                    } else {
                        Err(e)
                    }
                })
                .map_err(|e| format!("Couldn’t clear the login record. {e}"))?;
        }
        self.record = None;
        self.lease = None;
        self.fault = None;
        Ok(())
    }
}
impl App {
    #[cfg(target_os = "macos")]
    pub(crate) fn finishing_sign_in(&mut self, ctx: &Context) -> bool {
        // No blocking sleep on the main thread. WebKit and the AppKit event
        // loop must stay alive while the website store commits a fresh login.
        if ctx.input(|i| i.viewport().close_requested()) && self.login.saving().is_some() {
            self.login.closing = true;
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        if !self.login.closing {
            return false;
        }
        let Some(time) = self.login.saving() else {
            self.login.closing = false;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return true;
        };
        if let Some(web) = &self.x.surface {
            web.hide();
        }
        CentralPanel::default()
            .frame(Frame::NONE.fill(ctx.style().visuals.panel_fill))
            .show(ctx, |ui| {
                let c = ui.max_rect().center();
                brand(ui, c - vec2(0., 70.), 36.);
                centered(
                    ui,
                    c - vec2(0., 18.),
                    "Saving your X sign-in",
                    22.,
                    true,
                    INK,
                );
                centered(
                    ui,
                    c + vec2(0., 15.),
                    "Zitter will close in a few seconds.",
                    15.,
                    false,
                    GREY,
                );
                if pill(
                    ui,
                    Rect::from_center_size(c + vec2(0., 72.), vec2(157., 42.)),
                    "Keep open",
                    false,
                ) || ctx.input(|i| i.key_pressed(Key::Escape))
                {
                    self.login.closing = false;
                    ctx.request_repaint();
                }
            });
        ctx.request_repaint_after(time);
        true
    }

    pub(crate) fn launch_destination(&mut self) {
        match std::mem::take(&mut self.launch) {
            Launch::Home => (),
            #[cfg(target_os = "macos")]
            Launch::CheckPost => self.check_home_post(false),
            #[cfg(target_os = "macos")]
            Launch::CheckReply => self.check_home_post(true),
            #[cfg(target_os = "macos")]
            Launch::CheckProfile => {
                if self.signed_in() && self.login.scripting_allowed() && !self.alerts.suspended() {
                    self.navigate(View::Profile);
                }
            }
            Launch::Alerts => self.show_alert_settings(),
            #[cfg(target_os = "macos")]
            Launch::Service(s) => self.service(s, None),
            Launch::Grok => self.service(actions::Service::Grok, None),
            Launch::Prompt => self.workspace(Desk::Prompt),
            Launch::Analytics => self.workspace(Desk::Analytics),
            Launch::Compose => self.edit(self.new_draft()),
        }
    }
    #[cfg(target_os = "macos")]
    pub(crate) fn begin_sign_in(&mut self) {
        self.start_auth(false);
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn start_auth(&mut self, reset: bool) {
        if !self.login.scripting_allowed() {
            self.request_script_consent(reset);
            return;
        }
        let resuming = self.login.profile().is_some();
        if let Err(error) = self.login.prepare() {
            self.error = Some(error);
            return;
        }
        let url = if reset {
            "https://x.com/i/flow/password_reset"
        } else if resuming {
            actions::HOME
        } else {
            actions::SIGN_IN
        };
        let destination = self.launch;
        self.open_account(Pane::SignIn, Ok(url.to_owned()));
        self.launch = destination;
    }
    pub(crate) fn forget_login(&mut self) {
        if self.login.clearing() {
            return;
        }
        // Write a durable tombstone *before* detaching WebKit. If the app quits
        // during asynchronous cleanup, the next launch retries instead of restoring.
        let profile = match self.login.mark_erasing() {
            Ok(id) => id,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        self.check_session = false;
        self.preview_pending = false;
        self.alerts.reset();
        self.launch = Launch::Home;
        self.x = AccountView::default();
        if self.signed_in() {
            self.switch(None, demo_user(), Vec::new());
            #[cfg(target_os = "macos")]
            {
                self.welcome = Some(Default::default());
            }
        }
        self.close_dialog();
        if let Some(profile) = profile {
            #[cfg(target_os = "macos")]
            {
                let (tx, rx) = mpsc::sync_channel(1);
                self.login.clearing = Some(rx);
                let ctx = self.ctx.clone();
                webkit::Surface::forget(&profile, move |result| {
                    let _ = tx.send(result);
                    ctx.request_repaint();
                });
                self.notify("Removing the saved X login…");
            }
            #[cfg(not(target_os = "macos"))]
            let _ = profile;
        } else {
            self.notify("Disconnected from X");
        }
    }
    pub(crate) fn poll_login(&mut self) {
        let Some(rx) = &self.login.clearing else {
            return;
        };
        let res = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {
                self.ctx.request_repaint_after(Duration::from_millis(250));
                return;
            }
            Err(_) => Err("WebKit stopped before it could clear this login.".into()),
            Ok(res) => res,
        };
        self.login.clearing = None;
        match self.login.complete_erasure(res) {
            Ok(()) => self.notify("X login removed from this Mac"),
            Err(e) => {
                self.login.fault = Some(e.clone());
                self.error = Some(e);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const LIBRARY: &str = "85d3a2d2-f6fc-49d9-9400-0d6508982289";
    const PROFILE: &str = "34cc60b2-6b7c-4c32-bf2a-51a7db0ae34e";
    fn root() -> PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        std::env::temp_dir().join(format!(
            "zitter-session-{}-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ))
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn existing_chat_access_does_not_grant_sending_and_revocation_survives_restart() {
        let dir = root();
        let path = dir.join("login.json");
        let old = serde_json::json!({
            "profile": PROFILE, "library": LIBRARY, "scripting": "read_only",
            "owner": {"id":"", "handle":"alexm"}, "access_reviewed": true,
            "extras": {"chats":true, "bookmarks":true, "grok":true}
        });
        model::write_private(&path, &old).unwrap();
        let mut login = Login::load(path.clone()).unwrap();
        assert!(login.extras.chats && !login.extras.chat_send);
        assert!(login.extras.grok && login.extras.bookmarks);
        let enabled = Extras {
            chat_send: true,
            ..login.extras
        };
        login.set_permissions(Scripting::Read, enabled).unwrap();
        drop(login);
        let mut login = Login::load(path.clone()).unwrap();
        assert_eq!(login.extras, enabled);
        // Even a stale caller supplying chat_send=true cannot keep Send
        // enabled when turning conversation access off.
        let disabled = Extras {
            chats: false,
            ..enabled
        };
        login.set_permissions(Scripting::Read, disabled).unwrap();
        assert!(!login.extras.chats && !login.extras.chat_send);
        drop(login);
        let login = Login::load(path.clone()).unwrap();
        assert!(!login.extras.chats && !login.extras.chat_send);
        assert!(login.extras.grok && login.extras.bookmarks);
        drop(login);
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn scripting_is_bound_to_one_verified_login_and_revocation_preserves_it() {
        let dir = root();
        let path = dir.join("login.json");
        let mut login = Login::load(path.clone()).unwrap();
        assert!(login.prepare().is_err());
        assert!(!path.exists());
        login.set_scripting(Scripting::Read).unwrap();
        login
            .save(Record {
                profile: PROFILE.into(),
                library: LIBRARY.into(),
                ..Default::default()
            })
            .unwrap();
        // A cancelled or interrupted sign-in has not established an owner.
        assert!(!Login::load(path.clone()).unwrap().scripting_allowed());
        let mut owner = demo_user();
        owner.id.clear();
        login.accept(&owner, Some(PROFILE)).unwrap();
        drop(login);
        let mut restored = Login::load(path.clone()).unwrap();
        assert!(restored.scripting_allowed());
        assert_eq!(restored.extras, Extras::default());
        let extras = Extras {
            reposts: true,
            posts: true,
            photos: true,
            ..Default::default()
        };
        restored.set_permissions(Scripting::Read, extras).unwrap();
        drop(restored);
        let mut restored = Login::load(path.clone()).unwrap();
        assert!(restored.scripting_allowed());
        assert_eq!(restored.extras, extras);
        let extras = Extras {
            reposts: true,
            ..Default::default()
        };
        restored.set_permissions(Scripting::Read, extras).unwrap();
        drop(restored);
        let mut restored = Login::load(path.clone()).unwrap();
        assert!(restored.scripting_allowed() && !restored.extras.posts);
        assert_eq!(restored.extras, extras);
        restored.set_scripting(Scripting::Off).unwrap();
        drop(restored);
        let mut off = Login::load(path.clone()).unwrap();
        assert_eq!(off.profile(), Some(PROFILE));
        assert!(off.remembered() && !off.scripting_allowed());
        assert_eq!(off.extras, Extras::default());
        assert!(off.prepare().is_err());
        off.set_scripting(Scripting::Read).unwrap();
        off.mark_erasing().unwrap();
        assert!(!off.scripting_allowed());
        assert!(!Login::load(path.clone()).unwrap().scripting_allowed());
        off.complete_erasure(Ok(())).unwrap();
        assert!(!Login::load(path).unwrap().scripting_allowed());
        drop(off);
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn upgrade_requires_one_review_and_relaunch_restores_only_explicit_choices() {
        for legacy in ["read_only", "interactive"] {
            let dir = root();
            let path = dir.join("login.json");
            let old = serde_json::json!({
                "profile": PROFILE, "library": LIBRARY, "scripting": legacy,
                "owner": {"id":"", "handle":"alexm"},
                "extras": {"follows":true, "reposts":true, "photos":true, "chats":true}
            });
            model::write_private(&path, &old).unwrap();
            let ctx = Context::default();
            let mut app =
                App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
            app.login = Login::load(path.clone()).unwrap();
            app.begin_sign_in();
            assert!(app.login.remembered() && !app.login.scripting_allowed());
            assert_eq!(app.login.extras, Extras::default());
            assert!(
                matches!(app.welcome, Some(welcome::Welcome::Consent {read:false, extras, ..}) if extras == Extras::default())
            );
            assert!(app.x.pane.is_none() && app.x.surface.is_none());
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&fs::read(&path).unwrap()).unwrap(),
                old
            );
            let choices = Extras {
                follows: true,
                quotes: true,
                ..Default::default()
            };
            app.login.set_permissions(Scripting::Read, choices).unwrap();
            drop(app);
            let mut restored = Login::load(path.clone()).unwrap();
            assert!(restored.remembered() && restored.scripting_allowed());
            assert_eq!(restored.profile(), Some(PROFILE));
            assert_eq!(restored.extras, choices);
            let record = restored.record.as_ref().unwrap();
            assert_eq!(record.library, LIBRARY);
            let stored = serde_json::to_value(record).unwrap();
            assert_eq!(stored["scripting"], "read_only");
            assert!(stored["extras"].get("follows").is_none());
            restored
                .set_permissions(Scripting::Read, Extras::default())
                .unwrap();
            drop(restored);
            let read_only = Login::load(path).unwrap();
            assert!(read_only.scripting_allowed());
            assert_eq!(read_only.extras, Extras::default());
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn older_login_requires_consent_and_cannot_be_enabled_by_a_second_instance() {
        let dir = root();
        let path = dir.join("login.json");
        let mut owner = Login::load(path.clone()).unwrap();
        owner
            .save(Record {
                profile: PROFILE.into(),
                library: LIBRARY.into(),
                owner: Some(Owner {
                    handle: "alexm".into(),
                    id: String::new(),
                }),
                ..Default::default()
            })
            .unwrap();
        owner.claim().unwrap();
        let ctx = Context::default();
        let mut app =
            App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
        app.login = Login::load(path.clone()).unwrap();
        app.check_session = true;
        app.preview_pending = true;
        app.begin_sign_in();
        assert!(matches!(
            app.welcome,
            Some(welcome::Welcome::Consent { read: false, .. })
        ));
        assert!(app.x.pane.is_none() && app.x.surface.is_none());
        assert!(app.login.set_scripting(Scripting::Read).is_err());
        assert!(!app.login.scripting_allowed());
        drop(owner);
        app.login.set_scripting(Scripting::Read).unwrap();
        app.begin_sign_in();
        assert_eq!(app.x.pane, Some(Pane::SignIn));
        assert!(app.x.surface.is_none() && !app.allow_posts());
        drop(app);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn remembered_login_survives_relaunch_rejects_switch_and_never_saves_secrets() {
        let dir = root();
        let path = dir.join("login.json");
        let mut state = Login::load(path.clone()).unwrap();
        assert!(state.remember && state.profile().is_none());
        state
            .save(Record {
                profile: PROFILE.into(),
                library: LIBRARY.into(),
                ..Default::default()
            })
            .unwrap();
        let mut who = demo_user();
        who.id.clear();
        let mut lib = state.accept(&who, Some(PROFILE)).unwrap();
        assert!(
            state
                .saving()
                .is_some_and(|wait| wait <= Duration::from_secs(6))
        );
        lib.data.quick = "unsent work".into();
        lib.save();
        let mut reopened = Login::load(path.clone()).unwrap();
        assert!(reopened.remembered());
        let found = reopened.accept(&who, Some(PROFILE)).unwrap();
        assert_eq!(found.data.quick, "unsent work");
        assert!(
            reopened.saving().is_none(),
            "Restoring an existing account should never delay closing"
        );
        who.handle = "someone_else".into();
        assert!(reopened.accept(&who, Some(PROFILE)).is_err());
        let value = fs::read_to_string(&path).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&value).unwrap(),
            serde_json::json!({"profile":PROFILE,"library":LIBRARY,"owner":{"id":"","handle":"alexm"},"erase":false})
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
        }
        reopened.mark_erasing().unwrap();
        drop(reopened);
        let mut interrupted = Login::load(path.clone()).unwrap();
        assert!(interrupted.erasing() && interrupted.profile().is_none());
        assert!(interrupted.complete_erasure(Err("busy".into())).is_err());
        assert!(interrupted.erasing());
        interrupted.complete_erasure(Ok(())).unwrap();
        assert!(Login::load(path).unwrap().profile().is_none());
        fs::remove_dir_all(dir).unwrap();
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn closing_during_a_new_webkit_session_can_be_cancelled_and_resumes_after_grace() {
        let ctx = Context::default();
        let mut window =
            App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
        window.login.saving_until = Some(Instant::now() + Duration::from_secs(6));
        let mut raw = RawInput::default();
        raw.viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .events
            .push(ViewportEvent::Close);
        let output = ctx.run(raw, |ctx| {
            assert!(window.finishing_sign_in(ctx));
        });
        assert!(
            output.viewport_output[&ViewportId::ROOT]
                .commands
                .contains(&ViewportCommand::CancelClose)
        );
        assert!(window.login.closing);
        window.login.saving_until = Some(Instant::now() - Duration::from_secs(1));
        let output = ctx.run(Default::default(), |ctx| {
            window.finishing_sign_in(ctx);
        });
        assert!(
            output.viewport_output[&ViewportId::ROOT]
                .commands
                .contains(&ViewportCommand::Close)
        );
        assert!(!window.login.closing);
    }

    #[test]
    fn another_instance_cannot_clear_a_login_in_progress_or_replace_the_owner() {
        let dir = root();
        let path = dir.join("login.json");
        let mut first = Login::load(path.clone()).unwrap();
        let mut stale = Login::load(path.clone()).unwrap();
        first.claim().unwrap();
        first
            .save(Record {
                profile: PROFILE.into(),
                library: LIBRARY.into(),
                ..Default::default()
            })
            .unwrap();
        let mut second = Login::load(path.clone()).unwrap();
        assert!(second.mark_erasing().is_err());
        assert!(stale.claim().is_err());
        drop(first);
        assert!(stale.claim().is_err());
        second.claim().unwrap();
        assert_eq!(second.profile(), Some(PROFILE));
        second.mark_erasing().unwrap();
        second.complete_erasure(Ok(())).unwrap();
        stale.claim().unwrap();
        drop(stale);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn invalid_login_files_are_never_opened_as_webkit_profiles() {
        let dir = root();
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("login.json");
        for bad in [
            r#"{"profile":"../../other"}"#,
            r#"{"profile":"00000000-0000-0000-0000-000000000000","owner":null,"erase":false}"#,
        ] {
            fs::write(&path, bad).unwrap();
            assert!(Login::load(path.clone()).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), bad);
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
