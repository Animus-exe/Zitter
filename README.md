# ![Zitter](docs/brand/wordmark.svg)

[![GitHub stars](https://img.shields.io/github/stars/Animus-exe/Zitter?style=flat-square&logo=github&label=Stars&labelColor=24242b&color=ffbf9e)](https://github.com/Animus-exe/Zitter/stargazers) [![Latest release](https://img.shields.io/github/v/release/Animus-exe/Zitter?style=flat-square&label=Release&labelColor=24242b&color=ccb8ff)](https://github.com/Animus-exe/Zitter/releases/latest) [![Rust tests](https://img.shields.io/github/actions/workflow/status/Animus-exe/Zitter/ci.yml?branch=main&style=flat-square&label=Tests&labelColor=24242b)](https://github.com/Animus-exe/Zitter/actions/workflows/ci.yml) [![MIT license](https://img.shields.io/badge/License-MIT-aac9ff?style=flat-square&labelColor=24242b)](LICENSE)

**Follow a conversation without losing your place.** Open a reply, visit the author’s profile, then press <kbd>Esc</kbd> to land back on the post you were reading. New posts wait until you’re ready for them.

[![Download Zitter for macOS, Apple silicon](docs/brand/macos.svg)](https://github.com/Animus-exe/Zitter/releases/latest/download/Zitter-macOS-arm64.zip) [![Download Zitter for Windows x64](docs/brand/windows.svg)](https://github.com/Animus-exe/Zitter/releases/latest/download/Zitter-Windows-x64.zip) [![Download Zitter for Linux x64](docs/brand/linux-x64.svg)](https://github.com/Animus-exe/Zitter/releases/latest/download/Zitter-Linux-x64.tar.gz) [![Download Zitter for Linux ARM64](docs/brand/linux-arm64.svg)](https://github.com/Animus-exe/Zitter/releases/latest/download/Zitter-Linux-arm64.tar.gz)

[Install](#install) · [Keyboard tour](#a-keyboard-tour) · [Gallery](#more-of-the-app) · [Build from source](#build-and-run) · [API guide](unofficial-api/README.md) · [Release notes](https://github.com/Animus-exe/Zitter/releases/latest)

**Experimental software.** Try the offline demo first. Signed-in access is Mac-only and carries a [risk of account suspension](#account-access-and-privacy).

[![Zitter’s dark timeline with an alpine sunset, smart feeds and recent bookmarks](docs/dark.png)](docs/dark.png)

*The demo uses fictional accounts. [See the light theme](docs/home.png) or [explore the artwork](docs/artwork.md).*

## Install

**Zitter 0.30.3** brings one-click replies to both Mac editors. With reply access enabled, pressing **Reply** submits immediately. Check the post and your text before you press it. [Read about drafts and replies](docs/connecting-x.md#publish-a-text-post-or-reply).

| Platform | Get started | What’s available |
| --- | --- | --- |
| **macOS 11+** · Apple silicon | Unzip and move `Zitter.app` to Applications. Build 76 has an ad hoc signature and lacks Apple notarization. macOS may block it. | Offline demo, public reader, experimental signed-in Home, profiles, conversations, video, alerts and opt-in actions. |
| **Windows** · x64 | Extract the ZIP and run `Zitter.exe`. The executable is unsigned. | Offline demo, public reader and local tools. |
| **Linux** · x64 or ARM64 | Extract the archive, open the extracted folder and run `./zitter`. Use a graphical desktop with OpenGL and X11 or Wayland. | Offline demo, public reader and local tools. |

On Mac, choose **Not now** and then **Explore the offline demo**. On Windows and Linux, a fresh install opens the demo. Try **Live feeds** to read public posts.

[SHA-256 checksums](https://github.com/Animus-exe/Zitter/releases/latest/download/SHA256SUMS) · [Offline documentation](https://github.com/Animus-exe/Zitter/releases/latest/download/Zitter-docs.zip) · [All releases](https://github.com/Animus-exe/Zitter/releases)

## A keyboard tour

1. Press <kbd>J</kbd> and <kbd>K</kbd> to move through the timeline. Press <kbd>Enter</kbd> to open a conversation.
2. Press <kbd>F</kbd> to hide the sidebars. When you find something worth keeping, press <kbd>B</kbd> to bookmark it.
3. Press <kbd>Esc</kbd> to go back. Open the command palette with <kbd>⌘</kbd> <kbd>K</kbd> on Mac or <kbd>Ctrl</kbd> <kbd>K</kbd> on Windows and Linux to find a smart feed.

<details>
<summary>Keyboard shortcuts</summary>

| Keys | Action |
| --- | --- |
| **⌘K** | Find a command or smart feed |
| **⌘1** through **⌘4** | Home, Explore, Notifications, Chat |
| **⌘6** through **⌘9** | Bookmarks, Profile, Analytics, More |
| **⌥⌘1** / **⌥⌘2** | Select For you / Following on Home (Mac) |
| **⌘0** | Open Lists (Mac) |
| **⌘,** | Open settings |
| **⌘F** or **/** in Notifications | Search names, handles and text in the current tab |
| **⌘F** in Chat | Search inbox names or the current conversation locally |
| **J** / **K** | Select the next or previous post or notification |
| **Enter** / **B** | Open the selection or bookmark the selected post |
| **/** | Search the current view |
| **R** | Refresh the timeline or notifications |
| **F** | Show or hide the sidebars |
| **N** / **A** | Start a draft, open analytics |
| **A** in the photo viewer | Show or hide the current image description when available |
| **Esc** | Stop a video, dismiss a dialog, clear search or return to the previous view |

Use **Ctrl** in place of **⌘** on Windows and Linux. Account features require the Mac build.

</details>

## More of the app

| Conversations | Notifications |
| --- | --- |
| [![A post between its parent and replies, sorted by relevance](docs/conversation.png)](docs/conversation.png) | [![Activity filters and desktop alert controls](docs/notifications.png)](docs/notifications.png) |
| Sort replies, jump to the parent post or [draft a reply inline](docs/post.png). | Search mentions, mute accounts locally and [choose what appears in banners](docs/connecting-x.md#desktop-notifications). |

| Profiles | Analytics |
| --- | --- |
| [![A profile with cover art and a media tab](docs/profile.png)](docs/profile.png) | [![A seven-day chart with CSV export](docs/analytics.png)](docs/analytics.png) |
| Browse a profile’s posts, replies and media. Back takes you to the conversation you left. | Compare the last 7 or 28 days and export the posts you’ve loaded as a CSV. |

## Account access and privacy

**Account risk** — The Mac app uses WebKit to run scripts on X. [X’s automation rules](https://help.x.com/en/rules-and-policies/x-automation) prohibit website scripting and warn of permanent account suspension. This can affect read-only use. The demo works without an account.

- **You choose each permission.** Website scripting and account actions start off. Review the [first-launch screen](docs/access.png) or change your choices later under **Settings → Access to X**.
- **WebKit manages sign-in.** Use the provider’s own form. Opening an inbox can mark items as read. PIN-protected chats stay locked.
- **Private sessions can leave local files.** Drafts, bookmarks and settings may remain unencrypted on disk after you sign out. Read [what Zitter stores](docs/connecting-x.md#storage-and-privacy) before using a shared computer.

## Under the hood

Zitter draws the interface with Rust, egui and OpenGL. The Mac app uses AppKit for its window, AVKit for direct video playback and the system copy of WebKit for account access.

| Start here | What to look for |
| --- | --- |
| [Desktop app](desktop/) | [How Back restores a thread](docs/engineering.md#keep-your-place-on-back) and [how video scrolls behind the toolbar](docs/engineering.md#let-video-scroll-behind-the-toolbar). |
| [Unofficial API](unofficial-api/README.md) | [Public feeds](unofficial-api/docs/public-reads.md), [timeline snapshots](unofficial-api/docs/snapshots.md), [account integration](unofficial-api/docs/account-integration.md) and a separate [OAuth publishing client](unofficial-api/docs/publishing.md). |
| [Engineering notes](docs/engineering.md) | Why a click can outlive a notification, [what a signed-in session costs](docs/engineering.md#what-a-signed-in-session-costs) and how to repeat the measurements. |

## Build and run

Install stable Rust and your platform’s native build tools. On macOS, install the Xcode Command Line Tools. Linux packages are listed in [CI](.github/workflows/ci.yml).

```sh
git clone https://github.com/Animus-exe/Zitter.git
cd Zitter
cargo run --locked --release -p zitter
```

To build a locally signed Mac bundle with Notification Center integration, run

```sh
./scripts/package-mac.sh
open target/release/Zitter.app
```

For tests, local WebKit fixtures and source exports, see [Contributing](CONTRIBUTING.md). You can also [build the searchable API guide](unofficial-api/README.md#browse-the-offline-documentation).

## Roadmap

- Explore official X API access and expand Windows and Linux support.
- Reduce memory use during long sessions with video and nested threads.
- Add sidebar and text controls, a GIF picker and native alerts on more platforms.
- Explore Communities, Creator Studio and calls. [Grok remains locked](docs/connecting-x.md#ask-grok) while work on prompt review and conversation handling continues.

## Before a public release

The signed-in integration is experimental. Before distributing it as a production client, confirm the intended use with X, replace website scripting with supported API calls and review the [Developer Agreement](https://docs.x.com/developer-terms/agreement) and [Developer Policy](https://docs.x.com/developer-terms/policy). For an approved native app, use [OAuth 2.0 with PKCE](https://docs.x.com/fundamentals/authentication/oauth-2-0/authorization-code) and keep unsupported actions disabled.

## Credits

Zitter is an independent project, unaffiliated with X, and available under the [MIT license](LICENSE). [Inter](desktop/assets/Inter-LICENSE.txt) and [Lucide](desktop/assets/Lucide-LICENSE.txt) retain their respective licenses. See the [artwork notes](docs/artwork.md) for the demo illustrations, avatars and wordmark.
