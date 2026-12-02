//! Manual install/uninstall for a standalone Wynxer binary.
//!
//! Refuses to do anything when the running binary is managed by an Arch
//! package — pacman owns those files and must be the one to remove them.

use std::fs;
use std::path::Path;

use crate::installed::{install_prefix, is_arch_package};

fn refuse_if_arch() -> Result<(), String> {
    if is_arch_package("wynxer") {
        Err(
            "wynxer: this installation is managed by an Arch package; \
             use pacman instead of --install / --uninstall"
                .to_string(),
        )
    } else {
        Ok(())
    }
}

pub fn install() -> Result<String, String> {
    refuse_if_arch()?;
    let exe = std::env::current_exe()
        .map_err(|e| format!("wynxer: could not locate the running executable: {e}"))?;
    let prefix = install_prefix();
    let bin = prefix.join("bin");
    let doc = prefix.join("share/doc/wynxer");
    fs::create_dir_all(&bin)
        .map_err(|e| format!("wynxer: cannot create {}: {e}", bin.display()))?;
    fs::create_dir_all(&doc)
        .map_err(|e| format!("wynxer: cannot create {}: {e}", doc.display()))?;

    let target = bin.join(exe.file_name().unwrap_or_default());
    fs::copy(&exe, &target)
        .map_err(|e| format!("wynxer: cannot copy the executable: {e}"))?;
    if Path::new("README.md").is_file() {
        let _ = fs::copy("README.md", doc.join("README.md"));
    }
    if Path::new("docs").is_dir() {
        for entry in fs::read_dir("docs").into_iter().flatten().flatten() {
            if entry.path().is_file() {
                let _ = fs::copy(entry.path(), doc.join(entry.file_name()));
            }
        }
    }
    Ok(format!(
        "Installed {} (docs in {}). Add {} to PATH if needed.",
        target.display(),
        doc.display(),
        bin.display()
    ))
}

pub fn uninstall() -> Result<String, String> {
    refuse_if_arch()?;
    let prefix = install_prefix();
    let bin = prefix.join("bin/wynxer");
    let doc = prefix.join("share/doc/wynxer");
    let mut removed = Vec::new();
    if fs::remove_file(&bin).is_ok() {
        removed.push(bin.display().to_string());
    }
    if fs::remove_dir_all(&doc).is_ok() {
        removed.push(doc.display().to_string());
    }
    if removed.is_empty() {
        Err("wynxer: nothing installed to remove".to_string())
    } else {
        Ok(format!("Removed {}", removed.join(", ")))
    }
}
