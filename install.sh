#!/bin/sh
set -eu

repo="DeadZone-0/tokotoko"

fail() {
    printf '%s\n' "$*" >&2
    exit 1
}

command -v curl >/dev/null 2>&1 || fail "install curl and try again"

os="$(uname -s)"
arch="$(uname -m)"
tag="${1:-}"

if [ -z "$tag" ]; then
    tag="$(curl --proto '=https' --proto-redir '=https' -fsSL \
        "https://api.github.com/repos/$repo/releases/latest" \
        | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' \
        | head -n 1)"
    [ -n "$tag" ] || fail "could not find the latest release tag"
fi

tmp="$(mktemp -d)"
trap 'rm -rf -- "$tmp"' EXIT

base="https://github.com/$repo/releases/download/$tag"

case "$os" in
    Linux)
        [ "$arch" = "x86_64" ] || fail "no linux release archive for $arch (build from source)"
        command -v tar >/dev/null 2>&1 || fail "install tar and try again"
        archive="tokotoko-${tag}-linux-x86_64.tar.gz"
        curl --proto '=https' --proto-redir '=https' -fLsS -o "$tmp/$archive" "$base/$archive" \
            || fail "could not download $archive"
        tar -xzf "$tmp/$archive" -C "$tmp"
        src="$tmp/tokotoko-${tag}-linux-x86_64"

        bin_dir="${TOKOTOKO_INSTALL_DIR:-${HOME:?set HOME or TOKOTOKO_INSTALL_DIR}/.local/bin}"
        data_dir="${XDG_DATA_HOME:-${HOME:?}/.local/share}"
        pets_dir="$data_dir/tokotoko/pets"
        desktop_dir="$data_dir/applications"

        mkdir -p -- "$bin_dir" "$pets_dir" "$desktop_dir"
        install -m 755 -- "$src/tokotoko" "$bin_dir/tokotoko"
        for pet in "$src"/pets/*/; do
            [ -d "$pet" ] || continue
            name="$(basename "$pet")"
            rm -rf -- "$pets_dir/$name"
            cp -R -- "$pet" "$pets_dir/$name"
        done

        cat >"$desktop_dir/tokotoko.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=tokotoko
Exec="$bin_dir/tokotoko" --pet "$pets_dir/ember"
Terminal=false
EOF

        printf 'installed %s/tokotoko (%s)\n' "$bin_dir" "$tag"
        printf 'pets in %s\n' "$pets_dir"
        case ":${PATH:-}:" in
            *":$bin_dir:"*) ;;
            *) printf 'add %s to your PATH to run tokotoko by name\n' "$bin_dir" ;;
        esac
        ;;
    Darwin)
        case "$arch" in
            arm64|x86_64) ;;
            *) fail "unsupported macOS architecture: $arch" ;;
        esac
        command -v ditto >/dev/null 2>&1 || fail "missing ditto"
        archive="tokotoko-${tag}-macos-universal.zip"
        curl --proto '=https' --proto-redir '=https' -fLsS -o "$tmp/$archive" "$base/$archive" \
            || fail "could not download $archive"
        ditto -x -k "$tmp/$archive" "$tmp/out"

        if [ -n "${TOKOTOKO_APP_DIR:-}" ]; then
            app_dir="$TOKOTOKO_APP_DIR"
        elif [ -w /Applications ]; then
            app_dir="/Applications"
        else
            app_dir="${HOME:?}/Applications"
        fi
        mkdir -p -- "$app_dir"
        rm -rf -- "$app_dir/tokotoko.app"
        mv -- "$tmp/out/tokotoko.app" "$app_dir/tokotoko.app"
        if command -v xattr >/dev/null 2>&1; then
            xattr -dr com.apple.quarantine "$app_dir/tokotoko.app" 2>/dev/null || true
        fi
        printf 'installed %s/tokotoko.app (%s)\n' "$app_dir" "$tag"
        printf 'open "%s/tokotoko.app"\n' "$app_dir"
        ;;
    *)
        fail "unsupported OS: $os (Windows has no desktop backend yet; see README.md)"
        ;;
esac
