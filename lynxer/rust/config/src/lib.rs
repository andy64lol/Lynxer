//! Rust port of `lynxer/config.cpp`.
//!
//! Reads `key = value` files with the same trimming and `\n`/`\t`/`\\`
//! unescaping as the C++ implementation, and exposes a C ABI so the C++ host
//! can use it behind `LYNXER_RUST_CONFIG=1` until the full migration lands.

use std::collections::HashMap;
use std::env;
use std::ffi::{CStr, CString};
use std::fs;
use std::os::raw::c_char;
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct Config {
    values: HashMap<String, String>,
}

fn trim(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace())
}

fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' && index + 1 < bytes.len() {
            index += 1;
            match bytes[index] {
                b'n' => out.push('\n'),
                b't' => out.push('\t'),
                b'\\' => out.push('\\'),
                other => {
                    out.push('\\');
                    out.push(other as char);
                }
            }
        } else {
            out.push(bytes[index] as char);
        }
        index += 1;
    }
    out
}

impl Config {
    /// Load a config file, merging into existing values (later files win).
    pub fn load_file(&mut self, path: &Path) -> bool {
        let Ok(text) = fs::read_to_string(path) else {
            return false;
        };
        for line in text.lines() {
            let line = trim(line);
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((key, value)) = line.split_once('=') {
                self.values.insert(trim(key).to_string(), unescape(trim(value)));
            }
        }
        true
    }

    pub fn set_default(&mut self, key: &str, value: &str) {
        self.values.entry(key.to_string()).or_insert_with(|| value.to_string());
    }

    pub fn get(&self, key: &str, fallback: &str) -> String {
        self.values
            .get(key)
            .cloned()
            .unwrap_or_else(|| fallback.to_string())
    }

    pub fn format(&self, key: &str, fallback: &str, search: &str, replacement: &str) -> String {
        self.get(key, fallback).replace(search, replacement)
    }

    /// Load the shipped defaults and then the external files in the same order
    /// as `config.cpp`: beside the executable, under the install prefix, then
    /// the working directory.
    pub fn load_defaults_and_files() -> Self {
        let mut config = Self::default();
        for (key, value) in [
            ("name", "Lynxer"),
            ("version", "0.1.9b3.1"),
            ("version.line", "Lynxer {0}"),
            ("error.file_not_found", "lynxer: file not found: '{0}'"),
            ("error.could_not_read", "lynxer: could not read '{0}': {1}"),
            ("error.runtime_requires_path", "lynxer: --runtime requires a library path"),
            ("error.cc_requires_command", "lynxer: --cc requires a compiler command"),
            ("error.requires_one_file", "lynxer: {0} requires exactly one file argument"),
            ("error.compile_failed", "lynxer: compile failed: {0}"),
            ("error.arch_managed_install",
             "lynxer: this installation is managed by an Arch package; use pacman instead of --install / --uninstall"),
            ("status.lint_ok", "Lint OK: {0}"),
            ("status.compile_ok", "Compiled: {0}"),
        ] {
            config.set_default(key, value);
        }
        let exe = env::current_exe().unwrap_or_default();
        if let Some(dir) = exe.parent() {
            config.load_file(&dir.join("lynxer.config"));
            config.load_file(&dir.join("../lib/lynxer/lynxer.config"));
            config.load_file(&dir.join("../lib/lynxer-rust/lynxer.config"));
        }
        config.load_file(Path::new("lynxer.config"));
        config
    }
}

/// Mirror of `installedViaArchPackage` in config.cpp.
pub fn installed_via_arch_package(package: &str) -> bool {
    if env::var("LYNXER_ARCH_INSTALL").as_deref() == Ok("1") {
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
    let Ok(entries) = fs::read_dir("/var/lib/pacman/local") else {
        return false;
    };
    let prefix = format!("{package}-");
    entries.flatten().any(|entry| {
        entry.file_name().to_string_lossy().starts_with(&prefix)
    })
}

unsafe fn read_cstr(ptr: *const c_char) -> String {
    if ptr.is_null() {
        String::new()
    } else {
        CStr::from_ptr(ptr).to_string_lossy().into_owned()
    }
}

/// C ABI: get a config value into a caller-freed string.
///
/// # Safety
/// `key` and `fallback` must be valid NUL-terminated strings. Free the result
/// with `lynxer_config_free`.
#[no_mangle]
pub unsafe extern "C" fn lynxer_config_get(
    key: *const c_char,
    fallback: *const c_char,
) -> *mut c_char {
    let config = Config::load_defaults_and_files();
    let value = config.get(&read_cstr(key), &read_cstr(fallback));
    CString::new(value).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}

/// C ABI: free a string returned by `lynxer_config_get`.
///
/// # Safety
/// `value` must be null or a pointer previously returned by `lynxer_config_get`.
#[no_mangle]
pub unsafe extern "C" fn lynxer_config_free(value: *mut c_char) {
    if !value.is_null() {
        drop(CString::from_raw(value));
    }
}

/// C ABI: 1 when the running binary is part of the named Arch package.
///
/// # Safety
/// `package` must be a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn lynxer_config_arch(package: *const c_char) -> i32 {
    installed_via_arch_package(&read_cstr(package)) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn parses_key_value_with_comments() {
        let dir = std::env::temp_dir().join(format!("lynxer-rust-config-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lynxer.config");
        let mut file = fs::File::create(&path).unwrap();
        write!(file, "# comment\nname = Test\ngreeting = hi\\nthere\n").unwrap();
        let mut config = Config::default();
        assert!(config.load_file(&path));
        assert_eq!(config.get("name", "fallback"), "Test");
        assert_eq!(config.get("greeting", ""), "hi\nthere");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn defaults_do_not_overwrite_external_values() {
        let mut config = Config::default();
        config.set_default("name", "Lynxer");
        config.set_default("name", "Other");
        assert_eq!(config.get("name", ""), "Lynxer");
    }

    #[test]
    fn format_replaces_all_placeholders() {
        let mut config = Config::default();
        config.set_default("msg", "error {0}: {1}");
        assert_eq!(
            config.format("msg", "", "{0}", "x").replace("{1}", "y"),
            "error x: y"
        );
    }
}
