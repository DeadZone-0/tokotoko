use std::path::PathBuf;

use anyhow::{ensure, Context, Result};
use tokotoko_render::{contact_sheet, read_rig, Atlas, Renderer};

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let dir = PathBuf::from(args.next().context("usage: tokotoko-check <pet-dir>")?);
    ensure!(args.next().is_none(), "usage: tokotoko-check <pet-dir>");
    let rig = read_rig(&dir)?;
    let (atlas, issues) = Atlas::load_partial(&rig, &dir);
    println!("{}", rig.name);
    for part in rig.parts() {
        println!(
            "  {}  z={}  parent={}",
            part.name,
            part.z,
            part.parent.as_deref().unwrap_or("canvas")
        );
        for (variant, file) in part.image.files() {
            if let Some(variant) = variant {
                println!("    {variant}  {file}");
            } else {
                println!("    {file}");
            }
            if let Some(size) = atlas.image_size(&part.name, variant) {
                if outside(part.pivot, size.map(|value| value as f32)) {
                    eprintln!(
                        "warning {} pivot {:?} outside {} ({}x{})",
                        part.name, part.pivot, file, size[0], size[1]
                    );
                }
            }
        }

        if let Some(parent) = &part.parent {
            let parent = rig
                .parts()
                .iter()
                .find(|candidate| &candidate.name == parent)
                .expect("validated parent");
            for (variant, file) in parent.image.files() {
                if let Some(size) = atlas.image_size(&parent.name, variant) {
                    if outside(part.attach, size.map(|value| value as f32)) {
                        eprintln!(
                            "warning {} attach {:?} outside {} ({}x{})",
                            part.name, part.attach, file, size[0], size[1]
                        );
                    }
                }
            }
        } else if outside(part.attach, rig.canvas) {
            eprintln!(
                "warning {} attach {:?} outside canvas {:?}",
                part.name, part.attach, rig.canvas
            );
        }
    }
    for error in &issues {
        eprintln!("warning {error:#}");
    }

    let path = dir.join("preview.png");
    let existing = path.canonicalize().ok();
    ensure!(
        !rig.parts()
            .iter()
            .flat_map(|part| part.image.files())
            .any(|(_, file)| {
                let image = dir.join(file);
                image == path
                    || existing.as_ref().is_some_and(|path| {
                        image
                            .canonicalize()
                            .as_ref()
                            .is_ok_and(|image| image == path)
                    })
            }),
        "preview.png is used as a sprite"
    );
    let mut renderer = Renderer::new(&rig, atlas)?;
    contact_sheet(&rig, &mut renderer)?
        .save_png(&path)
        .with_context(|| format!("write {}", path.display()))?;
    for (index, name) in rig.poses.keys().enumerate() {
        println!("{} {} {name}", index / 5 + 1, index % 5 + 1);
    }
    println!("{}", path.display());
    ensure!(issues.is_empty(), "{} image error(s)", issues.len());
    Ok(())
}

fn outside(point: [f32; 2], size: [f32; 2]) -> bool {
    point
        .into_iter()
        .zip(size)
        .any(|(point, limit)| !(0.0..=limit).contains(&point))
}
