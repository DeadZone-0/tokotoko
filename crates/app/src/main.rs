#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
mod backend;
#[cfg(target_os = "linux")]
mod bubble;
#[cfg(target_os = "linux")]
mod peers;
#[cfg(target_os = "linux")]
mod reactions;
#[cfg(target_os = "linux")]
mod scene;
#[cfg(target_os = "linux")]
mod social;

#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<()> {
    use anyhow::{ensure, Context};
    use std::{convert::Infallible, path::PathBuf};
    use tokotoko_core::ledge::ledges;

    let mut args = pico_args::Arguments::from_env();
    let list = args.contains("--list-windows");
    let verbose = args.contains("--verbose");
    let backend: Option<String> = args.opt_value_from_str("--backend")?;
    let pet =
        args.opt_value_from_os_str("--pet", |path| Ok::<_, Infallible>(PathBuf::from(path)))?;
    let config =
        args.opt_value_from_os_str("--config", |path| Ok::<_, Infallible>(PathBuf::from(path)))?;
    ensure!(
        args.finish().is_empty(),
        "usage: tokotoko [--pet <dir>] [--config <path>] [--list-windows] [--verbose] [--backend <name>]"
    );

    log::set_logger(&Stderr).map_err(|error| anyhow::anyhow!("{error}"))?;
    log::set_max_level(if verbose {
        log::LevelFilter::Debug
    } else {
        log::LevelFilter::Warn
    });
    let config = read_config(config.as_deref())?;
    let backend = backend::Kind::select(backend.as_deref())?;
    if list {
        let world = backend
            .list(&config.ignore_window_classes)?
            .context("backend returned no window snapshot")?;
        println!("surfaces");
        for surface in &world.surfaces {
            println!("id={} z={} {:?}", surface.id, surface.z, surface.rect);
        }
        println!("ledges");
        for ledge in ledges(&world.surfaces, &world.outputs, 1.0) {
            if config.floor || ledge.surface.is_some() {
                println!("{ledge:?}");
            }
        }
        return Ok(());
    }

    let pet = pet.unwrap_or_else(|| config.pet_path.clone());
    let pet = if pet == std::path::Path::new("pets/ember") && !pet.exists() {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../pets/ember")
    } else {
        pet
    };
    app::run(config, &pet, backend)
}

#[cfg(target_os = "linux")]
fn read_config(
    explicit: Option<&std::path::Path>,
) -> anyhow::Result<tokotoko_core::config::Config> {
    use anyhow::Context;
    use std::{env, fs, io::ErrorKind, path::PathBuf};
    use tokotoko_core::config::Config;

    let default = || {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
            .map(|dir| dir.join("tokotoko/config.toml"))
    };
    let path = explicit.map(ToOwned::to_owned).or_else(default);
    let Some(path) = path else {
        return Ok(Config::default());
    };
    match fs::read_to_string(&path) {
        Ok(input) => Config::from_toml(&input).with_context(|| format!("parse {}", path.display())),
        Err(error) if error.kind() == ErrorKind::NotFound && explicit.is_none() => {
            Ok(Config::default())
        }
        Err(error) => Err(error).with_context(|| format!("read {}", path.display())),
    }
}

#[cfg(target_os = "linux")]
struct Stderr;

#[cfg(target_os = "linux")]
impl log::Log for Stderr {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::max_level()
            && (metadata.target() == "tokotoko" || metadata.target().starts_with("tokotoko::"))
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            eprintln!("{}", record.args());
        }
    }

    fn flush(&self) {}
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("tokotoko requires hyprland or kde plasma on linux");
    std::process::exit(1);
}
