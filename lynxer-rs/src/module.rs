//! Module path resolution, mirroring `resolveModulePath` in `lynxer/ast.cpp`.
//!
//! The interpreter searches, in order: the importing file's directory, the
//! working directory, a `modules/<name>/` project module (with a `module.toml`
//! entry or `index.lynx`/`main.lynx`), and the standard library.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Source modules carried by a compiled/embedded archive. The reference
/// interpreter registers them in memory (`setEmbeddedModuleSources`) so
/// `import` resolves them by the name written in the program, independent of
/// where the archive's main file happens to live. Keep the same shape here.
static EMBEDDED_SOURCES: Mutex<Option<BTreeMap<String, String>>> = Mutex::new(None);
static EMBEDDED_LIBRARIES: Mutex<Option<BTreeMap<String, PathBuf>>> = Mutex::new(None);

pub fn set_embedded_sources(sources: BTreeMap<String, String>) {
    if let Ok(mut slot) = EMBEDDED_SOURCES.lock() {
        *slot = Some(sources);
    }
}

pub fn set_embedded_libraries(libraries: BTreeMap<String, PathBuf>) {
    if let Ok(mut slot) = EMBEDDED_LIBRARIES.lock() {
        *slot = Some(libraries);
    }
}

/// The name variants `import("name")` may use for an embedded module: the
/// requested spelling, its file name, and the `.lynx`/stem pair. Mirrors the
/// alias registration in C++ `runCompiledPayload`.
fn embedded_source_keys(requested: &str) -> Vec<String> {
    let bare = Path::new(requested)
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| requested.to_string());
    let mut keys = vec![requested.to_string()];
    if bare != requested {
        keys.push(bare.clone());
    }
    if let Some(stem) = bare.strip_suffix(".lynx") {
        keys.push(stem.to_string());
    } else {
        keys.push(format!("{bare}.lynx"));
    }
    keys
}

fn embedded_source_lookup(requested: &str) -> Option<String> {
    let guard = EMBEDDED_SOURCES.lock().ok()?;
    let sources = guard.as_ref()?;
    for key in embedded_source_keys(requested) {
        if let Some(source) = sources.get(&key) {
            return Some(source.clone());
        }
    }
    None
}

/// Read a source module, preferring the in-memory archive registry.
pub fn read_source(path: &Path) -> std::io::Result<String> {
    if let Some(source) = embedded_source_lookup(&path.to_string_lossy()) {
        return Ok(source);
    }
    std::fs::read_to_string(path)
}

fn embedded_library_lookup(requested: &str) -> Option<PathBuf> {
    let guard = EMBEDDED_LIBRARIES.lock().ok()?;
    let libraries = guard.as_ref()?;
    for key in embedded_source_keys(requested) {
        if let Some(path) = libraries.get(&key) {
            return Some(path.clone());
        }
    }
    None
}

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
    // Compiled/embedded archives carry their modules in memory.
    if embedded_source_lookup(requested).is_some() {
        return Some(PathBuf::from(requested));
    }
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
    for root in stdlib_roots() {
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
    None
}

/// The bundled stdlib directory, mirroring C++ `stdlibDirectory()`:
/// `LYNXER_STDLIB` when it names an existing directory, then the directory
/// beside the executable, then the installed `<prefix>/lib/lynxer{,-rust}`
/// layouts, and finally the source tree above a cargo `target/<profile>`.
/// Used by `--list-stdlibs`; imports additionally keep their project-relative
/// search first (see [`stdlib_roots`]).
pub fn stdlib_directory() -> PathBuf {
    if let Ok(value) = std::env::var("LYNXER_STDLIB") {
        if !value.is_empty() {
            let path = PathBuf::from(value);
            if path.is_dir() {
                return path;
            }
        }
    }
    if let Ok(executable) = std::env::current_exe() {
        if let Some(parent) = executable.parent() {
            let primary = parent.join("stdlib");
            if primary.is_dir() {
                return primary;
            }
            for relative in ["lib/lynxer/stdlib", "lib/lynxer-rs/stdlib"] {
                let candidate = parent.join(relative);
                if candidate.is_dir() {
                    return candidate;
                }
            }
            // Installed layout: <prefix>/bin/lynxer-rs with stdlib in <prefix>/lib/lynxer-rs/stdlib.
            for relative in ["../lib/lynxer/stdlib", "../lib/lynxer-rs/stdlib"] {
                let candidate = parent.join(relative);
                if candidate.is_dir() {
                    return candidate;
                }
            }
            let mut ancestor = Some(parent);
            for _ in 0..4 {
                let Some(directory) = ancestor else { break };
                for relative in ["lynxer/stdlib", "lynxer-rs/stdlib"] {
                    let candidate = directory.join(relative);
                    if candidate.is_dir() {
                        return candidate;
                    }
                }
                ancestor = directory.parent();
            }
            return primary;
        }
    }
    PathBuf::from("stdlib")
}

/// Standard-library search roots: the source tree layouts (working directory
/// and its parents), the installed layouts next to the executable, the
/// development tree above a `target/<profile>` build directory, and the
/// `LYNXER_STDLIB` override as the final bundled fallback (mirroring C++).
fn stdlib_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut add = |path: PathBuf| {
        if !roots.contains(&path) {
            roots.push(path);
        }
    };
    for prefix in ["", "../", "../../"] {
        add(PathBuf::from(format!("{prefix}stdlib")));
        add(PathBuf::from(format!("{prefix}lynxer/stdlib")));
        add(PathBuf::from(format!("{prefix}lynxer-rs/stdlib")));
    }
    if let Ok(executable) = std::env::current_exe() {
        if let Some(parent) = executable.parent() {
            add(parent.join("stdlib"));
            add(parent.join("lib/lynxer/stdlib"));
            add(parent.join("lib/lynxer-rs/stdlib"));
            // Installed layout: <prefix>/bin/lynxer-rs with stdlib in <prefix>/lib/lynxer-rs/stdlib.
            add(parent.join("../lib/lynxer/stdlib"));
            add(parent.join("../lib/lynxer-rs/stdlib"));
            // `lynxer-rs/target/<profile>/lynxer-rs` in the source tree.
            let mut ancestor = Some(parent);
            for _ in 0..4 {
                let Some(directory) = ancestor else { break };
                add(directory.join("lynxer/stdlib"));
                add(directory.join("lynxer-rs/stdlib"));
                add(directory.join("lib/lynxer-rs/stdlib"));
                ancestor = directory.parent();
            }
        }
    }
    if let Ok(value) = std::env::var("LYNXER_STDLIB") {
        if !value.is_empty() {
            let path = PathBuf::from(value);
            if path.is_dir() {
                add(path);
            }
        }
    }
    roots
}

/// Import paths named by `import(...)`, `importAs(...)` and `importAll(...)`.
///
/// Mirrors `collectImports` in `lynxer/ast.cpp`: the compiled-archive collector
/// needs the requested module names, not the parsed import statements. A token
/// scan is enough because the three forms all take a literal string first.
pub fn collect_import_paths(source: &str) -> Result<Vec<String>, crate::error::Diagnostic> {
    let tokens = lynxer_lexer::Lexer::new(source)
        .scan()
        .map_err(|error| crate::error::Diagnostic::new(error.message, error.line, error.column))?;
    let mut paths = Vec::new();
    let mut index = 0usize;
    while index + 2 < tokens.len() {
        let keyword = tokens[index].text.as_str();
        if matches!(keyword, "import" | "importAs" | "importAll")
            && tokens[index + 1].text == "("
            && tokens[index + 2].kind == lynxer_lexer::TokenKind::String
        {
            paths.push(tokens[index + 2].text.clone());
        }
        index += 1;
    }
    Ok(paths)
}

/// Resolve a native library reference. Bare `.so` names come from the stdlib.
/// Normalise a path for display and library loading. Windows canonical paths
/// carry a verbatim `\\?\` prefix that the C++ shell never prints and that
/// also stops the loader from searching a module's own directory for its DLL
/// dependencies, so drop it while keeping the path absolute.
pub fn normalize_path(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path
}

/// Absolute, canonicalised path with Windows verbatim prefixes removed.
pub fn canonical_path(path: &Path) -> PathBuf {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .unwrap_or_else(|_| PathBuf::from("."))
                .join(path)
        }
    });
    normalize_path(canonical)
}

/// Display a path in diagnostics. Match C++'s human-readable output by using
/// forward slashes on Windows where the C++ shell preserves them.
pub fn display_path(path: &Path) -> String {
    let text = path.display().to_string();
    #[cfg(windows)]
    {
        return text.replace('\\', "/");
    }
    #[cfg(not(windows))]
    {
        text
    }
}

pub fn resolve_native_path(source_directory: &Path, requested: &str) -> Option<PathBuf> {
    if let Some(path) = embedded_library_lookup(requested) {
        return Some(path);
    }
    let direct = source_directory.join(requested);
    if direct.is_file() {
        return Some(direct);
    }
    let direct = Path::new(requested);
    if direct.is_file() {
        return Some(direct.to_path_buf());
    }
    let file = Path::new(requested).file_name()?;
    for root in stdlib_roots() {
        let candidate = root.join(file);
        if candidate.is_file() {
            return Some(candidate);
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
    fn import_paths_are_collected() {
        let source = r#"
            fn setup(){
                import("alpha");
                importAs("beta.so", "nativeBeta");
                importAll("gamma");
                println("import(\"not-a-module\")");
            }
        "#;
        assert_eq!(
            collect_import_paths(source).unwrap(),
            vec!["alpha", "beta.so", "gamma"]
        );
    }

    #[test]
    fn native_paths_are_detected() {
        assert!(is_native_library("text.so"));
        assert!(is_native_library("a.dll"));
        assert!(!is_native_library("text.lynx"));
    }
}
