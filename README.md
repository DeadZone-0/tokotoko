# tokotoko

a small desktop pet written in rust . it walks along the top of your open windows and the bottom of your screen

hover over it to make it look at you . left click makes it hop, right click makes it flip, and you can left drag to pick it up and toss it around. if you leave it alone itll just sit, sleep, and peek over window edges or decide if to jump or not .

comes with 6 pets in `pets/`: `ember` (default), `mochi`, `pickle`, `acorn`, `nori`, and `bubbles`. nori and ember are my favs.

## install

on linux and macos you can just run the install script:

```sh
curl -fsSL [https://raw.githubusercontent.com/DeadZone-0/tokotoko/main/install.sh](https://raw.githubusercontent.com/DeadZone-0/tokotoko/main/install.sh) | sh
```

or mention a specific tag for specific release:

```sh
sh install.sh v0.1.0
```
win is coming soon

### hyprland

run it with:

```sh
tokotoko --pet ~/.local/share/tokotoko/pets/ember
```

to autostart it, add this to `hyprland.conf`:

```ini
exec-once = ~/.local/bin/tokotoko --pet ~/.local/share/tokotoko/pets/ember
```

if you use `hyprland.lua`:

```lua
hl.on("hyprland.start", function()
    hl.exec_cmd(os.getenv("HOME") .. "/.local/bin/tokotoko --pet " .. os.getenv("HOME") .. "/.local/share/tokotoko/pets/ember")
end)
```

you can also run it as a systemd user service (`~/.config/systemd/user/tokotoko.service`):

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

then `systemctl --user daemon-reload` and start it from hyprland:

```ini
exec-once = systemctl --user import-environment WAYLAND_DISPLAY HYPRLAND_INSTANCE_SIGNATURE && systemctl --user start tokotoko.service
```

tip: run `tokotoko` twice if you want two pets. they'll sit together, share a flower, or dance on the same ledge.

### kde plasma (wayland)

copy the desktop file to autostart:

```sh
cp ~/.local/share/applications/tokotoko.desktop ~/.config/autostart/
```

(if you unpacked the release tarball manually instead of using `install.sh`, fix the paths in `Exec=` first.)

it loads its own KWin script on startup and unloads it when you quit. respects plasma panels and hides when theres a fullscreen window on that monitor.

### macos

fair warning: macos is completely untested. i built and typechecked it from linux since i don't own a mac (im broke), so if something breaks please open an issue.

after `install.sh`, just open `/Applications/tokotoko.app`. there's a menu bar icon to pause, switch pets, toggle launch at login (macos 13+), or quit. you can drop custom pets in `~/Library/Application Support/tokotoko/pets`.

if you grabbed the zip manually instead of running `install.sh`, macos will probably block it since it's unsigned. clear the quarantine flag with:

```sh
xattr -dr com.apple.quarantine /Applications/tokotoko.app
```

### windows

not done yet. there's a windows zip in releases just because i was testing that the shared crates compile, so running `tokotoko.exe` right now just tells you it's unsupported and exits.

## config

lives at `~/.config/tokotoko/config.toml` (or `$XDG_CONFIG_HOME/tokotoko/config.toml`).

cli flags:
- `--pet <dir>` overrides `pet_path`
- `--backend <name>` picks `hyprland`, `kde`, or `macos`
- `--config <path>` uses a different config file
- `--list-windows` prints detected windows/ledges and exits
- `--verbose` debug logs on stderr

defaults:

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
hard_landing_speed = 300.0
landing_seconds = 0.2
hop_range = 130.0
hop_height = 62.0

[behaviour.weights]
walk = 5.0
run = 1.0
sit = 2.0
play = 3.0
turn = 4.0
hop = 3.0
```

## making a pet

a pet pack is just a folder with a `rig.toml` and transparent PNG parts. check [pets/README.md](pets/README.md) for how the rig format works, plus `tokotoko-check` and `tokotoko-sandbox` for previewing.

## things to do

- [ ] windows support
- [ ] make pets interact with yuki (my other project, it snows on your desktop)
- [ ] still thinking

## known issues

- no x11 support, wayland only
- hyprland: havent tested how it handles a live compositor restart
- kde: only one pet per session right now. tested on plasma 6.8.3, autostart and notification popups arent really tested yet
- macos: never actually run on a real mac and unsigned. also ignores window titles so it doesn't ask for screen recording permission
- windows: doesn't exist yet

## building from source (why would you even wanna do this)

install rust stable and run:

```sh
cargo build --release --locked -p tokotoko-app
```

on ubuntu you'll probably need:

```sh
sudo apt-get install libwayland-dev libxkbcommon-dev pkg-config
```

on macos, to build the universal `.app` bundle:

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
./scripts/bundle-macos.sh
```

if apple silicon complains when running your local build:

```sh
codesign --force --deep --sign - target/macos/tokotoko.app
```
