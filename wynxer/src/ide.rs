//! IDE launchers for Wynxer.
//!
//! The IDEs live in the standalone Bobcat project. These flags resolve a
//! Bobcat binary, hand it this exact Wynxer executable, and wait for it to
//! exit. `.wynx` / `.wpf` files then get Bobcat's Wynxer mode.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Bobcat binary name for the current platform. The terminal and GUI modes are
/// one binary, selected with `--cli` / `--gui`.
fn binary_name(terminal: bool) -> String {
    let _ = terminal;
    if cfg!(windows) {
        "bobcat.exe".to_string()
    } else {
        "bobcat".to_string()
    }
}

fn is_file(path: &Path) -> bool {
    path.is_file()
}

/// Find a Bobcat IDE binary. Explicit environment overrides win; then the
/// installed layout, then an in-tree Cargo build relative to this executable.
fn find_bobcat(terminal: bool) -> Option<PathBuf> {
    let name = binary_name(terminal);
    for variable in ["BOBCAT_IDE", "WYNXER_IDE"] {
        if let Some(value) = env::var_os(variable) {
            if value.is_empty() {
                continue;
            }
            let mut candidate = PathBuf::from(value);
            if candidate.is_dir() {
                candidate.push(&name);
            }
            if is_file(&candidate) {
                return Some(candidate);
            }
            // An explicit but bad override is an error, not a silent fallback.
            return None;
        }
    }

    let exe = env::current_exe().ok()?;
    let dir = exe.parent()?;
    let mut candidates = vec![dir.join(&name), dir.join("../lib/lynxer").join(&name)];
    // Repo checkout: <repo>/wynxer/target/release/wynxer ->
    // <repo>/bobcat/target/{release,debug}/bobcat
    let repo = dir.join("../../..");
    candidates.push(repo.join("bobcat").join("target/release").join(&name));
    candidates.push(repo.join("bobcat").join("target/debug").join(&name));
    candidates.into_iter().find(|p| is_file(p))
}

/// Launch Bobcat. `file` is only meaningful for the terminal IDE.
pub fn launch(terminal: bool, file: Option<&str>) -> Result<i32, String> {
    if !terminal && file.is_some() {
        return Err("--gui-ide takes no arguments".to_string());
    }
    let name = binary_name(terminal);
    let binary = find_bobcat(terminal).unwrap_or_else(|| PathBuf::from(&name));
    if binary.is_absolute() && !is_file(&binary) {
        return Err(format!(
            "Bobcat ('{name}') was not found; build it with 'make buildBobcat' \
             from the repo root, or set BOBCAT_IDE to its path"
        ));
    }
    let wynxer = env::current_exe()
        .map_err(|e| format!("could not locate the running executable: {e}"))?;
    let mut command = Command::new(binary);
    command.arg(if terminal { "--cli" } else { "--gui" });
    // Engine flags must come before the file: the terminal IDE stops parsing
    // arguments at the first positional one.
    command.arg("--wynxer").arg(wynxer);
    if terminal {
        if let Some(file) = file.filter(|s| !s.is_empty()) {
            command.arg(file);
        }
    }
    let status = command
        .status()
        .map_err(|e| format!("could not start the Bobcat IDE: {e}"))?;
    Ok(status.code().unwrap_or(-1))
}
