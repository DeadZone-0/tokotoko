# tokotoko

tokotoko is a small desktop pet written in Rust. It walks along the top edges of open windows and the bottom of each screen work area. It draws inside a small transparent window that follows the pet, never a fullscreen overlay.

![tokotoko walking across windows (gif placeholder)](docs/demo.gif)

Hover to make it look at you. Click for a small hop. Right-click for a flip. Drag with the left button to pick it up and toss it. It also sits, sleeps, grooms itself, and peeks over window edges.

Six pet packs ship in `pets/`: `ember` (default), `mochi`, `pickle`, `acorn`, `nori`, and `bubbles`.    norii and ember ma fav 

## Install

Release archives are published on GitHub when a version tag (`v*`) is pushed.

On Linux (`x86_64`) and macOS, you can use `install.sh` to install the latest release:

```sh
curl -fsSL https://raw.githubusercontent.com/DeadZone-0/tokotoko/main/install.sh | sh
```

Pass a tag (for example `v0.1.0`) to pin a version:

```sh
sh install.sh v0.1.0
```

- Linux installs the binary to `~/.local/bin` (override with `TOKOTOKO_INSTALL_DIR`), pets to `~/.local/share/tokotoko/pets`, and a desktop entry to `~/.local/share/applications/tokotoko.desktop`.
- macOS installs `tokotoko.app` to `/Applications` (or `~/Applications` if not writable; override with `TOKOTOKO_APP_DIR`) and strips the `com.apple.quarantine` flag.
- Windows is not handled by `install.sh` yet cuz its not done duh .

### Hyprland (Wayland)

After running `install.sh`, run `tokotoko --pet ~/.local/share/tokotoko/pets/ember` (or unpack `tokotoko-<version>-linux-x86_64.tar.gz` manually).

To start it with Hyprland, add this to `hyprland.conf`:

```ini
exec-once = ~/.local/bin/tokotoko --pet ~/.local/share/tokotoko/pets/ember
```

In `hyprland.lua`:

```lua
hl.on("hyprland.start", function()
    hl.exec_cmd(os.getenv("HOME") .. "/.local/bin/tokotoko --pet " .. os.getenv("HOME") .. "/.local/share/tokotoko/pets/ember")
end)
```

If you prefer a systemd user service, put this at `~/.config/systemd/user/tokotoko.service`:

```ini
[Unit]
Description=tokotoko desktop pet
PartOf=graphical-session.target

[Service]
Type=exec
ExecStart=%h/.local/bin/tokotoko --pet %h/.local/share/tokotoko/pets/ember
Restart=on-failure
RestartSec=2
```

Then run `systemctl --user daemon-reload` and start it from Hyprland:

```ini
exec-once = systemctl --user import-environment WAYLAND_DISPLAY HYPRLAND_INSTANCE_SIGNATURE && systemctl --user start tokotoko.service
```

Run `tokotoko` twice on Hyprland if you want two pets to sit together, share a flower, or dance on the same ledge.

### KDE Plasma (Wayland)

After running `install.sh`, copy `~/.local/share/applications/tokotoko.desktop` to `~/.config/autostart/tokotoko.desktop`. The paths are already filled in.

If you unpack `tokotoko-<version>-linux-x86_64.tar.gz` manually instead, copy its `tokotoko.desktop` to `~/.config/autostart/tokotoko.desktop` and update both paths in its `Exec` line.

tokotoko loads its embedded KWin script on startup and unloads it on exit. It reads the panel work area and hides on outputs with a fullscreen window.

### macOS

macOS support is unverified. It was built and typechecked from Linux, not run on macOS hardware ( ye am poor).

After running `install.sh`, open `/Applications/tokotoko.app` (or `~/Applications/tokotoko.app`). The script already strips the `com.apple.quarantine` flag.

If you download and unzip `tokotoko-<version>-macos-universal.zip` manually instead, move `tokotoko.app` to `/Applications`. The release app is not signed with an Apple Developer ID or notarized, so remove the quarantine flag if macOS blocks it:

```sh
xattr -dr com.apple.quarantine /Applications/tokotoko.app
```

If you build `tokotoko.app` yourself on Apple Silicon and macOS refuses to run the repacked bundle, ad hoc sign it locally:

```sh
codesign --force --deep --sign - target/macos/tokotoko.app
```

Use the menu bar item to pause, toggle Launch at Login (`SMAppService`, macOS 13 and later), pick a pet pack, or quit. Pets load from `~/Library/Application Support/tokotoko/pets` first, then from `tokotoko.app/Contents/Resources/pets`.

Manual Developer ID signing and notarization (not automated by the build script):

```sh
codesign --force --deep --options runtime --timestamp \
  --sign "Developer ID Application: Your Name (TEAMID)" \
  target/macos/tokotoko.app
ditto -c -k --keepParent target/macos/tokotoko.app target/macos/tokotoko.zip
xcrun notarytool submit target/macos/tokotoko.zip \
  --keychain-profile "your-profile" --wait
xcrun stapler staple target/macos/tokotoko.app
spctl --assess --type execute --verbose target/macos/tokotoko.app
```

### Windows

Download `tokotoko-<version>-windows-x86_64.zip` and unpack it.

There is no Windows desktop backend yet. Right now the Windows build only verifies that the shared crates compile; running `tokotoko.exe` prints a message that only Hyprland, KDE Plasma, and macOS are supported and exits. i was testing these stuffs so yea i pre planned it 

## Config file

Config lives at `$XDG_CONFIG_HOME/tokotoko/config.toml`, or `~/.config/tokotoko/config.toml` when `XDG_CONFIG_HOME` is unset or relative. Pass `--config <path>` to use another file.

Useful flags:
- `--pet <dir>` overrides `pet_path`.
- `--backend <name>` picks `hyprland`, `kde`, or `macos`.
- `--list-windows` prints detected surfaces and ledges, then exits.
- `--verbose` turns on debug logs on stderr.

All options and their defaults:

```toml
pet_path = "pets/ember"
scale = 1.0
fps_limit = 60
floor = true
experimental_humanoid = false
ignore_window_classes = []

[tuning]
gravity = 1400.0
walk_speed = 100.0
run_speed = 220.0
max_fall_speed = 1100.0
edge_margin = 2.0
snap_down = 1.0
snap_up = 2.0
wall_bounce = 0.4

[behaviour]
idle_seconds = [1.5, 4.0]
sit_seconds = [3.0, 6.0]
walk_seconds = 2.4
run_seconds = 1.4
sleep_after_idle = 12.0
nap_seconds = 9.0
curious_radius = 95.0
curious_seconds = 2.0
startle_radius = 36.0
startle_speed = 800.0
startle_height = 22.0
startled_seconds = 0.45
startle_cooldown = 2.0
hard_landing_sp
## KDE Plasma startup

Tested on Plasma 6.8.3 with Wayland. tokotoko loads its KWin script at startup and unloads it on exit. The floor follows the work area set by Plasma panels. The pet hides on outputs with a fullscreen window. tokotoko currently runs one instance per KDE session.

Build with `cargo build --release -p tokotoko-aepp`. Copy [tokotoko.desktop](tokotoko.desktop) to `~/.config/autostart/tokotoko.desktop` and replace both checkout paths in its `Exec` line.
ed = 300.0
landing_seconds = 0.2
hop_range = 130.0
hop_height = 62.0

[behaviour.weights]
walk = 5.0
run = 1.0
sit = 2.0
play = 3.0

Validation rules:
- `scale`, `gravity`, `walk_speed`, `run_speed`, and `max_fall_speed` must be positive and finite.
- `fps_limit` must be greater than `0`.
- `wall_bounce` must be between `0.0` and `1.0`.
- `idle_seconds` and `sit_seconds` must be `[min, max]` with `min <= max`.
- All other timing, margin, radius, speed, height, and weight values must be zero or positive and finite.
turn = 4.0
```
## Making a pet
hop = 3.0
A pet pack is a folder with `rig.toml` and transparent PNG parts. See [pets/README.md](pets/README.md) for the file format, rig fields, `tokotoko-check` contact sheet tool, and live preview in `tokotoko-sandbox`.


## things to do 

- [ ] windows support
- [ ] make pets interact with yuki ( my other project, it snows on ur desktop)
- [ ] still thinking  



## Known issues

### Hyprland
- X11 sessions are not supported.
- Compositor restart recovery has not been tested on a live restart.

### KDE Plasma
- Runs one instance per KDE session.
- Tested on Plasma 6.8.3 with Wayland. notification popups, and login autostart are untested.
- X11 sessions are not supported.

### macOS
- Built and checked from Linux; native linking, `CGWindowListCopyWindowInfo` output, Screen Recording denied behavior, notched fullscreen geometry, Mission Control detection, Retina switching, `SMAppService` registration, and `bundle-macos.sh` have not been tested on macOS hardware yet.
- Release bundles are unsigned and unnotarized.
- Window titles need Screen Recording permission, so tokotoko ignores window titles and only reads geometry, layer, pid, alpha, and owner name.

### Windows
- No Windows backend yet. `tokotoko.exe` builds in CI, prints the unsupported platform message, and exits.

## Building from source ( why do u even wanna do it )

Install Rust stable and run:

```sh
cargo build --release --locked -p tokotoko-app
cargo test --locked --workspace
```

On Ubuntu, install the Wayland dev packages if you want them available locally:

```sh
sudo apt-get install libwayland-dev libxkbcommon-dev pkg-config
```

To build the universal macOS app bundle on a Mac:

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
./scripts/bundle-macos.sh
```

The script writes `target/macos/tokotoko.app` (pass a path as the first argument to change it). It builds `tokotoko.icns` from `pets/ember/head.png` with `sips` and `iconutil`. Signing and notarization stay manual.

To check your edits:

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```
