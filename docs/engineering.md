# What happens between mouse down and mouse up?

Imagine you’re clicking an activity notification. Your finger is still on the mouse button when the card disappears. A new one takes its place and says **3 unread chats**. You let go.

Which inbox opens?

**Neither.** The notification you pressed is gone, and you never clicked Chat.

I wanted Zitter to respect what you meant to click, even when the feed changes under your pointer.

## Give the click an identity

egui redraws the interface every frame. When the mouse goes down in one frame and comes up in another, egui uses a widget ID to decide whether you clicked the same control.

Zitter reuses [three drawing layers](../desktop/src/notifications/banners.rs#L163-L178) for notifications. If the slot alone identified a card, the new Chat card could inherit the press. Instead, each card gets a [delivery ID](../desktop/src/notifications/banners.rs#L372-L396) based on its destination and expiry. Zitter combines that ID with the slot and the action you chose, **Open** or **Dismiss**.

The [regression test](../desktop/src/notifications/banners.rs#L594-L620) changes the badge count between pressing and releasing the mouse. The new count appears immediately. You stay where you were.

## Keep your place on Back

Halfway through a long conversation, open the author’s profile and press Back. You want to land on the same reply. Keeping every previous page alive would make memory use depend on how far you explored.

Zitter can [retain one unfinished parent conversation](../desktop/src/parked_thread.rs#L147-L209) for up to two minutes. Returning restores its existing scroll position without another page load. That costs one extra WebKit view while the parent is eligible. The [expiry test](../desktop/src/parked_thread.rs#L356-L389) checks the boundary at 119 and 120 seconds, then changes the account and revokes access. Either change invalidates the saved view immediately.

## Let video scroll behind the toolbar

If a [480 × 270 video scrolls 80 points under a toolbar](../desktop/src/video.rs#L622-L631), the visible area becomes 480 × 190. Resizing the player to that height would change the picture as you scroll.

For direct playback on Mac, [two rectangles](../desktop/src/native_player.rs#L253-L304) solve the problem. The outer AppKit view clips to the visible region. The inner AVKit player stays at its original size and moves inside that region. [Geometry tests](../desktop/src/native_player.rs#L347-L380) cover both coordinate orientations, display scaling and a fully offscreen player.

## What a signed-in session costs

When I pressed **Back** in build 73, Home looked right, but WebKit still had two pages open. The post I’d just left was taking up memory. In build 74, [Zitter releases that page](../desktop/src/paging.rs#L291-L339) once playback and pending actions finish. In the same test, only Home stayed open and I kept my place. [Regression tests](../desktop/src/paging.rs#L977-L1047) cover Back, pagination and cached profile tabs.

The [offscreen frame](../desktop/src/webkit.rs#L48-L57) now measures 610 × 750 points with 50% page zoom. This preserves the 1,220 × 1,500 CSS layout while using a quarter of the former minimum pixel area. [Visible sign-in](../desktop/src/webkit.rs#L649-L679) uses normal zoom. The change leaves the native video player, image resolution and alert schedule alone.

On an Apple M5 with 16 GB of memory and macOS 27.0.1, I browsed posts and replies, played an inline video, then left Home idle for a minute. These figures include all four WebKit helpers attached to the running build 74.

| Processes | Average CPU (% of one core) | Median memory | Highest sample |
| --- | ---: | ---: | ---: |
| Zitter alone | 0.17% | 242.6 MiB | 293.1 MiB |
| WebKit helpers | 0.27% | 749.7 MiB | 760.2 MiB |
| **Combined** | **0.43%** | **992.3 MiB** | **1,042.6 MiB** |

Each row is calculated independently. The original build 73 idle sample was 1,508.1 MiB with five helpers. A separate run after opening a post and returning to Home measured 1,149.4 MiB on build 73 and 882.3 MiB on build 74. A fresh launch of build 73 with no post opened measured only 618.6 MiB. Live posts, window visibility, media and time since scrolling vary between runs. That’s why I wouldn’t promise the same percentage saving on another Mac.

The GPU helper contributes to the totals. GPU utilization and battery drain were not measured. The locally signed arm64 build 74 download is **6.85 MiB** and its app bundle contains **13.67 MiB** of files. The memory run used the earlier build 74 binary before the separate composer edits.

### Repeat the idle measurement

Open one copy of Zitter.app, wait for Home to load, then run the [measurement script](../scripts/measure-mac.py) from the repository root and leave the app idle.

```sh
python3 scripts/measure-mac.py
```

The script uses macOS process attribution to identify Zitter’s WebKit helpers. It divides the change in cumulative CPU time from `ps` by elapsed wall time, with 100% representing one logical core. CPU counters have hundredth-of-a-second resolution. It samples each process’s physical footprint from `proc_pid_rusage` once a second, including the starting sample, and sums the footprints before computing the median and maximum. The script stops if the process set changes between samples.

To measure the official Discord desktop app, leave one copy running and use the same script with the Discord option.

```sh
python3 scripts/measure-mac.py --discord
```

On the same Mac, Discord 0.0.427 and six bundled helpers used 0.45 CPU seconds over 60.07 seconds (0.75% of one core). Their combined memory footprint had a median of 931.0 MiB and a sampled peak of 931.2 MiB. The script includes all processes running from the active Discord app bundle. It reads process counters without inspecting messages or recording the open channel.

For comparison, Zitter used 0.43% CPU and 992 MiB of memory in the build 74 Home sample above. The two sessions differed in content, time since launch and background activity. Discord’s universal app bundles Electron and code for two architectures. Zitter’s arm64 app relies on the copy of WebKit that comes with macOS.

## Measure the part you can isolate

On Apple silicon, using Rust 1.95.0 in release mode, the [snapshot parser benchmark](../unofficial-api/examples/bench_timeline.rs) replayed a 15,753-byte synthetic payload containing 24 posts, 24 photo references and six quotes. Each run parsed the same input 1,000 times.

| Run | Median | 95th percentile |
| --- | ---: | ---: |
| 1 | 74.8 µs | 107.4 µs |
| 2 | 71.5 µs | 79.5 µs |
| 3 | 72.0 µs | 80.6 µs |

These numbers exclude network, WebKit, image decoding and rendering.

To reproduce on macOS from the repository root, fetch dependencies once and run

```sh
cargo fetch --locked
cargo build --release --locked --offline -p zitter-api --example bench_timeline --target-dir target
for run in 1 2 3
do
  ./target/release/examples/bench_timeline
done
./scripts/package-mac.sh
find target/release/Zitter.app -type f -exec stat -f '%z' {} + | awk '{n += $1} END {print n}'
```

## What I would change at X

The prototype reads rendered pages through system WebKit. Layout changes can break those reads, and [website scripting carries account risk](connecting-x.md). For a first-party client, I would replace that dependency with supported timeline cursors and stable event IDs. Back could then restore a post ID and scroll offset without retaining a second browser view.

I would compare both designs on the same long thread, measuring memory after repeated profile visits, time to the first usable frame on return, and how often the reader lands on the wrong post.
