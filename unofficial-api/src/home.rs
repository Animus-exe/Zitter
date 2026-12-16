//! Native controls for the mounted Home timeline. Recheck both the signed-in
//! reader and the paired Home tabs before acting on an explicit selection.

/// A zero count means that X offers new posts without an exact total. Only
/// accept the observer's canonical decimal format, never page-supplied text.
pub fn available(state: &str) -> Option<usize> {
    let digits = state.strip_prefix("available:")?;
    if !(1..=4).contains(&digits.len())
        || (digits.len() > 1 && digits.starts_with('0'))
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    digits.parse().ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    ForYou,
    Following,
}

/// Fixed, read-only readiness check for the active Home switcher.
/// No label, account details or page data are returned.
pub fn inspect_tabs(handle: &str, owner: &str) -> Result<String, String> {
    crate::manual::control(
        handle,
        owner,
        serde_json::json!({}),
        concat!(
            include_str!("home_tabs.js"),
            include_str!("home_inspect.js"),
            r#"
        if (location.pathname !== '/home' || location.search || location.hash ||
            dialogs.length || main.length !== 1) return 'mismatch';
        const tabs = homeTabs(main[0]);
        const pair = pairedTabs(tabs);
        if (pair) return 'paired';
        if (tabs.length === 1) return tabs[0].active ? 'single' : 'inactive';
        if (tabs.length > 1) return 'conflict';
        const nodes = findAll(main[0],'[role="tab"]');
        if (!nodes.length) {
          const tabs = Array.from(main[0].querySelectorAll('[role="tab"]'));
          if (!tabs.length) {
            const external = [...document.querySelectorAll('[role="tab"]')];
            if (!external.length) return inspectHeader(main[0]);
            const labels = external.filter(n => ['for you','following'].includes(tabName(n)));
            if (!labels.length) {
              if (external.every(n => !homeLabel(n.innerText) && !homeLabel(n.getAttribute('aria-label')))) return 'empty';
              if (external.some(n => ['for you','following'].includes(homeLabel(n.innerText)) ||
                ['for you','following'].includes(homeLabel(n.getAttribute('aria-label'))))) return 'conflict';
              return inspectHeader(main[0]);
            }
            if (labels.filter(visible).length !== 2) return 'visibility';
            if (labels.some(n => visible(n) && n.closest(tabOutside))) return 'outside';
            if (labels.filter(n => visible(n) && n.getAttribute('aria-selected') === 'true').length !== 1) return 'selection';
            if (labels.some(n => visible(n) && !n.closest(tabBar))) return 'ungrouped';
            return 'mounted';
          }
          if (tabs.every(tab => tab.closest('[hidden],[inert],[aria-hidden="true"]'))) return 'disabled';
          if (tabs.some(tab => tab.getClientRects().length && getComputedStyle(tab).visibility === 'visible')) return 'faded';
          return 'hidden';
        }
        if (!nodes.some(el => el.getAttribute('aria-selected') === 'true')) return 'pending';
        return inspectHeader(main[0]);
        "#
        ),
    )
}

impl Tab {
    pub fn title(self) -> &'static str {
        match self {
            Self::ForYou => "For you",
            Self::Following => "Following",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        [Self::ForYou, Self::Following]
            .into_iter()
            .find(|item| label.trim().eq_ignore_ascii_case(item.title()))
    }

    /// With `None`, look for the current tab's new-posts button without
    /// changing the feed. A subsequent `Some(count)` is for one user click
    /// only. Treat "revealed" as an activation, not a successful refresh.
    /// Check a fresh account snapshot for the owner, tab and new post IDs.
    /// Never replay a reveal, even if the callback is lost.
    pub fn updates(
        self,
        handle: &str,
        owner: &str,
        reveal: Option<usize>,
    ) -> Result<String, String> {
        self.update_script(handle, owner, reveal, None)
    }

    /// A matching top byline and no reveal control means the existing
    /// timeline has no new prefix. No post bodies are needed in this case.
    pub fn updates_since(
        self,
        handle: &str,
        owner: &str,
        first: Option<(&str, &str)>,
    ) -> Result<String, String> {
        let known = first.filter(|(id, author)| {
            !id.is_empty() && crate::manual::check_owner(author, id).is_ok()
        });
        self.update_script(handle, owner, None, known)
    }

    fn update_script(
        self,
        handle: &str,
        owner: &str,
        reveal: Option<usize>,
        known: Option<(&str, &str)>,
    ) -> Result<String, String> {
        if reveal.is_some_and(|count| count > 9999) {
            return Err("Check Home again for new posts.".into());
        }
        // Keep the activation code out of idle checks entirely.
        let action = if reveal.is_some() {
            r#"
if (!pin || pin.count !== count || request.reveal !== count ||
    pin.name !== active.name || pin.handle !== owner.handle || pin.id !== owner.id ||
    pin.first !== first || !nodes.every(node => pin.nodes.has(node))) return 'mismatch';
button.click();
return 'revealed';
"#
        } else {
            r#"
globalThis[slot] = { name:active.name, handle:owner.handle, id:owner.id,
                     first, count, nodes:new WeakSet(nodes) };
return 'available:' + count;
"#
        };
        crate::manual::control(
            handle,
            owner,
            serde_json::json!({"name":self.title().to_lowercase(),"reveal":reveal,"known":known}),
            &[
                include_str!("home_tabs.js"),
                include_str!("home_updates.js"),
                action,
            ]
            .concat(),
        )
    }

    /// Use on the signed-in Home document. A command that reports "changed"
    /// is final. Subsequent checks must use the read-only account snapshot.
    pub fn selection(self, handle: &str, owner: &str) -> Result<String, String> {
        crate::manual::control(
            handle,
            owner,
            serde_json::json!({"name":self.title().to_lowercase()}),
            concat!(
                include_str!("home_tabs.js"),
                r#"
        if (location.pathname !== '/home' || location.search || location.hash || dialogs.length ||
            main.length !== 1) return 'mismatch';
        const pair = homePair(main[0]);
        if (!pair) {
          // A missing header over established rows is distinct from
          // conflicting labels, a transition or a partial switcher.
          const transition = globalThis[homeChange];
          if ((!transition || transition.settled) && document.readyState !== 'loading' &&
              !main[0].querySelector('[role="tab"]') &&
              !Array.from(document.querySelectorAll('[role="tab"]')).some(n =>
                [tabName(n),homeLabel(n.innerText),homeLabel(n.getAttribute('aria-label'))]
                  .some(label => label === 'for you' || label === 'following')) &&
              Array.from(main[0].querySelectorAll(articleSelector)).some(n =>
                visible(n) && topLevelPost(n) && !transition?.previous.has(n) &&
                postByline(n)?.status?.[2])) return 'unmounted';
          return 'waiting';
        }
        const target = pair.find(tab => tab.name === request.name);
        if (!target) return 'mismatch';
        if (target.active) return 'selected';
        if (globalThis[homeChange]?.name === target.name) return 'waiting';
        const node = target.node;
        const link = node.closest('a[href]');
        if (link && (node !== link || link.href !== location.origin + '/home' || link.target && link.target !== '_self') ||
            node.querySelector('a[href],button,[role="tab"],input,[contenteditable]') ||
            node.matches(':disabled,[aria-disabled="true"]') || node.closest('[aria-disabled="true"],form') ||
            getComputedStyle(node).pointerEvents === 'none') return 'mismatch';
        const rows = [...main[0].querySelectorAll(articleSelector)].filter(visible);
        globalThis[homeChange] = {name:request.name,previous:new WeakSet(rows)};
        node.click();
        return 'changed';
        "#
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_exact_names_and_verified_owners() {
        assert_eq!(Tab::from_label("For You"), Some(Tab::ForYou));
        assert_eq!(Tab::from_label(" following "), Some(Tab::Following));
        for other in ["Popular", "Following (2)", "For you!", ""] {
            assert!(Tab::from_label(other).is_none());
        }
        assert!(Tab::ForYou.selection("settings", "").is_err());
        assert!(Tab::Following.selection("reader", "bad").is_err());
        assert!(Tab::Following.selection("reader", "7").is_ok());
    }

    #[test]
    fn missing_header_is_reported_before_activation_and_only_outside_a_transition() {
        let selection = Tab::Following.selection("reader", "7").unwrap();
        let (before, after) = selection.split_once("return 'unmounted'").unwrap();
        assert!(!before.contains(".click("));
        assert_eq!(after.matches(".click(").count(), 1);
        assert!(before.contains("!transition || transition.settled"));
        assert!(before.contains("!transition?.previous.has(n)"));
        assert!(before.contains("postByline(n)?.status?.[2]"));
        let (read, _) = crate::account::SNAPSHOT
            .split_once("transition.settled = true")
            .unwrap();
        assert!(read.contains("active.name !== transition.name"));
        assert!(read.contains("transition.previous.has(row)"));
        assert!(read.contains("if (transition && posts.length)"));
    }

    #[test]
    fn only_canonical_counts_and_explicit_unknown_totals_are_available() {
        assert_eq!(available("available:0"), Some(0));
        assert_eq!(available("available:1"), Some(1));
        assert_eq!(available("available:9999"), Some(9999));
        for state in [
            "none",
            "account",
            "mismatch",
            "waiting",
            "revealed",
            "available:",
            "available:00",
            "available:01",
            "available:1+",
            "available:+3",
            "available:-1",
            "available:10000",
            "available:1\n",
            "available:two",
            "available:２",
            "available:1:2",
            "Show new posts",
        ] {
            assert_eq!(available(state), None, "{state:?}");
        }
    }

    #[test]
    fn unchanged_check_accepts_only_canonical_byline_pairs_and_never_clicks() {
        let tab = Tab::ForYou;
        let probe = tab
            .updates_since("reader", "7", Some(("9007199254740993", "Writer")))
            .unwrap();
        assert!(probe.contains(r#""known":["9007199254740993","Writer"]"#));
        assert!(probe.contains(r#""reveal":null"#));
        assert!(!probe.contains(".click(") && !probe.contains("fetch("));
        for invalid in [
            ("1", "home"),
            ("", "user"),
            ("01", "user"),
            ("1", "not/a/user"),
        ] {
            let probe = tab.updates_since("reader", "7", Some(invalid)).unwrap();
            assert!(probe.contains(r#""known":null"#));
        }
        assert!(tab.updates_since("settings", "7", None).is_err());
    }

    #[test]
    fn header_inspection_is_read_only_and_scoped_to_the_owner() {
        assert!(inspect_tabs("settings", "").is_err());
        assert!(inspect_tabs("reader", "not-an-id").is_err());
        let script = inspect_tabs("reader", "71").unwrap();
        assert!(script.contains("inspectHeader(main[0])"));
        for operation in [
            ".click(",
            "dispatchEvent(",
            "fetch(",
            ".scrollIntoView(",
            "setTimeout(",
        ] {
            assert!(!script.contains(operation));
        }
    }

    #[test]
    fn idle_checks_exclude_activations_and_reveals_require_a_valid_owner_and_count() {
        for tab in [Tab::ForYou, Tab::Following] {
            for count in [None, Some(0), Some(1), Some(9999)] {
                assert!(tab.updates("home", "", count).is_err());
                assert!(tab.updates("reader", "bad", count).is_err());
                let script = tab.updates("reader", "7", count).unwrap();
                assert_eq!(
                    script.matches(".click(").count(),
                    usize::from(count.is_some())
                );
                assert_eq!(script.contains("return 'available:'"), count.is_none());
                assert!(!script.contains("fetch(") && !script.contains("setTimeout("));
            }
            assert!(tab.updates("reader", "", Some(10_000)).is_err());
            assert!(tab.updates("reader", "", Some(usize::MAX)).is_err());
        }
    }
}
