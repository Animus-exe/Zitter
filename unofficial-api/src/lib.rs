//! Rust readers, timeline parsing and signed-in controls for Zitter.
//!
//! ## Read public posts
//!
//! Validate handles with [`reader::handles`], then call [`Reader::page`] with a
//! [`Source`]. [`Reader::Public`] merges RSS feeds from FxTwitter. It returns
//! the [`Page`] and any handles that failed to load. [`Reader::Keyed`] uses a
//! [`TwitterApi`] client with a TwitterAPI.io key. For a specific post, use
//! [`reader::id_from_link`] and [`FxTwitter::conversation_page`].
//! See `examples/timeline.rs` for a runnable Tokio client.
//!
//! ## Parse a signed-in view locally
//!
//! The Mac app runs [`account::SNAPSHOT`] in system WebKit. The returned
//! JSON can be parsed independently. An absent reaction control means the
//! corresponding account state is unknown.
//!
//! ```
//! use zitter_api::account::parse_snapshot;
//!
//! let json = r#"{"path":"/home","account":{"handle":"reader"},"posts":[]}"#;
//! let view = parse_snapshot(json)?;
//! assert_eq!(view.account.handle, "reader");
//! assert!(view.posts.is_empty());
//! # Ok::<(), String>(())
//! ```
//!
//! ## Account access
//!
//! Website scripting carries a risk of permanent account suspension. The
//! host owns sign-in, consent and script execution. Require an explicit opt-in
//! and an individual user request before any change through [`manual`],
//! [`follow`] or [`chat`]. Check the result without automatically resubmitting.
//!
//! [`publishing::Publisher`] is an independent client for the official X API.
//! The caller supplies a user OAuth token and expected numeric user ID.

// Run the repository guides as doctests without exposing documentation-only
// modules in the library or breaking relative links in generated rustdoc.
#[cfg(doctest)]
mod guides {
    #[doc = include_str!("../README.md")]
    mod overview {}
    #[doc = include_str!("../docs/public-reads.md")]
    mod public_reads {}
    #[doc = include_str!("../docs/snapshots.md")]
    mod snapshots {}
    #[doc = include_str!("../docs/account-integration.md")]
    mod account_integration {}
    #[doc = include_str!("../docs/publishing.md")]
    mod publishing {}
}

pub mod account;
pub mod actions;
pub mod alerts;
pub mod chat;
pub mod connections;
pub mod discover;
pub mod follow;
pub mod grok;
pub mod home;
pub mod home_sidebar;
pub mod inbox;
pub mod insights;
pub mod link_card;
pub mod links;
pub mod manual;
pub mod paste;
pub mod playback;
mod provider;
pub mod publishing;
pub mod reader;
mod rss;
pub mod thread_paging;
pub mod video_frames;
mod x_api;

pub use provider::Session as TwitterApi;
pub use reader::Reader;
pub use x_api::{Author, FxTwitter, Page, Post, QuotedPost, Source, Video};
