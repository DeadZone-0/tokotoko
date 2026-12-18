use std::fs;

use anyhow::{ensure, Context, Result};
use calloop::channel::{self, Channel, Sender};
use zbus::blocking::{connection::Builder, Proxy};

use crate::World;

const NAME: &str = "org.perch.Pet";
const PATH: &str = "/org/perch/Pet";
const SCRIPT: &str = "tokotoko-perch";

struct Pet {
    updates: Sender<World>,
    ignore_classes: Vec<String>,
}

#[zbus::interface(name = "org.perch.Pet")]
impl Pet {
    fn update(&self, json: &str) -> zbus::fdo::Result<()> {
        let world = World::from_json(json, &self.ignore_classes)
            .map_err(|error| zbus::fdo::Error::InvalidArgs(format!("{error:#}")))?;
        self.updates
            .send(world)
            .map_err(|_| zbus::fdo::Error::Failed("perch stopped".into()))
    }
}

pub struct Service {
    scripting: Proxy<'static>,
    _script: tempfile::TempDir,
}

impl Service {
    pub fn start(ignore_classes: Vec<String>) -> Result<(Self, Channel<World>)> {
        let (updates, snapshots) = channel::channel();
        let connection = Builder::session()?
            .serve_at(
                PATH,
                Pet {
                    updates,
                    ignore_classes,
                },
            )?
            .name(NAME)?
            .build()
            .context("register org.perch.Pet")?;
        let directory = tempfile::tempdir().context("create kwin script directory")?;
        let script = directory.path().join("perch.js");
        fs::write(&script, include_str!("../../../kwin/perch.js")).context("write kwin script")?;
        let path = script.to_str().context("kwin script path is not utf-8")?;
        let scripting = Proxy::new_owned(
            connection,
            "org.kde.KWin",
            "/Scripting",
            "org.kde.kwin.Scripting",
        )?;
        if scripting.call::<_, _, bool>("isScriptLoaded", &(SCRIPT,))? {
            ensure!(
                scripting.call::<_, _, bool>("unloadScript", &(SCRIPT,))?,
                "unload stale kwin script"
            );
        }
        let id: i32 = scripting
            .call("loadScript", &(path, SCRIPT))
            .context("load kwin script")?;
        ensure!(id >= 0, "kwin rejected perch.js");
        // KWin reads the script asynchronously after start returns.
        let service = Self {
            scripting,
            _script: directory,
        };
        let _: () = service
            .scripting
            .call("start", &())
            .context("start kwin scripts")?;
        Ok((service, snapshots))
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self
            .scripting
            .call::<_, _, bool>("unloadScript", &(SCRIPT,));
    }
}
