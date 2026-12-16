use chrono::{Duration, Utc};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    num::NonZeroU64,
    path::{Path, PathBuf},
};
use zitter_api::{Author, Post};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum View {
    Timeline,
    Thread,
    Results,
    Profile,
    Mentions,
    Saved,
    Drafts,
    Feed(usize),
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Sort {
    #[default]
    Following,
    Popular,
    Originals,
    Media,
    ProfileActivity,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    pub id: i64,
    pub body: String,
    pub card: Option<String>,
    pub theme: usize,
    pub brand: String,
    pub reference: Option<Post>,
    pub reply: bool,
    pub quote: bool,
    /// Persisted with this account's text draft immediately before the
    /// final user gesture reaches X. A restart never clears uncertainty.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub publication_pending: bool,
}

impl Draft {
    pub fn blank(brand: String) -> Self {
        Self {
            id: Utc::now().timestamp_micros(),
            brand,
            ..Self::default()
        }
    }
    pub fn is_empty(&self) -> bool {
        self.body.trim().is_empty() && self.card.as_deref().unwrap_or("").trim().is_empty()
    }
    pub fn title(&self) -> &str {
        self.card
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.body)
    }
    pub fn parent(&self) -> Option<&str> {
        self.reference
            .as_ref()
            .filter(|_| self.reply)
            .map(|p| p.id.as_str())
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Feed {
    pub name: String,
    pub terms: String,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Filters {
    pub no_reposts: bool,
    pub no_replies: bool,
    pub no_metrics: bool,
    pub muted: String,
}

#[derive(Serialize, Deserialize)]
pub struct Snapshot {
    pub fetched: chrono::DateTime<Utc>,
    posts: Vec<Post>,
}
impl Snapshot {
    pub fn capture(posts: &[Post]) -> Self {
        Self {
            fetched: Utc::now(),
            posts: posts.iter().take(100).cloned().collect(),
        }
    }
    pub fn restore(&self) -> Vec<Post> {
        if Utc::now() - self.fetched > Duration::days(7) {
            return vec![];
        }
        self.posts.clone()
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    pub handles: Vec<String>,
    pub snapshot: Option<Snapshot>,
    pub restore_reader: bool,
    pub browser_profile: String,
    pub dark: bool,
    #[serde(default = "autoplay_default")]
    pub autoplay_gifs: bool,
    pub notices: crate::notifications::Preferences,
    #[serde(skip_serializing_if = "crate::notifications::MutedActivity::is_empty")]
    pub muted_activity: crate::notifications::MutedActivity,
    pub hide_chat_previews: bool,
    pub check_home: bool,
    pub saved: Vec<Post>,
    pub drafts: Vec<Draft>,
    pub feeds: Vec<Feed>,
    pub filters: Filters,
    pub quick: String,
    pub brand: String,
    pub demo_posts: Vec<Post>,
}

fn autoplay_default() -> bool {
    true
}

impl Library {
    fn new(demo: bool) -> Self {
        let mut lib = Self {
            dark: true,
            autoplay_gifs: true,
            feeds: [
                ("Design", "design, type, color, poster, wallpaper, palette"),
                ("Technology", "rust, code, software, web, tech"),
                ("Writing", "writing, write, words, reader, sentence"),
            ]
            .into_iter()
            .map(|(name, terms)| Feed {
                name: name.into(),
                terms: terms.into(),
            })
            .collect(),
            ..Self::default()
        };
        if demo {
            let posts = examples();
            lib.saved = [2, 3, 5].map(|i| posts[i].clone()).to_vec();
            lib.drafts = [
                ("Five ways to tell a story with a single photo", false),
                ("Give your eyes a horizon once in a while.", true),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (s, card))| Draft {
                id: i as i64 + 1,
                brand: "@alexm".into(),
                body: if card { String::new() } else { s.into() },
                card: card.then(|| s.into()),
                theme: 1,
                ..Draft::default()
            })
            .collect();
        }
        lib
    }
    pub fn saved(&self, id: &str) -> bool {
        self.saved.iter().any(|p| p.id == id)
    }
    pub fn bookmark(&mut self, post: &Post) -> bool {
        if self.saved(&post.id) {
            self.saved.retain(|p| p.id != post.id);
            false
        } else {
            self.saved.insert(0, post.clone());
            true
        }
    }
    pub fn put(&mut self, draft: &Draft) {
        self.drafts.retain(|d| d.id != draft.id);
        if !draft.is_empty() {
            self.drafts.insert(0, draft.clone());
        }
    }
    pub fn list<'a>(
        &'a self,
        posts: &'a [Post],
        remote: Option<&'a [Post]>,
        view: View,
        sort: Sort,
        query: &str,
    ) -> Vec<&'a Post> {
        let source = if view == View::Saved {
            remote.unwrap_or(&self.saved)
        } else {
            posts
        };
        // Feed sort and filters must not displace the selected post or
        // hide the conversation simply because replies are hidden on Home.
        let sort = if view == View::Thread {
            Sort::Following
        } else {
            sort
        };
        let f = &self.filters;
        let terms = match view {
            View::Feed(i) => self.feeds.get(i).map(|feed| keywords(&feed.terms)),
            _ => None,
        };
        let muted = keywords(&f.muted);
        let query = query.trim().to_lowercase();
        let mut result: Vec<_> = source
            .iter()
            .filter(|post| {
                if view == View::Thread && source.first().is_some_and(|root| root.id == post.id) {
                    return true;
                }
                if sort == Sort::Originals
                    && (post.reposted_by.is_some() || post.reply_to.is_some())
                {
                    return false;
                }
                if sort == Sort::Media && post.photos.is_empty() && post.video.is_none() {
                    return false;
                }
                if !matches!(view, View::Saved | View::Thread)
                    && sort != Sort::ProfileActivity
                    && ((f.no_replies && post.reply_to.is_some())
                        || (f.no_reposts && post.reposted_by.is_some()))
                {
                    return false;
                }
                if terms.is_none() && query.is_empty() && muted.is_empty() {
                    return true;
                }
                let haystack =
                    format!("{} @{} {}", post.author.name, post.author.handle, post.text)
                        .to_lowercase();
                haystack.contains(&query)
                    && terms
                        .as_ref()
                        .is_none_or(|words| words.iter().any(|w| haystack.contains(w)))
                    && (view == View::Saved || !muted.iter().any(|w| haystack.contains(w)))
            })
            .collect();
        if sort == Sort::Popular {
            result.sort_by_key(|p| {
                std::cmp::Reverse(p.likes.saturating_add(p.reposts).saturating_add(p.replies))
            });
        }
        result
    }
}
pub fn keywords(s: &str) -> Vec<String> {
    s.split(',')
        .map(|w| w.trim().to_lowercase())
        .filter(|w| !w.is_empty())
        .collect()
}

pub struct Store {
    path: Option<PathBuf>,
    pub data: Library,
    pub error: Option<String>,
}
impl Store {
    pub(super) fn root() -> Option<PathBuf> {
        std::env::var_os("ZITTER_DATA_DIR")
            .map(PathBuf::from)
            .or_else(|| {
                ProjectDirs::from("dev", "zitter", "Zitter").map(|d| d.data_local_dir().to_owned())
            })
    }
    pub fn open(account: &str) -> Self {
        let Some(path) = Self::root().map(|p| p.join(format!("{account}.json"))) else {
            return Self {
                data: Library::new(account == "demo"),
                path: None,
                error: Some("No local data directory. Changes are temporary.".into()),
            };
        };
        Self::from_path(path, account == "demo")
    }
    /// Keep the library session-only when the signed-in account has no stable ID.
    pub fn temporary_account() -> Self {
        Self {
            data: Library::new(false),
            path: None,
            error: None,
        }
    }

    /// Use the stable ID from the authenticated account, never a mutable handle or session token.
    pub fn for_account(account_id: &str) -> Result<Self, String> {
        let root = Self::root()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or("No local data directory for the signed-in account.")?;
        Self::account_in(&root, account_id)
    }

    fn account_in(root: &Path, account_id: &str) -> Result<Self, String> {
        let id = account_id
            .parse::<NonZeroU64>()
            .ok()
            .filter(|id| id.to_string() == account_id)
            .ok_or("The signed-in account has an invalid X user ID.")?;
        let path = root.join(format!("account-{id}.json"));
        if path.symlink_metadata().is_ok_and(|meta| !meta.is_file()) {
            return Err("This account’s library must be a regular file.".into());
        }
        // A failed sign-in must never fall back to the shared public reader's library.
        let store = Self::from_path(path, false);
        if store.error.is_some() {
            return Err(
                "Could not read this account’s library. The file was left untouched.".into(),
            );
        }
        Ok(store)
    }
    pub(crate) fn from_path(path: PathBuf, demo: bool) -> Self {
        let data = match fs::read(&path) {
            Ok(buf) => serde_json::from_slice::<Library>(&buf)
                .map(|mut data| {
                    // Only the displayed text survives a restart. Never restore
                    // an invisible destination from an editable library file.
                    for post in data
                        .saved
                        .iter_mut()
                        .chain(&mut data.demo_posts)
                        .chain(data.snapshot.iter_mut().flat_map(|p| &mut p.posts))
                    {
                        post.links = zitter_api::links::scan(&post.text);
                    }
                    data
                })
                .map_err(std::io::Error::other),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Library::new(demo)),
            Err(e) => Err(e),
        };
        match data {
            Ok(data) => Self {
                data,
                path: Some(path),
                error: None,
            },
            Err(e) => Self {
                data: Library::new(demo),
                path: None,
                error: Some(format!(
                    "Could not read {} ({e}). Changes are temporary to protect this file.",
                    path.display()
                )),
            },
        }
    }
    pub fn save(&mut self) {
        let Some(path) = &self.path else {
            return;
        };
        self.error = write_private(path, &self.data)
            .err()
            .map(|e| format!("Changes could not be saved. {e}"));
    }
}

pub(super) fn write_private(path: &Path, data: &impl Serialize) -> std::io::Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    let tmp = path.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        Utc::now().timestamp_micros()
    ));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let bytes = serde_json::to_vec(data)?;
    let mut file = options.open(&tmp)?;
    let written = file.write_all(&bytes);
    drop(file);
    let result = written.and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub fn demo_user() -> Author {
    Author {
        id: "demo".into(),
        name: "Alex Morgan".into(),
        handle: "alexm".into(),
        avatar: Some("me".into()),
        verified: false,
    }
}

pub fn examples() -> Vec<Post> {
    const DAY: i64 = 24 * 60;
    let alex = |text, minutes, replies, reposts, likes| {
        (
            "Alex Morgan",
            "alexm",
            text,
            minutes,
            replies,
            reposts,
            likes,
            "",
        )
    };
    let entries = [
        (
            "Mika Ito",
            "terrain",
            "Last light on the lake. Just finished this one for my new series of desktop wallpapers.",
            4,
            38,
            126,
            1840,
            "dusk",
        ),
        (
            "Eli Parker",
            "eliparker",
            "A simple test for any design. Blur it until the words disappear. Can you still tell where to look first?",
            12,
            24,
            84,
            962,
            "",
        ),
        (
            "Offline Hours",
            "offlinehours",
            "Some thoughts only show up when the screen goes dark.",
            28,
            18,
            63,
            721,
            "walk",
        ),
        (
            "Marcus Reed",
            "marcusbuilds",
            "Our fastest feature this week was a delete key. We cut three steps out of the export flow and turned it into one shortcut.",
            42,
            11,
            32,
            418,
            "",
        ),
        (
            "Nora Lin",
            "noralin",
            "A writing exercise for today. Describe a place you miss using only sounds.",
            53,
            102,
            45,
            685,
            "",
        ),
        (
            "Asha Shah",
            "ashashah",
            "A color palette is easier to build when you start with the one color you can’t change.",
            67,
            27,
            59,
            575,
            "",
        ),
        (
            "Sam Torres",
            "byteclub",
            "Built a little Rust tool that turns a folder of field recordings into a searchable library. The whole thing works offline.",
            86,
            36,
            104,
            1300,
            "",
        ),
        (
            "Eli Parker",
            "eliparker",
            "@alexm The space between two letters is part of the design.",
            103,
            9,
            14,
            201,
            "",
        ),
        (
            "Nora Lin",
            "noralin",
            "Read the last sentence first. Sometimes that’s where the story actually begins.",
            131,
            79,
            162,
            2970,
            "",
        ),
        (
            "Marcus Reed",
            "marcusbuilds",
            "@alexm We keep an album of tiny software details. Today’s favorite is a progress bar that waits half a second before it appears.",
            178,
            14,
            62,
            305,
            "",
        ),
        (
            "Alex Morgan",
            "alexm",
            "Just got my first film scans back. There’s a whole afternoon on that roll I’d forgotten about.",
            194,
            5,
            8,
            94,
            "",
        ),
        (
            "Mika Ito",
            "terrain",
            "Next up in the wallpaper series. Sand dunes, long shadows and a sky full of stars.",
            205,
            61,
            74,
            909,
            "",
        ),
        alex(
            "Dropped off my first roll of film this morning. The lab still gives you a little pink ticket with a handwritten number.",
            DAY,
            9,
            3,
            127,
        ),
        alex(
            "What’s the smallest detail you’ve kept from a trip? I’ve got a tram ticket that’s been marking the same page for six years.",
            DAY + 319,
            48,
            11,
            193,
        ),
        alex(
            "Tried writing captions before choosing the photos. Three pictures I’d almost cut made it into the final edit.",
            2 * DAY + 46,
            13,
            27,
            268,
        ),
        alex(
            "The print shop let me take home the offcuts. I now have a lifetime supply of very narrow bookmarks.",
            3 * DAY,
            7,
            5,
            86,
        ),
        alex(
            "A little poster design trick I picked up at the print shop. Tape a copy to the wall and read it through the door as you walk past.",
            3 * DAY + 232,
            24,
            73,
            524,
        ),
        alex(
            "Made a pocket map of the benches on my walk to the station. Still deciding how to draw the one that’s always wet.",
            4 * DAY + 91,
            19,
            14,
            179,
        ),
        alex(
            "Spent ten minutes watching a painter touch up the gold letters on a shop window. All the lettering goes on backwards from inside.",
            5 * DAY + 8,
            11,
            31,
            342,
        ),
        alex(
            "My favorite color combination this week is the blue of a swimming pool next to the red of a lane marker.",
            6 * DAY,
            4,
            7,
            76,
        ),
        alex(
            "Built a tiny Rust app to print contact sheets. Its most useful feature so far is leaving enough room for pencil notes.",
            8 * DAY + 177,
            21,
            42,
            396,
        ),
        alex(
            "I asked the local librarian which book had the best cover. She came back with a stack of old bird guides.",
            12 * DAY + 58,
            12,
            17,
            225,
        ),
        alex(
            "Started taking a photo from the same ferry seat every Friday. This week the fog erased the entire city.",
            16 * DAY + 359,
            28,
            61,
            463,
        ),
        alex(
            "I keep a list of subtitles from films where nobody’s talking. Today’s addition was [distant crockery].",
            21 * DAY + 95,
            31,
            19,
            258,
        ),
        alex(
            "Found a secondhand camera with a pencilled exposure chart tucked inside the case. Time to learn how to use it.",
            26 * DAY + 252,
            6,
            2,
            63,
        ),
    ];
    entries
        .into_iter()
        .enumerate()
        .map(
            |(i, (name, handle, text, minutes, replies, reposts, likes, photo))| Post {
                id: format!("sample-{i}"),
                author: if handle == "alexm" {
                    demo_user()
                } else {
                    Author {
                        id: handle.into(),
                        name: name.into(),
                        handle: handle.into(),
                        avatar: Some(handle.into()),
                        verified: i % 3 != 1,
                    }
                },
                links: zitter_api::links::scan(text),
                text: text.into(),
                created_at: Utc::now() - Duration::minutes(minutes),
                replies,
                reposts,
                likes,
                views: Some(likes * (12 + i as u64 % 19) + reposts * 6 + replies * 3 + 88),
                video: None,
                photo_descriptions: Vec::new(),
                photos: if photo.is_empty() {
                    Vec::new()
                } else {
                    vec![photo.into()]
                },
                reply_to: (i == 7).then(|| "sample-1".into()),
                quote: None,
                link_card: None,
                truncated: false,
                reposted_by: (i == 3).then(|| "Sam Torres".into()),
            },
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gif_autoplay_defaults_on_and_respects_a_saved_opt_out() {
        let mut old: Library = serde_json::from_str(r#"{"dark":true}"#).unwrap();
        assert!(old.autoplay_gifs);
        assert!(Store::temporary_account().data.autoplay_gifs);
        old.autoplay_gifs = false;
        let saved = serde_json::to_vec(&old).unwrap();
        let restored: Library = serde_json::from_slice(&saved).unwrap();
        assert!(!restored.autoplay_gifs);
        assert!(restored.dark);
    }

    #[test]
    fn temporary_accounts_never_share_draft_data() {
        let mut first = Store::temporary_account();
        let mut draft = Draft::blank("Paper Birds".into());
        draft.body = "How to fold a crane".into();
        first.data.put(&draft);
        first.data.quick = "Illustrate the final fold".into();
        first.data.brand = draft.brand.clone();
        first.save();
        assert!(first.path.is_none() && first.error.is_none());
        assert_eq!(first.data.drafts[0].body, draft.body);

        let second = Store::temporary_account();
        assert!(second.path.is_none() && second.error.is_none());
        assert!(second.data.drafts.is_empty() && second.data.saved.is_empty());
        assert!(second.data.brand.is_empty() && second.data.quick.is_empty());
    }

    #[test]
    fn signed_in_libraries_reject_paths_handles_and_noncanonical_ids() {
        for invalid in [
            "",
            "0",
            "0123",
            "+123",
            "-1",
            " 123",
            "123\n",
            "１２３",
            "18446744073709551616",
            "demo",
            "reader",
            "@account",
            "account-1",
            "../reader",
            "/123",
            "1\\2",
            "123.json",
            "1\0",
            "secret=123",
        ] {
            assert!(Store::for_account(invalid).is_err(), "accepted {invalid:?}");
        }
    }

    #[test]
    fn signed_in_libraries_are_isolated_and_preserve_unreadable_data() {
        let root = std::env::temp_dir().join(format!(
            "zitter-accounts-{}-{}",
            std::process::id(),
            Utc::now().timestamp_micros()
        ));
        fs::create_dir(&root).unwrap();
        let mut first = Store::account_in(&root, "123").unwrap();
        first.data.quick = "Unpublished idea".into();
        first.data.bookmark(&examples()[0]);
        first.save();
        assert!(first.error.is_none());
        let path = root.join("account-123.json");
        assert_eq!(first.path.as_ref(), Some(&path));
        let restored = Store::account_in(&root, "123").unwrap();
        assert_eq!(restored.data.quick, "Unpublished idea");
        assert!(restored.data.saved("sample-0"));
        let other = Store::account_in(&root, "18446744073709551615").unwrap();
        assert!(other.data.quick.is_empty() && other.data.saved.is_empty());
        assert!(other.data.drafts.is_empty() && !other.data.restore_reader);
        assert!(!root.join("demo.json").exists() && !root.join("reader.json").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
            let alias = root.join("account-99.json");
            symlink(&path, &alias).unwrap();
            assert!(Store::account_in(&root, "99").is_err());
            fs::remove_file(alias).unwrap();
        }
        fs::write(&path, "damaged").unwrap();
        assert!(Store::account_in(&root, "123").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "damaged");
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn public_snapshot_is_bounded_and_expires() {
        let mut snap = Snapshot::capture(&vec![examples()[0].clone(); 140]);
        assert_eq!(snap.restore().len(), 100);
        snap.fetched -= Duration::days(8);
        assert!(snap.restore().is_empty());
    }

    #[test]
    fn filter_search_and_sort_combine() {
        let mut lib = Library::new(true);
        let posts = examples();
        assert_eq!(
            lib.list(&posts, None, View::Feed(0), Sort::Media, "@TerRain")[0].id,
            "sample-0"
        );
        assert_eq!(
            lib.list(&posts, None, View::Timeline, Sort::Popular, "")[0].id,
            "sample-8"
        );
        lib.filters.muted = "  ,@terrain, Words".into();
        lib.filters.no_replies = true;
        lib.filters.no_reposts = true;
        assert_eq!(
            lib.list(&posts, None, View::Timeline, Sort::Following, "")
                .len(),
            posts.len() - 5
        );
        assert_eq!(
            lib.list(&posts, None, View::Saved, Sort::Following, "")
                .len(),
            3
        );
    }
    #[test]
    fn library_round_trip_protects_corrupt_data() {
        let path = std::env::temp_dir().join(format!(
            "zitter-test-{}.json",
            Utc::now().timestamp_micros()
        ));
        let mut store = Store::from_path(path.clone(), false);
        let mut d = Draft::blank("brand".into());
        d.card = Some("Idea".into());
        store.data.put(&d);
        store.data.put(&d);
        store.data.bookmark(&examples()[0]);
        store.save();
        let restored = Store::from_path(path.clone(), false);
        assert_eq!(restored.data.drafts.len(), 1);
        assert!(restored.data.saved("sample-0"));
        fs::write(&path, "invalid").unwrap();
        let mut corrupt = Store::from_path(path.clone(), false);
        corrupt.save();
        assert!(corrupt.error.is_some());
        assert_eq!(fs::read_to_string(&path).unwrap(), "invalid");
        fs::remove_file(path).unwrap();
    }
}
