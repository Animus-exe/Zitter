//! One profile observed on X. Requests and protected profiles are read-only.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Available,
    Following,
    Requested,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Control {
    pub state: State,
    pub protected: bool,
    pub id: Option<String>,
}

impl Control {
    pub(crate) fn parse(value: &Value) -> Option<Self> {
        let control: Self = serde_json::from_value(value.clone()).ok()?;
        if let Some(id) = control.id.as_deref()
            && (id.is_empty()
                || id.len() > 20
                || id.starts_with('0')
                || !id.bytes().all(|c| c.is_ascii_digit()))
        {
            return None;
        }
        Some(control)
    }

    pub fn actionable(&self) -> bool {
        !self.protected && self.state != State::Requested
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Inspect,
    Activate,
    Confirm,
    Check,
}

/// Build one operation for a verified profile. Inspection and read-back have
/// no activation code. Never use a timer to initiate Activate or Confirm.
pub fn script(
    account: &crate::Author,
    target: &crate::Author,
    initial: &Control,
    step: Step,
) -> Result<String, String> {
    if !initial.actionable()
        || target.handle.contains('/')
        || target.handle.eq_ignore_ascii_case("home")
        || target.handle.eq_ignore_ascii_case(&account.handle)
        || !crate::account::valid_path(&format!("/{}", target.handle))
        || target.name.trim().is_empty()
        || target.name.chars().count() > 128
        || target.name.chars().any(char::is_control)
        || initial
            .id
            .as_ref()
            .is_some_and(|id| id == &account.id || !target.id.is_empty() && *id != target.id)
        || Control::parse(&serde_json::json!(initial)).is_none()
        || step == Step::Confirm && initial.state != State::Following
    {
        return Err("Choose an available public profile on X.".into());
    }
    let activation = match step {
        Step::Activate => "previous.phase = 'sent'; node.click(); return 'pressed';",
        Step::Confirm => {
            "if (!confirm) return 'unavailable'; previous.phase = 'confirmed'; confirm.click(); return 'pressed';"
        }
        Step::Inspect | Step::Check => "return 'unavailable';",
    };
    let operation = [
        include_str!("follow_control.js"),
        include_str!("emoji.js"),
        include_str!("rich_text.js"),
        include_str!("profile.js"),
        include_str!("follow.js"),
        activation,
    ]
    .concat();
    crate::manual::control(
        &account.handle,
        &account.id,
        serde_json::json!({"target":target.handle,"name":target.name,"initial":initial,"step":step}),
        &operation,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{account::parse_snapshot, reader};
    use serde_json::json;

    #[test]
    fn header_state_is_scoped_to_a_different_verified_profile() {
        let mut page = json!({
            "path":"/writer", "posts":[], "account":{"handle":"reader"},
            "profile":{"handle":"writer","follow":{"state":"following","protected":false,"id":"81"}}
        });
        let read = |page: &Value| {
            parse_snapshot(&page.to_string())
                .unwrap()
                .profile
                .unwrap()
                .follow
        };
        let control = read(&page).unwrap();
        assert_eq!(control.state, State::Following);
        assert!(control.actionable());
        page["account"]["handle"] = json!("writer");
        assert!(read(&page).is_none());
        page["account"]["handle"] = json!("reader");
        for invalid in [
            json!({"state":"following","protected":false,"id":"../81"}),
            json!({"state":"yes","protected":false}),
            json!({"state":"available"}),
        ] {
            page["profile"]["follow"] = invalid;
            assert!(read(&page).is_none());
        }
    }

    #[test]
    fn scripts_require_one_other_public_profile_and_explicit_activation() {
        let mut owner = reader::public_profile("reader");
        owner.id = "42".into();
        let mut writer = reader::public_profile("writer");
        writer.id = "81".into();
        writer.name = "A \"quoted\" name".into();
        let mut control = Control {
            state: State::Available,
            protected: false,
            id: Some("81".into()),
        };
        for step in [Step::Inspect, Step::Check] {
            let code = script(&owner, &writer, &control, step).unwrap();
            assert!(!code.contains(".click("));
            assert!(code.contains("identifyOwner()"));
            assert!(!code.contains("fetch("));
        }
        assert_eq!(
            script(&owner, &writer, &control, Step::Activate)
                .unwrap()
                .matches(".click(")
                .count(),
            1
        );
        assert!(script(&owner, &writer, &control, Step::Confirm).is_err());
        assert!(script(&owner, &owner, &control, Step::Activate).is_err());
        control.protected = true;
        assert!(script(&owner, &writer, &control, Step::Activate).is_err());
        control.protected = false;
        control.state = State::Requested;
        assert!(script(&owner, &writer, &control, Step::Activate).is_err());
        control.state = State::Following;
        assert_eq!(
            script(&owner, &writer, &control, Step::Confirm)
                .unwrap()
                .matches(".click(")
                .count(),
            1
        );
        control.id = Some("42".into());
        assert!(script(&owner, &writer, &control, Step::Activate).is_err());
    }
}
