#!/bin/sh
set -eu

root="$(cd "$(dirname "$0")/.." && pwd)"
out="${1:-$root/target/macos/tokotoko.app}"
contents="$out/Contents"
macos_dir="$contents/MacOS"
resources="$contents/Resources"

for tool in cargo rustup lipo sips iconutil; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "missing required tool: $tool (run this script on macOS)" >&2
        exit 1
    fi
done

for target in aarch64-apple-darwin x86_64-apple-darwin; do
    if ! rustup target list --installed | grep -qx "$target"; then
        echo "missing rustup target: $target (run: rustup target add $target)" >&2
        exit 1
    fi
done

version="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$root/Cargo.toml" | head -n 1)"
if [ -z "$version" ]; then
    echo "could not read version from Cargo.toml" >&2
    exit 1
fi

cd "$root"
cargo build --release --locked --target aarch64-apple-darwin -p tokotoko-app
cargo build --release --locked --target x86_64-apple-darwin -p tokotoko-app

rm -rf "$out"
mkdir -p "$macos_dir" "$resources/pets"

lipo -create \
    "$root/target/aarch64-apple-darwin/release/tokotoko" \
    "$root/target/x86_64-apple-darwin/release/tokotoko" \
    -output "$macos_dir/tokotoko"
chmod +x "$macos_dir/tokotoko"

for pet in "$root"/pets/*/; do
    [ -d "$pet" ] || continue
    cp -R "$pet" "$resources/pets/"
done

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
iconset="$tmp/tokotoko.iconset"
mkdir -p "$iconset"
sips --padToHeightWidth 512 512 "$root/pets/ember/head.png" --out "$tmp/base.png" >/dev/null
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$tmp/base.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z "$double" "$double" "$tmp/base.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$resources/tokotoko.icns"

cat >"$contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>tokotoko</string>
    <key>CFBundleDisplayName</key>
    <string>tokotoko</string>
    <key>CFBundleIdentifier</key>
    <string>io.github.deadzone-0.tokotoko</string>
    <key>CFBundleExecutable</key>
    <string>tokotoko</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleIconFile</key>
    <string>tokotoko</string>
    <key>CFBundleShortVersionString</key>
    <string>${version}</string>
    <key>CFBundleVersion</key>
    <string>${version}</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>LSUIElement</key>
    <true/>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
EOF

echo "built $out"
echo "signing and notarization are manual; see README.md"
