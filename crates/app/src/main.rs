#[cfg(any(target_os = "linux", target_os = "macos"))]
mod app;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod backend;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod bubble;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod peers;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod reactions;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod scene;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod social;

#[cfg(any(target_os = "linux", target_os = "macos"))]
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
    let dev_fallback = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../pets/ember");
    #[cfg(target_os = "macos")]
    let pet =
        tokotoko_macos::paths::resolve_pet(&pet, &tokotoko_macos::paths::pet_dirs(), &dev_fallback);
    #[cfg(target_os = "linux")]
    let pet = resolve_pet(&pet, &pet_dirs(), &dev_fallback);
    app::run(config, &pet, backend)
}

#[cfg(target_os = "linux")]
fn pet_dirs() -> Vec<std::path::PathBuf> {
    use std::{env, path::PathBuf};

    let mut dirs = Vec::new();
    if let Some(dir) = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
    {
        dirs.push(dir.join("tokotoko/pets"));
    }
    if let Some(exe_dir) = env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(PathBuf::from))
    {
        dirs.push(exe_dir.join("pets"));
    }
    dirs
}

#[cfg(target_os = "linux")]
fn resolve_pet(
    requested: &std::path::Path,
    search_dirs: &[std::path::PathBuf],
    dev_fallback: &std::path::Path,
) -> std::path::PathBuf {
    use std::path::Path;

    if requested.exists() {
        return requested.to_path_buf();
    }
    if requested.is_relative() {
        if let Some(name) = requested.file_name() {
            for dir in search_dirs {
                let candidate = dir.join(name);
                if candidate.exists() {
                    return candidate;
                }
            }
        }
    }
    if requested == Path::new("pets/ember") && dev_fallback.exists() {
        return dev_fallback.to_path_buf();
    }
    requested.to_path_buf()
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::{fs, path::Path};

    use super::resolve_pet;

    #[test]
    fn resolves_installed_then_fallback_pets() {
        let base = std::env::temp_dir().join(format!("tokotoko-app-paths-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let data = base.join("data");
        let exe = base.join("exe");
        let fallback = base.join("fallback/ember");
        fs::create_dir_all(data.join("ember")).unwrap();
        fs::create_dir_all(exe.join("nori")).unwrap();
        fs::create_dir_all(&fallback).unwrap();

        let search = [data.clone(), exe.clone()];
        assert_eq!(
            resolve_pet(Path::new("pets/ember"), &search, &fallback),
            data.join("ember")
        );
        assert_eq!(
            resolve_pet(Path::new("nori"), &search, &fallback),
            exe.join("nori")
        );
        let missing = base.join("missing/ember");
        assert_eq!(resolve_pet(&missing, &search, &fallback), missing);
        assert_eq!(
            resolve_pet(Path::new("pets/ember"), &[], &base.join("gone")),
            Path::new("pets/ember")
        );
        let _ = fs::remove_dir_all(&base);
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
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

#[cfg(any(target_os = "linux", target_os = "macos"))]
struct Stderr;

#[cfg(any(target_os = "linux", target_os = "macos"))]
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

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn main() {
    eprintln!("tokotoko supports hyprland, kde plasma and macos");
    std::process::exit(1);
}
