use std::{fs, path::Path};

use anyhow::Result;
use tokotoko_render::{contact_sheet, read_rig, Atlas, Renderer};

fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = root.join("pets/ember");
    let rig = read_rig(&dir)?;
    let mut renderer = Renderer::new(&rig, Atlas::load(&rig, &dir)?)?;
    for (index, name) in rig.poses.keys().enumerate() {
        println!("{} {} {name}", index / 5 + 1, index % 5 + 1);
    }
    let target = root.join("target");
    fs::create_dir_all(&target)?;
    let path = target.join("preview.png");
    contact_sheet(&rig, &mut renderer)?.save_png(&path)?;
    println!("{}", path.display());
    Ok(())
}
