use std::{
    env, fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::fd::{AsFd, BorrowedFd},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use glam::Vec2;
use serde::Deserialize;
use tokotoko_core::{
    brain::Mode,
    geom::{Output, Rect, Surface},
};

#[cfg(test)]
#[path = "ipc_tests.rs"]
mod tests;

const AWAKE_POLL: Duration = Duration::from_millis(33);
const ASLEEP_POLL: Duration = Duration::from_millis(250);
const MONITOR_POLL: Duration = Duration::from_millis(500);
const RECONNECT_DELAY: Duration = Duration::from_millis(250);
pub const COMMAND_TIMEOUT: Duration = Duration::from_millis(250);
const FULLSCREEN: u8 = 2;

#[derive(PartialEq)]
pub struct World {
    pub outputs: Vec<Output>,
    pub surfaces: Vec<Surface>,
    monitors: Vec<MonitorInfo>,
}

#[derive(PartialEq)]
pub struct MonitorInfo {
    id: u32,
    pub name: String,
    pub scale: u32,
    pub fullscreen: bool,
    pub workspace: String,
}

impl World {
    pub fn monitor_info(&self, id: u32) -> Option<&MonitorInfo> {
        self.monitors.iter().find(|monitor| monitor.id == id)
    }
}

pub struct Requests {
    pub clients: UnixStream,
    pub monitors: Option<UnixStream>,
}

pub struct Ipc {
    dir: PathBuf,
    display: Option<String>,
    events: Option<BufReader<UnixStream>>,
    line: Vec<u8>,
    monitors: Vec<Monitor>,
    monitor_reply: Vec<u8>,
    client_reply: Vec<u8>,
    ignore_classes: Vec<String>,
    last_poll: Option<Instant>,
    last_monitor_poll: Option<Instant>,
    refresh_monitors: bool,
    retry_at: Instant,
}

impl Ipc {
    pub fn connect() -> Result<Self> {
        let runtime = env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is unset")?;
        let root = PathBuf::from(runtime).join("hypr");
        let signature =
            env::var_os("HYPRLAND_INSTANCE_SIGNATURE").filter(|value| !value.is_empty());
        let display = env::var_os("WAYLAND_DISPLAY").unwrap_or_else(|| "wayland-0".into());
        let display = Path::new(&display)
            .file_name()
            .and_then(|name| name.to_str());
        let dir = match signature {
            Some(signature) => root.join(signature),
            None => fs::read_dir(&root)
                .with_context(|| format!("read {}", root.display()))?
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .find(|dir| display.is_some() && instance_display(dir).as_deref() == display)
                .context("no hyprland instance for this wayland display")?,
        };
        let display = instance_display(&dir).or_else(|| display.map(str::to_owned));
        let mut ipc = Self {
            dir,
            display,
            events: None,
            line: Vec::new(),
            monitors: Vec::new(),
            monitor_reply: Vec::new(),
            client_reply: Vec::new(),
            ignore_classes: Vec::new(),
            last_poll: None,
            last_monitor_poll: None,
            refresh_monitors: true,
            retry_at: Instant::now(),
        };
        ipc.reconnect()?;
        Ok(ipc)
    }

    pub fn poll(&mut self, mode: Mode, ignore_classes: &[String]) -> Result<Option<World>> {
        let result = (|| {
            self.read_events()?;
            let Some(requests) = self.request_world(mode)? else {
                return Ok(None);
            };
            let clients = read_reply(requests.clients).context("hyprland j/clients")?;
            let monitors = requests
                .monitors
                .map(read_reply)
                .transpose()
                .context("hyprland j/monitors")?;
            self.finish_world(&clients, monitors.as_deref(), ignore_classes)
        })();
        if result.is_err() {
            self.disconnect();
        }
        result
    }

    pub fn event_fd(&self) -> Option<BorrowedFd<'_>> {
        Some(self.events.as_ref()?.get_ref().as_fd())
    }

    pub fn request_cursor(&self) -> Result<UnixStream> {
        request(&self.dir, "j/cursorpos")
    }

    pub fn next_poll(&self, mode: Mode) -> Instant {
        if self.events.is_none() {
            return self.retry_at;
        }
        let now = Instant::now();
        if self.refresh_monitors {
            return now;
        }
        self.last_poll
            .map_or(now, |last| last + poll_interval(mode))
            .min(
                self.last_monitor_poll
                    .map_or(now, |last| last + MONITOR_POLL),
            )
    }

    pub fn read_events(&mut self) -> Result<()> {
        let Some(events) = self.events.as_mut() else {
            return Ok(());
        };
        loop {
            match events.read_until(b'\n', &mut self.line) {
                Ok(0) => anyhow::bail!("hyprland event socket closed"),
                Ok(_) => {
                    self.refresh_monitors |= world_event(&self.line);
                    self.line.clear();
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(error) => return Err(error).context("read hyprland events"),
            }
        }
    }

    pub fn request_world(&mut self, mode: Mode) -> Result<Option<Requests>> {
        if self.events.is_none() {
            if Instant::now() < self.retry_at {
                return Ok(None);
            }
            self.retry_at = Instant::now() + RECONNECT_DELAY;
            self.reconnect()?;
        }
        let due = self.next_poll(mode);
        let now = Instant::now();
        if now < due {
            return Ok(None);
        }
        let monitor_due = self.refresh_monitors
            || self
                .last_monitor_poll
                .is_none_or(|last| now - last >= MONITOR_POLL);
        self.last_poll = Some(now);
        let monitors = if monitor_due {
            self.last_monitor_poll = Some(now);
            self.refresh_monitors = false;
            Some(request(&self.dir, "j/monitors")?)
        } else {
            None
        };
        let clients = request(&self.dir, "j/clients")?;
        Ok(Some(Requests { clients, monitors }))
    }

    pub fn finish_world(
        &mut self,
        clients: &[u8],
        monitors: Option<&[u8]>,
        ignore_classes: &[String],
    ) -> Result<Option<World>> {
        let monitors_changed = monitors.filter(|reply| *reply != self.monitor_reply);
        if monitors_changed.is_none()
            && clients == self.client_reply
            && ignore_classes == self.ignore_classes
        {
            return Ok(None);
        }
        let windows: Vec<Client> =
            serde_json::from_slice(clients).context("decode hyprland clients")?;
        if let Some(monitors) = monitors_changed {
            self.monitors = serde_json::from_slice(monitors).context("decode hyprland monitors")?;
            self.monitor_reply.clear();
            self.monitor_reply.extend_from_slice(monitors);
        }
        self.client_reply.clear();
        self.client_reply.extend_from_slice(clients);
        self.ignore_classes.clear();
        self.ignore_classes.extend_from_slice(ignore_classes);
        Ok(Some(world(&self.monitors, &windows, ignore_classes)))
    }

    pub fn disconnect(&mut self) {
        self.events = None;
        self.line.clear();
        self.monitors.clear();
        self.monitor_reply.clear();
        self.client_reply.clear();
        self.last_poll = None;
        self.last_monitor_poll = None;
        self.refresh_monitors = true;
        self.retry_at = Instant::now() + RECONNECT_DELAY;
    }

    fn reconnect(&mut self) -> Result<()> {
        let mut connected = event_socket(&self.dir);
        if connected.is_err() {
            if let (Some(root), Some(display)) = (self.dir.parent(), &self.display) {
                let dirs = fs::read_dir(root)
                    .into_iter()
                    .flatten()
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .filter(|dir| {
                        dir != &self.dir && instance_display(dir).as_ref() == Some(display)
                    });
                for dir in dirs {
                    if let Ok(events) = event_socket(&dir) {
                        self.dir = dir;
                        connected = Ok(events);
                        break;
                    }
                }
            }
        }
        self.events =
            Some(connected.with_context(|| format!("connect to {}", self.dir.display()))?);
        self.last_poll = None;
        Ok(())
    }
}

fn poll_interval(mode: Mode) -> Duration {
    if mode == Mode::Sleep {
        ASLEEP_POLL
    } else {
        AWAKE_POLL
    }
}

pub fn cursor_position(reply: &[u8]) -> Result<Vec2> {
    #[derive(Deserialize)]
    struct Cursor {
        x: f32,
        y: f32,
    }
    let cursor: Cursor =
        serde_json::from_slice(reply).context("decode hyprland cursor position")?;
    Ok(Vec2::new(cursor.x, cursor.y))
}

fn instance_display(dir: &Path) -> Option<String> {
    let lock = fs::read_to_string(dir.join("hyprland.lock")).ok()?;
    Some(lock.lines().nth(1)?.to_owned())
}

fn event_socket(dir: &Path) -> io::Result<BufReader<UnixStream>> {
    let socket = UnixStream::connect(dir.join(".socket2.sock"))?;
    socket.set_nonblocking(true)?;
    Ok(BufReader::new(socket))
}

fn request(dir: &Path, command: &str) -> Result<UnixStream> {
    let connect = || -> io::Result<UnixStream> {
        let mut socket = UnixStream::connect(dir.join(".socket.sock"))?;
        socket.set_write_timeout(Some(COMMAND_TIMEOUT))?;
        socket.set_read_timeout(Some(COMMAND_TIMEOUT))?;
        socket.write_all(command.as_bytes())?;
        Ok(socket)
    };
    connect().with_context(|| format!("hyprland {command}"))
}

fn read_reply(mut socket: UnixStream) -> io::Result<Vec<u8>> {
    let mut reply = Vec::new();
    socket.read_to_end(&mut reply)?;
    Ok(reply)
}

fn world_event(line: &[u8]) -> bool {
    let Ok(line) = std::str::from_utf8(line) else {
        return false;
    };
    let Some((name, data)) = line.trim_end().split_once(">>") else {
        return false;
    };
    if matches!(name, "openlayer" | "closelayer") && data == "tokotoko" {
        return false;
    }
    matches!(
        name.strip_suffix("v2").unwrap_or(name),
        "openwindow"
            | "closewindow"
            | "movewindow"
            | "workspace"
            | "moveworkspace"
            | "fullscreen"
            | "monitoradded"
            | "monitorremoved"
            | "focusedmon"
            | "activewindow"
            | "changefloatingmode"
            | "activespecial"
            | "minimized"
            | "openlayer"
            | "closelayer"
            | "configreloaded"
    )
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Workspace {
    address: String,
    id: Option<i64>,
    name: String,
    #[serde(rename = "type")]
    kind: String,
}

impl Workspace {
    fn is_special(&self) -> bool {
        self.kind == "special" || self.name == "special" || self.name.starts_with("special:")
    }

    fn matches(&self, active: &Self) -> bool {
        if !self.address.is_empty() && !active.address.is_empty() {
            self.address == active.address
        } else {
            self.id.is_some() && self.id == active.id
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Monitor {
    id: u32,
    name: String,
    width: f32,
    height: f32,
    x: f32,
    y: f32,
    active_workspace: Workspace,
    special_workspace: Workspace,
    reserved: [f32; 4],
    scale: Option<f32>,
    transform: u8,
    disabled: bool,
}

impl Monitor {
    fn output(&self) -> Option<Output> {
        let scale = self.scale.unwrap_or(1.0);
        if self.disabled || self.width <= 0.0 || self.height <= 0.0 || scale <= 0.0 {
            return None;
        }
        let (w, h) = if self.transform % 2 == 1 {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        };
        let (w, h) = (w / scale, h / scale);
        let [left, top, right, bottom] = self.reserved;
        Some(Output {
            id: self.id,
            rect: Rect::new(self.x, self.y, w, h),
            work: Rect::new(
                self.x + left,
                self.y + top,
                (w - left - right).max(0.0),
                (h - top - bottom).max(0.0),
            ),
        })
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Client {
    address: String,
    stable_id: String,
    mapped: bool,
    hidden: bool,
    at: [f32; 2],
    size: [f32; 2],
    workspace: Workspace,
    floating: bool,
    pinned: bool,
    monitor: Option<i64>,
    class: String,
    fullscreen: u8,
    #[serde(rename = "focusHistoryID")]
    focus_history_id: Option<i32>,
}

fn world(monitors: &[Monitor], clients: &[Client], ignore_classes: &[String]) -> World {
    let monitors: Vec<_> = monitors
        .iter()
        .filter_map(|monitor| Some((monitor, monitor.output()?)))
        .collect();
    let mut details: Vec<_> = monitors
        .iter()
        .map(|(monitor, _)| MonitorInfo {
            id: monitor.id,
            name: monitor.name.clone(),
            scale: (monitor.scale.unwrap_or(1.0) * 120.0).round().max(1.0) as u32,
            fullscreen: false,
            workspace: if monitor.active_workspace.address.is_empty() {
                monitor
                    .active_workspace
                    .id
                    .map(|id| id.to_string())
                    .unwrap_or_default()
            } else {
                monitor.active_workspace.address.clone()
            },
        })
        .collect();
    let mut surfaces = Vec::new();
    for client in clients {
        if !client.mapped || client.hidden {
            continue;
        }
        let Some(index) = monitors
            .iter()
            .position(|(monitor, _)| client.monitor == Some(i64::from(monitor.id)))
        else {
            continue;
        };
        let monitor = monitors[index].0;
        let normal =
            !client.workspace.is_special() && client.workspace.matches(&monitor.active_workspace);
        let special =
            client.workspace.is_special() && client.workspace.matches(&monitor.special_workspace);
        if client.fullscreen & FULLSCREEN != 0 {
            details[index].fullscreen |= normal || special;
            continue;
        }
        let [w, h] = client.size;
        let pinned = client.floating && client.pinned;
        if (!normal && !pinned) || w <= 0.0 || h <= 0.0 || ignore_classes.contains(&client.class) {
            continue;
        }
        let id = u64::from_str_radix(&client.stable_id, 16)
            .ok()
            .or_else(|| u64::from_str_radix(client.address.trim_start_matches("0x"), 16).ok());
        let Some(id) = id.filter(|id| *id != 0) else {
            continue;
        };
        let [x, y] = client.at;
        let surface = Surface {
            id,
            rect: Rect::new(x, y, w, h),
            z: 0,
        };
        // Hyprland draws clients in list order within each pass, with the active tile last.
        let pass = if pinned {
            3
        } else if client.floating {
            2
        } else {
            u8::from(client.focus_history_id == Some(0))
        };
        surfaces.push((pass, surface));
    }
    surfaces.sort_by_key(|(pass, _)| *pass);
    World {
        outputs: monitors.into_iter().map(|(_, output)| output).collect(),
        surfaces: surfaces
            .into_iter()
            .enumerate()
            .map(|(z, (_, mut surface))| {
                surface.z = z as u32;
                surface
            })
            .collect(),
        monitors: details,
    }
}
