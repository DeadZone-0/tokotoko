use std::{
    io::{ErrorKind, Read},
    os::unix::net::UnixStream,
};
use tokotoko_hyprland::ipc::{cursor_position, COMMAND_TIMEOUT};

use super::*;

pub(super) struct Pending {
    since: Instant,
    tokens: Vec<RegistrationToken>,
    clients: Option<Vec<u8>>,
    monitors: Option<Vec<u8>>,
    need_monitors: bool,
}

impl App {
    pub(super) fn refresh_world(&mut self, handle: &LoopHandle<'_, App>) -> Result<()> {
        if let Some(error) = self.ipc_error.take() {
            return Err(error);
        }
        if let Some(pending) = &self.pending {
            if pending.clients.is_some() && (!pending.need_monitors || pending.monitors.is_some()) {
                let pending = self.pending.take().context("no pending world")?;
                if let Some(world) = self.ipc.finish_world(
                    pending.clients.as_deref().context("no client reply")?,
                    pending.monitors.as_deref(),
                    &self.config.ignore_window_classes,
                )? {
                    if self.scene.world.is_none() {
                        log::debug!("world connected with {} outputs", world.outputs.len());
                    }
                    self.scene.set_world(world, self.config.floor);
                    self.offline = false;
                }
            } else {
                anyhow::ensure!(
                    pending.since.elapsed() < COMMAND_TIMEOUT,
                    "hyprland command timed out"
                );
                return Ok(());
            }
        }

        let requests = self.ipc.request_world(self.poll_mode())?;
        if self.event_source.is_none() {
            if let Some(fd) = self.ipc.event_fd() {
                self.event_source = Some(handle.insert_source(
                    Generic::new(fd.try_clone_to_owned()?, Interest::READ, PollMode::Level),
                    |_, _, app| match app.ipc.read_events() {
                        Ok(()) => Ok(PostAction::Continue),
                        Err(error) => {
                            app.ipc_error = Some(error);
                            app.event_source = None;
                            Ok(PostAction::Remove)
                        }
                    },
                )?);
            }
        }
        if let Some(requests) = requests {
            let mut pending = Pending {
                since: Instant::now(),
                tokens: Vec::new(),
                clients: None,
                monitors: None,
                need_monitors: requests.monitors.is_some(),
            };
            pending
                .tokens
                .push(watch_reply(handle, requests.clients, false)?);
            if let Some(socket) = requests.monitors {
                match watch_reply(handle, socket, true) {
                    Ok(token) => pending.tokens.push(token),
                    Err(error) => {
                        handle.remove(pending.tokens[0]);
                        return Err(error);
                    }
                }
            }
            self.pending = Some(pending);
        }
        Ok(())
    }

    pub(super) fn poll_cursor(&mut self, handle: &LoopHandle<'_, App>) {
        let now = Instant::now();
        let pressed = self.scene.press_started().is_some();
        if let Some((token, since)) = self.cursor_source {
            if pressed && now - since < COMMAND_TIMEOUT {
                return;
            }
            handle.remove(token);
            self.cursor_source = None;
        }
        if !pressed || now < self.next_cursor {
            return;
        }
        self.next_cursor = now + STEP;
        let Ok(socket) = self.ipc.request_cursor() else {
            return;
        };
        if socket.set_nonblocking(true).is_err() {
            return;
        }
        let mut bytes = Vec::new();
        if let Ok(token) = handle.insert_source(
            Generic::new(socket, Interest::READ, PollMode::Level),
            move |_, socket, app| match (&**socket).read_to_end(&mut bytes) {
                Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(PostAction::Continue),
                result => {
                    if result.is_ok() {
                        if let Ok(position) = cursor_position(&bytes) {
                            app.scene.drag_to(position, now);
                        }
                    }
                    app.cursor_source = None;
                    Ok(PostAction::Remove)
                }
            },
        ) {
            self.cursor_source = Some((token, now));
        }
    }

    pub(super) fn lose_world(&mut self, handle: &LoopHandle<'_, App>, error: anyhow::Error) {
        if !self.offline {
            log::warn!("hyprland ipc disconnected: {error:#}");
        }
        self.offline = true;
        self.ipc.disconnect();
        if let Some(token) = self.event_source.take() {
            handle.remove(token);
        }
        if let Some(pending) = self.pending.take() {
            for token in pending.tokens {
                handle.remove(token);
            }
        }
        self.scene.world = None;
        self.scene.lose_pointer();
        self.target = None;
    }
}

fn watch_reply(
    handle: &LoopHandle<'_, App>,
    socket: UnixStream,
    monitors: bool,
) -> Result<RegistrationToken> {
    socket.set_nonblocking(true)?;
    let mut bytes = Vec::new();
    Ok(handle.insert_source(
        Generic::new(socket, Interest::READ, PollMode::Level),
        move |_, socket, app| {
            let Some(pending) = &mut app.pending else {
                return Ok(PostAction::Remove);
            };
            match (&**socket).read_to_end(&mut bytes) {
                Ok(_) => {
                    let reply = if monitors {
                        &mut pending.monitors
                    } else {
                        &mut pending.clients
                    };
                    *reply = Some(std::mem::take(&mut bytes));
                    Ok(PostAction::Remove)
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(PostAction::Continue),
                Err(error) => {
                    app.ipc_error =
                        Some(anyhow::Error::new(error).context("read hyprland command reply"));
                    Ok(PostAction::Remove)
                }
            }
        },
    )?)
}
