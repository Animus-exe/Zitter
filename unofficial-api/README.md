# Zitter’s unofficial X API

`zitter-api` is the Rust library behind [Zitter](../README.md). It runs inside your application and builds independently of the desktop app. You can [try it offline](#try-an-offline-example) with a few lines of Rust, then follow the guide that fits your project.

## Developer guides

| Guide | What you can build |
| --- | --- |
| [Public feeds and conversations](docs/public-reads.md) | Load public posts with Tokio, handle partial results and page through replies. |
| [Timeline snapshots](docs/snapshots.md) | Decode a post, distinguish missing controls from inactive ones and keep filtered rows consistent. |
| [Signed-in account integration](docs/account-integration.md) | Connect the library to Zitter’s permission checks, WebKit session and native controls. |
| [Official X API publishing](docs/publishing.md) | Check inputs and handle confirmation when publishing through the separate OAuth client. |

**Account risk** — The Mac app runs scripts on the X website. This can lead to permanent account suspension, even when the user initiates each action. Read [X’s automation rules](https://help.x.com/en/rules-and-policies/x-automation) and [Zitter’s account guide](../docs/connecting-x.md) before using a real session.

## Build the library

From the repository root, use stable Rust with edition 2024 support. These commands build the library, test it and generate the API reference at `target/doc/zitter_api/index.html`.

```sh
cargo build --locked -p zitter-api
cargo test --locked -p zitter-api
cargo doc --locked --no-deps -p zitter-api
```

If your crate sits next to [`unofficial-api/`](Cargo.toml), add the following dependency to your `Cargo.toml`. For other layouts, adjust the path relative to your manifest.

```toml
[dependencies]
zitter-api = { path = "../unofficial-api" }
```

## Try an offline example

Cargo uses a hyphen in `zitter-api`. In Rust, import it with an underscore as `zitter_api`. [`links::scan`](src/links.rs) classifies links without fetching them. Its byte offsets refer to the original UTF-8 text, so the emoji before the mention needs no special handling.

```rust
use zitter_api::links::{Target, scan};

fn main() {
    let text = "👋 @writer shared #Rust";
    let links = scan(text);
    assert_eq!(&text[links[0].range.clone()], "@writer");
    assert_eq!(links[0].target, Target::Profile("writer".into()));
    assert_eq!(links[1].target, Target::Search("#Rust".into()));
}
```

All Rust examples in these guides run as documentation tests. After fetching dependencies, run them without network access.

```sh
cargo test --locked --offline -p zitter-api --doc
```

## Where to contribute

Start with [the crate root](src/lib.rs) for exported types. The [desktop app](../desktop/src/main.rs) owns the interface, session and permission checks. Keep real account data, credentials, generated scripts and private messages out of tests, logs and issue reports. See [Contributing](../CONTRIBUTING.md) and the [MIT license](../LICENSE).

## Browse the offline documentation

The searchable guide includes the four walkthroughs, Rustdoc, source links, and the [engineering notes](../docs/engineering.md). It opens as local HTML without a web server. To build the site, install Rust and Node.js 20 or later and run these commands from the repository root. Only the documentation build needs Node.js.

```sh
cargo fetch --locked
npm --prefix scripts/guide ci --ignore-scripts
npm --prefix scripts/guide run build
```

Open `dist/api-docs/index.html` in a browser. Use **⌘K** or **Ctrl K** to search and **Esc** to close the results. To share the guide, keep the complete `api-docs` directory together. The build generates a fresh copy of the Rust reference from cached dependencies.
