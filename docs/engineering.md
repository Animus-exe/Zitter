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

If a [480 × 270 video scrolls 80 points under a toolbar](../desktop/src/video.rs#L648-L658), the visible area becomes 480 × 190. Resizing the player to that height would change the picture as you scroll.

For direct playback on Mac, [two rectangles](../desktop/src/native_player.rs#L253-L304) solve the problem. The outer AppKit view clips to the visible region. The inner AVKit player stays at its original size and moves inside that region. [Geometry tests](../desktop/src/native_player.rs#L347-L380) cover both coordinate orientations, display scaling and a fully offscreen player.

## What a signed-in session costs

When I pressed **Back** in build 73, Home looked right, but WebKit still had two pages open. The post I’d just left was taking up memory. Since build 74, [Zitter releases that page](../desktop/src/paging.rs#L301-L360) once playback and pending actions finish. Build 79 does the same when you return to a smart feed. [Regression tests](../desktop/src/paging.rs#L1055-L1130) cover Back, pagination and cached profile tabs.

Since build 97, the offscreen Home reader uses a [183 × 225 point frame](../desktop/src/webkit.rs#L48-L56) at 15% zoom. That’s about 44% less drawing area than build 90’s 244 × 300 frame. WebKit still lays out the same 1,220 × 1,500 CSS pixels. The [paging check](../desktop/examples/check_paging.rs) verifies the dimensions, hides and restores the second page, checks its scroll position and advances to the third. Conversations and Explore still use 610 × 750 points at 50% zoom because smaller scales changed which rows were visible after scrolling inside a list. Sign-in stays at normal zoom.

The Home reader temporarily triples its height when you select **Show posts** or first scroll near the end. Later requests use two screens, which reduces how many photos and videos WebKit has to prepare. A tall video can otherwise fill the first screen, and a short scroll can land entirely on posts already loaded. If a read stalls, Zitter can expand the smaller viewport once in place while keeping the original deadline. When two seconds remain, it can return to normal size for a final read. If an older Home page still has no readable rows after that resize, the original scroll can proceed only after the account and selected tab match again. If two checks on the same Home tab find only known posts, Zitter can advance one more time within the original timeout. The reader returns to its usual size when the read finishes or stops. If the window gets covered during a Home request, Zitter discards the unfinished read and lets the page redraw when it returns. After two minutes it drops the request. Idle checks keep the smaller frame.

On macOS 12 and later, Zitter [suspends playback in the offscreen Home reader](../desktop/src/webkit.rs#L871-L885) until the inline player needs it. The [playback check](../desktop/examples/check_video_frames.rs) verifies that repeated idle updates still allow playback, seeking, and resuming. The player reuses the same GPU texture while the video dimensions stay constant.

Zitter hides inactive list readers between page requests. After five quiet seconds, it can also [hide the Home reader](../desktop/src/webkit.rs#L888-L940). A read wakes the existing page at its saved scroll position. [Playback, account actions and automatic checks for new posts](../desktop/src/video.rs#L481-L506) keep the reader active while they need it.

During long scrolls, Zitter asks WebKit to release cached resources between reads after at least six page advances and at least nine seconds since the last request. When Home goes idle after paging or playback, it can release the remaining resources after a five-second cooldown. This only affects the in-memory resource cache. The [persistence check](../desktop/examples/check_persistence.rs) verifies that a saved login marker and a test cookie survive that request and a restart.

The app shares fallback font data, uses the bundled Dock icon and [asks macOS to reclaim unused allocations](../desktop/src/media/loader.rs) five seconds after a burst of large image decodes.

Profile pictures can load just ahead of a scroll if the image loader has spare capacity. Zitter allows one extra 350 ms wait for a missing byline picture before moving on. When a tall Home post crosses the window edge, its picture can still load if it sits inside the post and its profile link or avatar container matches the author. If the last new post is missing its picture, the reader can show an extra screen of content during that wait. It can also fill a gap from a repeated post or another byline for the same handle in the feed. Conflicting account IDs or pictures prevent a match. It waits until a photo, video poster or quote thumbnail enters the viewport to fetch it. It decodes demo artwork on demand and skips an intermediate image buffer for RGB photos.

### Repeat the idle measurement

Open one copy of Zitter.app, wait for Home to load, then run the [measurement script](../scripts/measure-mac.py) from the repository root and leave the app idle.

```sh
python3 scripts/measure-mac.py
```

The script uses macOS process attribution to identify Zitter’s WebKit helpers. It divides the change in cumulative CPU time from `ps` by elapsed wall time, with 100% representing one logical core. CPU counters have hundredth-of-a-second resolution. It samples each process’s physical footprint from `proc_pid_rusage` once a second, including the starting sample, and sums the footprints before computing the median and maximum. If a helper changes, the script still counts the current helpers at each sample and omits CPU estimates for affected groups. Restarting either measured app ends the test.

For a side-by-side comparison, open both apps and run this command. Each sample uses the same process list for both apps.

```sh
python3 scripts/measure-mac.py --compare
```

To measure the official Discord desktop app, leave one copy running and use the same script with the Discord option.

```sh
python3 scripts/measure-mac.py --discord
```

The script counts processes in the running Discord app bundle. It reads process counters without inspecting messages or recording the open channel. Include WebKit helpers in Zitter’s total when comparing the apps.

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
