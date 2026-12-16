//! Notification mutes belong to the current local library. Counts come
//! from Home, which has no actor identity and must not trigger new reads.
use super::*;

const CAP: usize = 100;

#[derive(Default, Serialize, Deserialize)]
#[serde(from = "Vec<String>")]
pub(crate) struct MutedActivity(Vec<String>);

impl From<Vec<String>> for MutedActivity {
    fn from(values: Vec<String>) -> Self {
        let mut muted = Self::default();
        for value in values {
            if muted.0.len() == CAP {
                break;
            }
            muted.insert(&value);
        }
        muted
    }
}

impl MutedActivity {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn position(&self, handle: &str) -> Result<usize, usize> {
        let fold = |c: u8| c.to_ascii_lowercase();
        self.0
            .binary_search_by(|name| name.bytes().map(fold).cmp(handle.bytes().map(fold)))
    }

    // Do not accept arbitrary data from a restored, user-editable library.
    // Keep only plain X handles, without the @ or any profile URL.
    fn insert(&mut self, handle: &str) -> bool {
        if self.0.len() == CAP
            || handle.len() > 15
            || handle.contains('/')
            || handle.eq_ignore_ascii_case("home")
            || !zitter_api::account::valid_path(&format!("/{handle}"))
        {
            return false;
        }
        let Err(index) = self.position(handle) else {
            return false;
        };
        self.0.insert(index, handle.into());
        true
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn hides(&self, row: &zitter_api::inbox::Notification) -> bool {
        // A Like target usually belongs to the reader. Grouped events and
        // ambiguous bylines have no verified actor. Never infer it from text.
        row.actor
            .as_deref()
            .is_some_and(|name| self.position(name).is_ok())
    }
}

#[cfg(target_os = "macos")]
impl App {
    pub(crate) fn mute_activity(&mut self, actor: &str) {
        let muted = &mut self.store.data.muted_activity;
        if muted.0.len() == CAP {
            self.notify("Unmute someone in Desktop notifications first.");
        } else if !actor.eq_ignore_ascii_case(&self.account.handle) && muted.insert(actor) {
            self.store.save();
            self.notify(format!("Muted notifications from @{actor} in Zitter"));
            self.ctx.request_repaint();
        }
    }

    pub(crate) fn muted_activity_options(&mut self, ui: &mut Ui) {
        use dialogs::{divider, note, row};
        let muted = &mut self.store.data.muted_activity;
        if muted.is_empty() {
            return;
        }
        divider(ui);
        let mut remove = None;
        let owner = Id::new((
            "muted-notifications",
            &self.account.handle,
            &self.account.id,
            &self.x.profile,
        ));
        let title = RichText::new(format!("Muted accounts ({})", muted.0.len()))
            .font(font(15., true))
            .color(tone(ui, INK));
        CollapsingHeader::new(title).id_salt(owner).show(ui, |ui| {
            note(
                ui,
                "These handles are muted in Zitter on this Mac. Group activity, badges and \
                 count alerts can still include them. Your X settings stay unchanged.",
            );
            for (index, handle) in muted.0.iter().enumerate() {
                let r = row(ui, 38.);
                if !ui.is_rect_visible(r) {
                    continue;
                }
                text(
                    ui,
                    r.left(),
                    r.center().y,
                    format!("@{handle}"),
                    15.,
                    false,
                    INK,
                );
                let button = rect(r.right() - 88., r.top() + 3., 88., 32.);
                if ui
                    .push_id((owner, handle), |ui| pill(ui, button, "Unmute", false))
                    .inner
                {
                    remove = Some(index);
                }
            }
        });
        divider(ui);
        if let Some(index) = remove {
            let actor = muted.0.remove(index);
            self.store.save();
            self.notify(format!("Unmuted notifications from @{actor} in Zitter"));
            self.ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restored_mutes_are_case_insensitive_bounded_and_handle_only() {
        let muted: MutedActivity = serde_json::from_str(
            r#"["Ada","ada","Kai","","@other","/home","writer/status/42","home","x y","z🍕","abcdefghijklmnop","BOB","bob"]"#,
        ).unwrap();
        assert_eq!(muted.0, ["Ada", "BOB", "Kai"]);
        assert!(muted.position("aDA").is_ok());
        assert!(muted.position("Ka").is_err());
        assert_eq!(
            serde_json::to_string(&muted).unwrap(),
            r#"["Ada","BOB","Kai"]"#
        );
        let full = MutedActivity::from((0..200).map(|i| format!("name{i}")).collect::<Vec<_>>());
        assert_eq!(full.0.len(), CAP);
    }

    #[test]
    fn notification_mutes_live_in_the_current_library_only() {
        let mut library: Library = serde_json::from_str("{}").unwrap();
        assert!(library.muted_activity.is_empty());
        assert!(
            !serde_json::to_string(&library)
                .unwrap()
                .contains("muted_activity")
        );
        assert!(library.muted_activity.insert("Kai"));
        let saved = serde_json::to_string(&library).unwrap();
        let restored: Library = serde_json::from_str(&saved).unwrap();
        assert!(restored.muted_activity.position("kai").is_ok());
        assert!(restored.filters.muted.is_empty());
        assert!(Store::temporary_account().data.muted_activity.is_empty());
    }
}
