use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use anyhow::{ensure, Result};
use tokotoko_core::rig::Rig;
use tokotoko_render::{read_rig, Atlas, Renderer};

pub(crate) struct Pack {
    dir: PathBuf,
    pub rig: Rig,
    pub renderer: Renderer,
    files: BTreeMap<PathBuf, Option<(SystemTime, u64)>>,
}

impl Pack {
    pub(crate) fn load(dir: PathBuf, scale: f32) -> Result<Self> {
        let rig_path = dir.join("rig.toml");
        let rig_stamp = stamp(&rig_path);
        let mut rig = read_rig(&dir)?;
        rig.scale *= scale;
        let mut files: BTreeMap<_, _> = rig
            .parts()
            .iter()
            .flat_map(|part| part.image.files())
            .map(|(_, file)| {
                let path = dir.join(file);
                let current = stamp(&path);
                (path, current)
            })
            .collect();
        files.insert(rig_path, rig_stamp);
        let renderer = Renderer::new(&rig, Atlas::load(&rig, &dir)?)?;
        let pack = Self {
            dir,
            rig,
            renderer,
            files,
        };
        ensure!(!pack.changed(), "pet files changed during load");
        Ok(pack)
    }

    pub(crate) fn reload(&self, scale: f32) -> Result<Option<Self>> {
        if self.changed() {
            return Ok(Some(Self::load(self.dir.clone(), scale)?));
        }
        Ok(None)
    }

    fn changed(&self) -> bool {
        self.files
            .iter()
            .any(|(path, previous)| stamp(path) != *previous)
    }
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}
