//! Stable numeric error codes for Wynxer (WE001 ...).
//!
//! Every user-facing error is classified into a code. Codes are stable across
//! releases; message text may change. This mirrors Lynxer's LE codes.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    InvalidProjectName,
    FileExists,
    ExpectedIdentifier,
    ExpectedTypeName,
    ExpectedModuleName,
    ExpectedToken,
    UnexpectedToken,
    UnexpectedCharacter,
    JsExpectsString,
    UnknownImportKind,
    PageHasNoBody,
    ContentsHasNoBody,
    ScriptsHasNoBody,
    UnknownElementKind,
    NoPackageNames,
    NpmFailed,
    ArchManagedInstall,
    NothingInstalled,
    IdeNotFound,
    GuiIdeArguments,
    CannotReadFile,
    ParseFailed,
    BuildFailed,
    CheckFailed,
    Generic,
}

impl Code {
    pub fn as_str(&self) -> &'static str {
        match self {
            Code::InvalidProjectName => "WE001",
            Code::FileExists => "WE002",
            Code::ExpectedIdentifier => "WE003",
            Code::ExpectedTypeName => "WE004",
            Code::ExpectedModuleName => "WE005",
            Code::ExpectedToken => "WE006",
            Code::UnexpectedToken => "WE007",
            Code::UnexpectedCharacter => "WE008",
            Code::JsExpectsString => "WE009",
            Code::UnknownImportKind => "WE010",
            Code::PageHasNoBody => "WE011",
            Code::ContentsHasNoBody => "WE012",
            Code::ScriptsHasNoBody => "WE013",
            Code::UnknownElementKind => "WE014",
            Code::NoPackageNames => "WE015",
            Code::NpmFailed => "WE016",
            Code::ArchManagedInstall => "WE017",
            Code::NothingInstalled => "WE018",
            Code::IdeNotFound => "WE019",
            Code::GuiIdeArguments => "WE020",
            Code::CannotReadFile => "WE021",
            Code::ParseFailed => "WE022",
            Code::BuildFailed => "WE023",
            Code::CheckFailed => "WE024",
            Code::Generic => "WE025",
        }
    }
}

impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Classify a message into a stable code.
pub fn code_for_message(message: &str) -> Code {
    if message.contains("invalid project name") { return Code::InvalidProjectName; }
    if message.contains("already exists; --init") { return Code::FileExists; }
    if message.contains("expected identifier") { return Code::ExpectedIdentifier; }
    if message.contains("expected type name") { return Code::ExpectedTypeName; }
    if message.contains("expected module name") { return Code::ExpectedModuleName; }
    if message.starts_with("expected ") { return Code::ExpectedToken; }
    if message.contains("unexpected token") { return Code::UnexpectedToken; }
    if message.contains("unexpected character") { return Code::UnexpectedCharacter; }
    if message.contains("js() expects") { return Code::JsExpectsString; }
    if message.contains("unknown import kind") { return Code::UnknownImportKind; }
    if message.contains("has no body") {
        if message.starts_with("page ") { return Code::PageHasNoBody; }
        if message.starts_with("contents") { return Code::ContentsHasNoBody; }
        return Code::ScriptsHasNoBody;
    }
    if message.contains("unknown element kind") { return Code::UnknownElementKind; }
    if message.contains("no package names") { return Code::NoPackageNames; }
    if message.contains("npm ") && message.contains("failed") { return Code::NpmFailed; }
    if message.contains("managed by an Arch package") { return Code::ArchManagedInstall; }
    if message.contains("nothing installed") { return Code::NothingInstalled; }
    if message.contains("was not found; build it") { return Code::IdeNotFound; }
    if message.contains("takes no arguments") { return Code::GuiIdeArguments; }
    if message.contains("cannot read") || message.contains("could not read") { return Code::CannotReadFile; }
    if message.contains("parse failed") { return Code::ParseFailed; }
    if message.contains("build failed") { return Code::BuildFailed; }
    if message.contains("check failed") { return Code::CheckFailed; }
    Code::Generic
}

/// Prefix a message with its stable code, e.g. `[WE003] expected identifier`.
pub fn coded(message: impl AsRef<str>) -> String {
    let message = message.as_ref();
    format!("[{}] {}", code_for_message(message).as_str(), message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_unique_and_sequential() {
        let all = [
            Code::InvalidProjectName, Code::FileExists, Code::ExpectedIdentifier,
            Code::ExpectedTypeName, Code::ExpectedModuleName, Code::ExpectedToken,
            Code::UnexpectedToken, Code::UnexpectedCharacter, Code::JsExpectsString,
            Code::UnknownImportKind, Code::PageHasNoBody, Code::ContentsHasNoBody,
            Code::ScriptsHasNoBody, Code::UnknownElementKind, Code::NoPackageNames,
            Code::NpmFailed, Code::ArchManagedInstall, Code::NothingInstalled,
            Code::IdeNotFound, Code::GuiIdeArguments, Code::CannotReadFile,
            Code::ParseFailed, Code::BuildFailed, Code::CheckFailed, Code::Generic,
        ];
        let mut seen = std::collections::HashSet::new();
        for code in all {
            let number: u32 = code.as_str()[2..].parse().unwrap();
            assert!((1..=25).contains(&number));
            assert!(seen.insert(number), "duplicate code {}", code);
        }
    }

    #[test]
    fn classified_messages_get_stable_codes() {
        assert_eq!(code_for_message("expected identifier at 1:2"), Code::ExpectedIdentifier);
        assert_eq!(code_for_message("unknown element kind 'foo'"), Code::UnknownElementKind);
        assert_eq!(code_for_message("no package names given"), Code::NoPackageNames);
        assert!(coded("expected identifier").starts_with("[WE003] "));
    }
}
