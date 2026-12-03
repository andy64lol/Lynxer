//! Bobcat CLI configuration: keybindings, theme and workspace roots.
//!
//! Plain `key = value` lines, mirroring `lynxer.config`. Loaded from
//! `~/.config/bobcat/config` (or `BOBCAT_CONFIG`), with safe defaults.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Dark,
    Light,
}

impl Theme {
    pub fn from_name(name: &str) -> Self {
        if name.eq_ignore_ascii_case("light") {
            Theme::Light
        } else {
            Theme::Dark
        }
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub keybindings: HashMap<String, String>,
    pub theme: Theme,
    pub roots: Vec<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        let mut keybindings = HashMap::new();
        keybindings.insert("quit".into(), "ctrl-q".into());
        keybindings.insert("save".into(), "ctrl-s".into());
        keybindings.insert("open".into(), "ctrl-o".into());
        keybindings.insert("panel".into(), "ctrl-p".into());
        keybindings.insert("split".into(), "ctrl-backslash".into());
        keybindings.insert("next-pane".into(), "ctrl-tab".into());
        keybindings.insert("terminal".into(), "ctrl-grave".into());
        Self {
            keybindings,
            theme: Theme::Dark,
            roots: Vec::new(),
        }
    }
}

impl Config {
    pub fn load() -> Self {
        let mut config = Self::default();
        let path = std::env::var_os("BOBCAT_CONFIG")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| {
                    PathBuf::from(home).join(".config/bobcat/config")
                })
            });
        let Some(path) = path else {
            return config;
        };
        let Ok(text) = fs::read_to_string(path) else {
            return config;
        };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            let value = value.trim();
            match key {
                "theme" => config.theme = Theme::from_name(value),
                "root" => config.roots.push(PathBuf::from(value)),
                other if other.starts_with("key.") => {
                    config.keybindings.insert(other[4..].to_string(), value.to_string());
                }
                _ => {}
            }
        }
        config
    }

    /// True when a key event matches the configured binding for `action`.
    pub fn matches(&self, action: &str, ctrl: bool, name: &str) -> bool {
        let binding = self
            .keybindings
            .get(action)
            .map(String::as_str)
            .unwrap_or("");
        let mut parts = binding.split('-');
        let modifier = parts.next().unwrap_or("");
        let key = parts.next().unwrap_or("");
        modifier == "ctrl" && ctrl && key.eq_ignore_ascii_case(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_keybindings_are_present() {
        let config = Config::default();
        assert_eq!(config.keybindings.get("quit").unwrap(), "ctrl-q");
        assert_eq!(config.theme, Theme::Dark);
    }

    #[test]
    fn key_matching_requires_ctrl() {
        let config = Config::default();
        assert!(config.matches("save", true, "s"));
        assert!(!config.matches("save", false, "s"));
        assert!(!config.matches("save", true, "x"));
    }
}
