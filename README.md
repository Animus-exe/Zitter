# ![Zitter](docs/brand/wordmark.svg)

[![GitHub stars](https://img.shields.io/github/stars/Animus-exe/Zitter?style=flat-square&logo=github&label=Stars&labelColor=24242b&color=ffbf9e)](https://github.com/Animus-exe/Zitter/stargazers) [![Latest release](https://img.shields.io/github/v/release/Animus-exe/Zitter?style=flat-square&label=Release&labelColor=24242b&color=ccb8ff)](https://github.com/Animus-exe/Zitter/releases/latest) [![Rust tests](https://img.shields.io/github/actions/workflow/status/Animus-exe/Zitter/ci.yml?branch=main&style=flat-square&label=Tests&labelColor=24242b)](https://github.com/Animus-exe/Zitter/actions/workflows/ci.yml) [![MIT license](https://img.shields.io/badge/License-MIT-aac9ff?style=flat-square&labelColor=24242b)](LICENSE)

**Follow a conversation without losing your place.** Open a reply, visit the author’s profile, then press <kbd>Esc</kbd> to land back on the post you were reading. New posts wait until you’re ready for them.

[![Download for macOS · Apple silicon](https://img.shields.io/badge/macOS-Apple_silicon-ffb49d?style=for-the-badge&logo=apple&logoColor=white)](https://github.com/Animus-exe/Zitter/releases/latest/download/Zitter-macOS-arm64.zip) [![Download for Windows · x64](https://img.shields.io/badge/Windows-x64-0078d4?style=for-the-badge&logo=windows11&logoColor=white)](https://github.com/Animus-exe/Zitter/releases/latest/download/Zitter-Windows-x64.zip) [![Download for Linux · x64](https://img.shields.io/badge/Linux-x64-f3b319?style=for-the-badge&logo=linux&logoColor=white)](https://github.com/Animus-exe/Zitter/releases/latest/download/Zitter-Linux-x64.tar.gz) [![Download for Linux · ARM64](https://img.shields.io/badge/Linux-ARM64-f3b319?style=for-the-badge&logo=linux&logoColor=white)](https://github.com/Animus-exe/Zitter/releases/latest/download/Zitter-Linux-arm64.tar.gz)

[Install](#install) · [Keyboard tour](#a-keyboard-tour) · [Gallery](#more-of-the-app) · [Build from source](#build-and-run) · [API guide](unofficial-api/README.md) · [Release notes](https://github.com/Animus-exe/Zitter/releases/latest)

**A native X desktop experience.** Zitter is built for your signed-in X account. The current signed-in experience runs on macOS. Windows and Linux have a public reader while native account access is in development.

### Signed in and reading X

[![Zitter open to a live X conversation, signed in on macOS](docs/live-post.jpg)](docs/live-post.jpg)

*Signed in on macOS, reading a public conversation in Zitter. X accounts and posts in these screenshots belong to their owners.*

[![A signed-in X Home timeline in Zitter](docs/live-home.jpg)](docs/live-home.jpg)

[![Signed-in X conversation in Zitter focus mode](docs/live-focus.jpg)](docs/live-focus.jpg) [![Zitter command palette on a signed-in X conversation](docs/live-commands.jpg)](docs/live-commands.jpg)

[See the offline demo gallery](#offline-demo-and-gallery) for fictional accounts.

## Install

**Zitter 0.30.3 · macOS build 76.** Open your live X timeline, follow a conversation, browse a profile and return to the post you were reading. Replies can be sent from either Mac editor with one click when you enable reply access. Check the original post and your text before pressing **Reply**. [Read about drafts and replies](docs/connecting-x.md#publish-a-text-post-or-reply).

| Platform | Get started | What’s available |
| --- | --- | --- |
| **macOS 11+** · Apple silicon | Unzip and move `Zitter.app` to Applications. Build 76 has an ad hoc signature and lacks Apple notarization. macOS may block it. | Signed-in Home, profiles, conversations, video, alerts and independently granted account actions. Public reader and offline demo also included. |
| **Windows** · x64 | Extract the ZIP and run `Zitter.exe`. The executable is unsigned. | Offline demo, public reader and local tools. |
| **Linux** · x64 or ARM64 | Extract the archive, open the extracted folder and run `./zitter`. Use a graphical desktop with OpenGL and X11 or Wayland. | Offline demo, public reader and local tools. |

On Mac, connect an account to use the signed-in experience. On Windows and Linux, use **Live feeds** to read public posts. Choose **Explore the offline demo** to try the interface with fictional content.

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

## Offline demo and gallery

The offline demo is a way to explore Zitter without an account. It is separate from the signed-in Mac experience shown above. Its accounts and posts are fictional.

[![Fictional sample timeline in the light theme](docs/home.png)](docs/home.png) [![Fictional sample timeline in the dark theme](docs/dark.png)](docs/dark.png)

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

## How Zitter compares with Discord on Mac

Zitter’s app bundle was about **1/38 the size** of the official Discord app. Memory use was effectively tied. Zitter’s median was 0.8 MiB lower, a smaller gap than the variation between runs.

| Metric | Zitter 0.30.4 · build 79 | Official Discord 0.0.428 |
| --- | ---: | ---: |
| Installed app size | **13.65 MiB** | 515.24 MiB |
| Median memory | 646.1 MiB | 646.9 MiB |
| Highest memory sample | 833.9 MiB | 1,048.0 MiB |
| Average CPU (% of one core) | 1.52% | 6.01% |

I tested a local build of Zitter on an M5 Mac with 16 GB of memory running macOS 27.0.1. Build 79 was **6.85 MiB** zipped. The [installation instructions](#install) cover build 76. Installed size counts the files in each running app bundle. Discord bundles Electron. Zitter uses the Mac’s copy of WebKit.

I opened posts, played a video and loaded two more pages on my signed-in timeline. Then I left Zitter on Home and Discord in the background. I sampled both apps together once a second for three one-minute runs, including Zitter’s four WebKit helpers and Discord’s six helpers.

<details>
<summary>See all three runs</summary>

| Run | Zitter median memory | Discord median memory | Zitter CPU | Discord CPU |
| --- | ---: | ---: | ---: | ---: |
| 1 | 646.4 MiB | 632.5 MiB | 2.315% | 3.897% |
| 2 | 645.2 MiB | 662.3 MiB | 1.965% | 12.753% |
| 3 | 646.1 MiB | 646.9 MiB | 0.266% | 1.382% |

The summary uses the median of the three memory medians, the highest sample across all runs, and total CPU time divided by elapsed time. Discord’s second run raised its CPU average. Both apps were left untouched during sampling. Active browsing, playback and background work can change the results. [How memory and CPU are measured](docs/engineering.md#repeat-the-idle-measurement).

</details>

## A note to X

I built Zitter because X makes it possible to share something you’re working on and hear directly from the people you hope to work with. That same openness helps technology improve. Someone posts a benchmark, another person points out a flaw, and a developer can fix it where everyone can see.

Zitter is my take on an X desktop app. Follow a project in a smart feed, hide the sidebars to read a long discussion and open a profile without losing your place. I’d love to work with the X team on an official desktop client. If you’re on the X team, [let’s talk](https://x.com/itsvurzum). I’m also open to using the official X API.

— [@itsvurzum](https://x.com/itsvurzum)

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

- **Official X API desktop integration.** Add an approved OAuth 2.0 with PKCE sign-in, connect the existing publisher to the desktop UI and retire website-scripting actions wherever the supported API can handle them.
- **Windows and Linux account access.** Bring the signed-in Home timeline, profiles, conversations and account actions to the platforms that currently offer the public reader.
- **Lower memory use.** Keep reducing memory during long sessions with video, nested threads and multiple open views.
- **More personalisation.** Add text size and spacing controls, configurable sidebar panels and a choice of feed at launch.
- **X Communities.** Browse communities, read their timelines and join conversations from Zitter.
- **GIF creation and sharing.** Build on the existing GIF playback and autoplay work with a picker for posts and replies.
- **Desktop notifications on more platforms.** Extend the existing macOS alerts to Windows and Linux.
- **Grok bot and Grok app integration.** Let people ask Grok about a post or resume a Grok conversation in Zitter. [Grok remains locked](docs/connecting-x.md#ask-grok) while prompt review and conversation handling are still being designed.
- **X audio and video calls.** Make and answer calls from Messages with native microphone and camera controls.
- **X Creator Studio.** Manage drafts, schedule posts and review performance for published posts.

## Credits

Zitter is an independent project, unaffiliated with X, and available under the [MIT license](LICENSE). [Inter](desktop/assets/Inter-LICENSE.txt) and [Lucide](desktop/assets/Lucide-LICENSE.txt) retain their respective licenses. See the [artwork notes](docs/artwork.md) for the demo illustrations, avatars and wordmark.
