# Contributing to Zitter

Start with the part of Zitter you want to change. The desktop app and its Rust library live in separate crates.

* [`desktop/`](desktop/) contains the native interface, local libraries and Mac WebKit session. See [`main.rs`](desktop/src/main.rs) for how the app starts and [`consent.rs`](desktop/src/consent.rs) for permissions.
* [`unofficial-api/`](unofficial-api/README.md) contains shared data types, public readers, parsers and the scripts the Mac app runs. Start in [`lib.rs`](unofficial-api/src/lib.rs). Keep UI code and local account state in the desktop app.

## Local development

Install stable Rust with Rustfmt and Clippy. [Build instructions](README.md#build-and-run) cover platform dependencies. Run these checks from the repository root.

```sh
cargo fmt --check --all
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

The [CI workflow](.github/workflows/ci.yml) runs tests on macOS, Linux and Windows. On macOS it also runs the offline WebKit checks for account identity, notifications, thread paging and both composers. The signed-in interface and its permission tests require macOS. After fetching dependencies, you can test the sign-in controls and saved-session migration without connecting an X account.

```sh
cargo test --locked --offline -p zitter --bin zitter -- consent:: session::
```

## Documentation

Edit the [library overview](unofficial-api/README.md) and Markdown guides in `unofficial-api/docs/`. Their Rust examples run with `cargo test --locked -p zitter-api --doc`. Follow the [offline guide instructions](unofficial-api/README.md#browse-the-offline-documentation) to build the searchable site. Keep the generated HTML and `node_modules` out of Git.

When you add a guide, update three places so readers get the same examples everywhere.

1. Register the page in [the guide builder](scripts/guide/build.mjs).
2. Include its Rust examples in the doctests in [the crate root](unofficial-api/src/lib.rs).
3. Add the Markdown file to `scripts/export-source.py` so it ships in the source ZIP.

## Changes to account access

* Start new capabilities off and require an explicit choice. An older permission should never turn on a new action.
* Check the permission and account again just before sending a request. A timer, retry or account switch must never initiate another write.
* Cover cancellation, revocation, missing or ambiguous controls and the case where X may have accepted an action without returning confirmation.
* Use local inputs for regression tests. Never require a contributor to publish a post, send a message or interact with a real account to run a test.

## Issues and pull requests

Include the version, platform, steps to reproduce and the actual and expected behavior. For visual changes, include a screenshot with personal information removed. For a pull request, describe which checks ran and which platforms you tested. Include changes to the [account guide](docs/connecting-x.md) when a choice or data flow changes.

Keep personal data out of reports. Omit login records, account libraries, access tokens, cookies, private messages, PINs and raw page captures. Report sensitive vulnerabilities privately to the maintainer. Avoid posting reproduction details that expose accounts in public issues.

## Mac integration checks

After fetching dependencies, run these checks on a Mac using local sample data. You can test the Grok prototype here even while the app keeps it locked. Live playback and account actions still depend on X. The persistence check uses a dedicated test store on macOS 14 or later. The background check takes about 30 seconds. The last three video checks generate synthetic media. They require `ffmpeg` on your PATH with the `lavfi` input and the `libx264` encoder.

```sh
cargo run --locked --offline -p zitter --example check_account
cargo run --locked --offline -p zitter --example check_connections
cargo run --locked --offline -p zitter --example check_links
cargo run --locked --offline -p zitter --example check_persistence
cargo run --locked --offline -p zitter --example check_background
cargo run --locked --offline -p zitter --example check_inbox
cargo run --locked --offline -p zitter --example check_discover
cargo run --locked --offline -p zitter --example check_paging
cargo run --locked --offline -p zitter --example check_thread_paging
cargo run --locked --offline -p zitter --example check_home_tabs
cargo run --locked --offline -p zitter --example check_composer
cargo run --locked --offline -p zitter --example check_photo_composer
cargo run --locked --offline -p zitter --example check_reaction
cargo run --locked --offline -p zitter --example check_sharing
cargo run --locked --offline -p zitter --example check_follow
cargo run --locked --offline -p zitter --example check_chat
cargo run --locked --offline -p zitter --example check_chat_send
cargo run --locked --offline -p zitter --example check_grok
cargo run --locked --offline -p zitter --example check_video
cargo run --locked --offline -p zitter --example check_player
cargo run --locked --offline -p zitter --example check_video_frames
cargo run --locked --offline --release --config 'profile.release.package.zitter.debug-assertions=true' -p zitter --example check_video_rate
```

The thread paging check uses synthetic conversations in a full page, a separate scrolling panel and a dialog. It checks for gaps, repeated gestures and stale account or post references. It also checks that a hidden conversation can resume paging after it is restored.

The video rate test puts a 30 fps synthetic clip next to 48 other posts. It counts image conversions and distinct frames over three seconds and reports frame intervals. It fails below 24 fps or when the 95th percentile interval exceeds 100 ms. These measurements only cover local playback.

[Saved-session checks](docs/connecting-x.md#check-a-saved-session) use a real login. The optional public reader example below contacts FxTwitter without a login.

```sh
cargo run --locked -p zitter-api --example timeline -- ESA
```

## Source exports

Build or fetch the workspace dependencies first. With Python 3 and Rust on your path, run `python3 scripts/export-source.py --folder`. Review the resulting `open-source/` and `dist/Zitter-source.zip`. The exporter includes the desktop and API crates, their assets, examples, licenses, guides, CI workflow and build scripts. It prunes the lockfile offline. It refuses to replace an export with local changes, including a new Git checkout. Move that copy aside if you want a fresh export. Omit `--folder` to produce just the ZIP.

Review the [account access and privacy notes](README.md#account-access-and-privacy) before distributing a build.
