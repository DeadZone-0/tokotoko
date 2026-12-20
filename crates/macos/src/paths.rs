use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

pub fn pet_dirs() -> Vec<PathBuf> {
    let exe = std::env::current_exe().ok();
    let home = std::env::var_os("HOME");
    pet_dirs_from(exe.as_deref(), home.as_deref())
}

pub fn pet_dirs_from(exe: Option<&Path>, home: Option<&OsStr>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = home.filter(|home| !home.is_empty()) {
        dirs.push(PathBuf::from(home).join("Library/Application Support/tokotoko/pets"));
    }
    if let Some(contents) = exe.and_then(Path::parent).and_then(Path::parent) {
        if contents.file_name() == Some(OsStr::new("Contents")) {
            dirs.push(contents.join("Resources/pets"));
        }
    }
    dirs
}

pub fn resolve_pet(requested: &Path, search_dirs: &[PathBuf], dev_fallback: &Path) -> PathBuf {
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

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn bundle_and_support_pet_dirs() {
        let exe = Path::new("/Applications/tokotoko.app/Contents/MacOS/tokotoko");
        let dirs = pet_dirs_from(Some(exe), Some(OsStr::new("/Users/me")));
        assert_eq!(
            dirs,
            vec![
                PathBuf::from("/Users/me/Library/Application Support/tokotoko/pets"),
                PathBuf::from("/Applications/tokotoko.app/Contents/Resources/pets"),
            ]
        );

        let dev_exe = Path::new("/tmp/tokotoko/target/debug/tokotoko");
        assert_eq!(
            pet_dirs_from(Some(dev_exe), Some(OsStr::new("/Users/me"))),
            vec![PathBuf::from(
                "/Users/me/Library/Application Support/tokotoko/pets"
            )]
        );
    }

    #[test]
    fn resolve_prefers_support_then_bundle_then_fallback() {
        let base = std::env::temp_dir().join(format!("tokotoko-paths-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let support = base.join("support");
        let bundle = base.join("bundle");
        let fallback = base.join("fallback/ember");
        fs::create_dir_all(bundle.join("ember")).unwrap();
        fs::create_dir_all(bundle.join("mochi")).unwrap();
        fs::create_dir_all(&fallback).unwrap();

        let search = [support.clone(), bundle.clone()];
        assert_eq!(
            resolve_pet(Path::new("pets/ember"), &search, &fallback),
            bundle.join("ember")
        );
        assert_eq!(
            resolve_pet(Path::new("mochi"), &search, &fallback),
            bundle.join("mochi")
        );

        fs::create_dir_all(support.join("ember")).unwrap();
        assert_eq!(
            resolve_pet(Path::new("pets/ember"), &search, &fallback),
            support.join("ember")
        );

        assert_eq!(
            resolve_pet(Path::new("/no/such/ember"), &search, &fallback),
            PathBuf::from("/no/such/ember")
        );

        assert_eq!(
            resolve_pet(Path::new("pets/ember"), &[], &fallback),
            fallback
        );
        let _ = fs::remove_dir_all(&base);
    }
}
