# tokotoko

tokotoko is a desktop pet written in Rust. It walks along the top edges of open windows in Hyprland and KDE Plasma on Wayland.

Run it from the checkout with `cargo run -p tokotoko-app`. Pick a pet pack with `-- --pet pets/<name>` or list surfaces and ledges with `-- --list-windows`. Choose a backend with `-- --backend hyprland` or `-- --backend kde`.

X11 sessions are unsupported.

Hover to say hello, click for a little boing, or right-click for a flip. You can pick the pet up with a left-button drag. It also grooms itself, hops for fun, and peeks over ledges.

At a ledge, the pet waits to see if it can make the jump. On Hyprland, run tokotoko twice to see pets sit together, share a flower, or dance when they meet on the same ledge.

ig they do smth finally

Ember is the default pet. Use `-- --pet pets/<name>` to try Mochi the rabbit, Pickle the frog, Acorn the raccoon, Nori the ghost cat, or Bubbles the axolotl.

Settings go in `$XDG_CONFIG_HOME/tokotoko/config.toml`, or `~/.config/tokotoko/config.toml` when `XDG_CONFIG_HOME` is unset. Use `--config <path>` for a different file and `--verbose` for debug logs.

## Hyprland startup

Build with `cargo build --release -p tokotoko-app` and add this line to `hyprland.conf` with your checkout path.

```ini
exec-once = /path/to/tokotoko/target/release/tokotoko --pet /path/to/tokotoko/pets/ember
```

In `hyprland.lua`, use the same command in a startup hook.

```lua
hl.on("hyprland.start", function()
    hl.exec_cmd("/path/to/tokotoko/target/release/tokotoko --pet /path/to/tokotoko/pets/ember")
end)
```

For a systemd user service, save this as `~/.config/systemd/user/tokotoko.service`. Replace the paths with your checkout path.

```ini
[Unit]
Description=Tokotoko desktop pet
PartOf=graphical-session.target

[Service]
Type=exec
ExecStart=/path/to/tokotoko/target/release/tokotoko --pet /path/to/tokotoko/pets/ember
Restart=on-failure
RestartSec=2
```

Run `systemctl --user daemon-reload` and use this `exec-once` line to start the service with Hyprland's session variables.

```ini
exec-once = systemctl --user import-environment WAYLAND_DISPLAY HYPRLAND_INSTANCE_SIGNATURE && systemctl --user start tokotoko.service
```

For Lua, pass the service command to `hl.exec_cmd` in the same startup hook.

## KDE Plasma startup

Tested on Plasma 6.8.3 with Wayland. tokotoko loads its KWin script at startup and unloads it on exit. The floor follows the work area set by Plasma panels. The pet hides on outputs with a fullscreen window. tokotoko currently runs one instance per KDE session.

Build with `cargo build --release -p tokotoko-app`. Copy [tokotoko.desktop](tokotoko.desktop) to `~/.config/autostart/tokotoko.desktop` and replace both checkout paths in its `Exec` line.

## macOS

Run `cargo run -p tokotoko-app -- --backend macos` on a Mac. The pet walks along the main display's work area. Use the menu bar item to pause, pick a pet pack, or quit.
