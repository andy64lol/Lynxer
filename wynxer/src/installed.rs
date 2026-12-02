//! Detect whether this Wynxer binary is part of an installed Arch package.
//!
//! A package-managed install lives under `/usr/...` and has a matching entry
//! in pacman's local database. A locally built binary in a checkout does not,
//! even if someone drops it in a system-like directory.

use std::env;
use std::path::PathBuf;

/// True when this executable is managed by an Arch package named `package`.
pub fn is_arch_package(package: &str) -> bool {
    // Explicit override for scripted checks and packaging tools that stage
    // binaries outside the real /usr tree.
    if env::var_os("WYNXER_ARCH_INSTALL").is_some_and(|v| v == "1") {
        return true;
    }
    if cfg!(windows) {
        return false;
    }
    let Ok(exe) = env::current_exe() else {
        return false;
    };
    if !exe.starts_with("/usr") {
        return false;
    }
    let Ok(entries) = std::fs::read_dir("/var/lib/pacman/local") else {
        return false;
    };
    let prefix = format!("{package}-");
    entries.flatten().any(|entry| {
        entry
            .file_name()
            .to_string_lossy()
            .starts_with(&prefix)
    })
}

/// Where a manual install writes. `WYNXER_PREFIX` overrides the default.
pub fn install_prefix() -> PathBuf {
    if let Some(value) = env::var_os("WYNXER_PREFIX") {
        if !value.is_empty() {
            return PathBuf::from(value);
        }
    }
    PathBuf::from("/usr/local")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_prefix_is_usr_local() {
        // The test environment never sets WYNXER_PREFIX.
        if env::var_os("WYNXER_PREFIX").is_none() {
            assert_eq!(install_prefix(), PathBuf::from("/usr/local"));
        }
    }
}
