#!/bin/bash
# Build a locally signed app bundle for the current Mac.
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ $(uname -s) != Darwin ]]; then
    echo "Run this script on macOS." >&2
    exit 1
fi

# Panic locations can include the builder's full Cargo cache path, even
# with symbols stripped. Encode each flag separately for paths with spaces.
separator=$'\x1f'
flags=${RUSTFLAGS:-}
encoded=${CARGO_ENCODED_RUSTFLAGS:-${flags// /$separator}}
for mapping in "$HOME=~" "${CARGO_HOME:-$HOME/.cargo}=/cargo" "$PWD=."; do
    encoded="${encoded:+$encoded$separator}--remap-path-prefix=$mapping"
done
CARGO_ENCODED_RUSTFLAGS="$encoded" cargo build --release --locked --package zitter --bin zitter --target-dir target

app=target/release/Zitter.app
icon=desktop/assets/icon.png
iconset=target/release/Zitter.iconset
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$iconset"

for size in 16 32 128 256 512; do
    base="$iconset/icon_${size}x${size}"
    sips -z "$size" "$size" "$icon" --out "$base.png" >/dev/null
    sips -z "$((size * 2))" "$((size * 2))" "$icon" --out "$base@2x.png" >/dev/null
done
iconutil --convert icns --output "$app/Contents/Resources/Zitter.icns" "$iconset"

install -m 755 target/release/zitter "$app/Contents/MacOS/zitter"
install -m 644 scripts/Info.plist "$app/Contents/Info.plist"
install -m 644 LICENSE "$app/Contents/Resources/LICENSE.txt"
install -m 644 desktop/assets/*-LICENSE.txt "$app/Contents/Resources/"
plutil -lint "$app/Contents/Info.plist"
# Sign after adding every resource. The bundle identifier is also used by
# Notification Center. Distribution still requires a Developer ID and notarization.
codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict "$app"
echo "Built $app"
