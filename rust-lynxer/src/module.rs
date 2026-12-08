//! Module path resolution, mirroring `resolveModulePath` in `lynxer/ast.cpp`.
//!
//! The interpreter searches, in order: the importing file's directory, the
//! working directory, a `modules/<name>/` project module (with a `module.toml`
//! entry or `index.lynx`/`main.lynx`), and the standard library.

use std::path::{Path, PathBuf};

/// The namespace name derived from a source or shared-library path, with the
/// suffix removed. Matches `moduleNameFromPath` in `lynxer/native_name.hpp`.
pub fn module_name(path: &str) -> String {
    let name = Path::new(path)
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_default();
    for suffix in [".lynx", ".lynxc", ".so", ".dylib", ".dll"] {
        if name.len() > suffix.len() && name.ends_with(suffix) {
            return name[..name.len() - suffix.len()].to_string();
        }
    }
    name
}

/// True when `path` names a native shared library the loader can open.
pub fn is_native_library(path: &str) -> bool {
    [".so", ".dylib", ".dll"]
        .iter()
        .any(|suffix| path.ends_with(suffix))
}

fn candidate_names(requested: &str) -> Vec<String> {
    let path = Path::new(requested);
    if path.extension().is_some() {
        vec![requested.to_string()]
    } else {
        vec![format!("{requested}.lynx"), requested.to_string()]
    }
}

/// Read the `entry` key from `<directory>/module.toml`'s `[module]` table.
fn module_manifest_entry(directory: &Path) -> Option<String> {
    let text = std::fs::read_to_string(directory.join("module.toml")).ok()?;
    let mut in_table = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_table = line
                .find(']')
                .map(|end| &line[..end + 1] == "[module]")
                .unwrap_or(false);
            continue;
        }
        if !in_table {
            continue;
        }
        let (key, value) = line.split_once('=')?;
        if key.trim() != "entry" {
            continue;
        }
        let value = value.trim();
        if value.len() >= 2 {
            let quote = value.as_bytes()[0];
            if (quote == b'"' || quote == b'\'') && value.as_bytes()[value.len() - 1] == quote {
                return Some(value[1..value.len() - 1].to_string());
            }
        }
        return Some(value.split(" #").next().unwrap_or(value).trim().to_string());
    }
    None
}

/// Resolve a module reference to a readable file.
pub fn resolve_module_path(source_directory: &Path, requested: &str) -> Option<PathBuf> {
    let names = candidate_names(requested);

    for name in &names {
        let candidate = source_directory.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    for name in &names {
        let candidate = Path::new(name);
        if candidate.is_file() {
            return Some(candidate.to_path_buf());
        }
    }

    // Project modules: walk up from the importer and the working directory.
    let bare = Path::new(requested).extension().is_none()
        && !requested.contains('/')
        && !requested.contains('\\')
        && requested != "."
        && requested != "..";
    if bare {
        let mut bases: Vec<PathBuf> = Vec::new();
        let mut add_chain = |start: &Path| {
            let mut base = std::fs::canonicalize(start).unwrap_or_else(|_| start.to_path_buf());
            loop {
                if !bases.contains(&base) {
                    bases.push(base.clone());
                }
                let Some(parent) = base.parent() else { break };
                if parent == base {
                    break;
                }
                base = parent.to_path_buf();
            }
        };
        add_chain(source_directory);
        add_chain(Path::new("."));
        for base in bases {
            let directory = base.join("modules").join(requested);
            if !directory.is_dir() {
                continue;
            }
            if let Some(entry) = module_manifest_entry(&directory) {
                let path = directory.join(entry);
                if path.is_file() {
                    return Some(path);
                }
            }
            for fallback in ["index.lynx", "main.lynx"] {
                let path = directory.join(fallback);
                if path.is_file() {
                    return Some(path);
                }
            }
        }
    }

    // Standard library: project layout first, then installed layout.
    let stdlib_roots = [
        PathBuf::from("stdlib"),
        PathBuf::from("lynxer/stdlib"),
        PathBuf::from("rust-lynxer/src/stdlibs"),
        PathBuf::from("../lynxer/stdlib"),
        PathBuf::from("../rust-lynxer/src/stdlibs"),
        PathBuf::from("../../lynxer/stdlib"),
        PathBuf::from("../../rust-lynxer/src/stdlibs"),
    ];
    for root in stdlib_roots {
        for name in &names {
            let file = Path::new(name)
                .file_name()
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(name));
            let candidate = root.join(file);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    // Installed next to the executable (POSIX symlink / Windows copy layout).
    if let Ok(executable) = std::env::current_exe() {
        if let Some(parent) = executable.parent() {
            for root in [parent.join("stdlib"), parent.join("lib/lynxer/stdlib")] {
                for name in &names {
                    let file = Path::new(name)
                        .file_name()
                        .map(PathBuf::from)
                        .unwrap_or_else(|| PathBuf::from(name));
                    let candidate = root.join(file);
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
    }
    None
}

/// Resolve a native library reference. Bare `.so` names come from the stdlib.
pub fn resolve_native_path(source_directory: &Path, requested: &str) -> Option<PathBuf> {
    let direct = source_directory.join(requested);
    if direct.is_file() {
        return Some(direct);
    }
    let direct = Path::new(requested);
    if direct.is_file() {
        return Some(direct.to_path_buf());
    }
    let file = Path::new(requested).file_name()?;
    for root in [
        PathBuf::from("stdlib"),
        PathBuf::from("lynxer/stdlib"),
        PathBuf::from("rust-lynxer/src/stdlibs"),
        PathBuf::from("../lynxer/stdlib"),
        PathBuf::from("../rust-lynxer/src/stdlibs"),
        PathBuf::from("../../lynxer/stdlib"),
        PathBuf::from("../../rust-lynxer/src/stdlibs"),
    ] {
        let candidate = root.join(file);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    if let Ok(executable) = std::env::current_exe() {
        if let Some(parent) = executable.parent() {
            for root in [parent.join("stdlib"), parent.join("lib/lynxer/stdlib")] {
                let candidate = root.join(file);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_names_drop_suffixes() {
        assert_eq!(module_name("foo.lynx"), "foo");
        assert_eq!(module_name("dir/math.so"), "math");
        assert_eq!(module_name("winAPI-amd64"), "winAPI-amd64");
    }

    #[test]
    fn native_paths_are_detected() {
        assert!(is_native_library("text.so"));
        assert!(is_native_library("a.dll"));
        assert!(!is_native_library("text.lynx"));
    }
}
