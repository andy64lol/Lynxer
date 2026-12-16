//! Windows-only WinAPI checks. The `windows` crate verifies the host APIs
//! directly, then the interpreter runs the same winAPI module wrappers that
//! `lynxer/scripts/test_winapi.py` compares against the C++ binary.
#![cfg(windows)]

use std::path::PathBuf;
use std::process::Command;

#[test]
fn windows_host_apis_are_available() {
    // Direct use of the `windows` crate keeps the port's WinAPI dependency
    // exercised independently of the interpreter's native-module bridge.
    let ticks = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    assert!(ticks > 0, "GetTickCount64 returned zero");
}

#[test]
fn interpreter_winapi_module_reports_the_host() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("repository root")
        .to_path_buf();
    // The C++ runtime job builds winapi_native; a clean Rust-only checkout
    // does not have it. The parity job runs the full WinAPI comparison with
    // that artifact present, so skip here rather than fail on a missing DLL.
    let native = [".so", ".dll", ".dylib"]
        .iter()
        .map(|suffix| {
            root.join("lynxer/stdlib")
                .join(format!("winapi_native{suffix}"))
        })
        .find(|path| path.is_file());
    if native.is_none() {
        eprintln!("skipping winAPI module test: native backend not built");
        return;
    }
    let template = root.join("lynxer/tests/winapi/host.lynx");
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        _ => "amd64",
    };
    let program = std::env::temp_dir().join(format!(
        "lynxer-rs-winapi-{}-{}.lynx",
        arch,
        std::process::id()
    ));
    std::fs::write(
        &program,
        std::fs::read_to_string(&template)
            .expect("read winapi fixture")
            .replace("{arch}", arch),
    )
    .expect("write winapi fixture");

    let output = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg(&program)
        .current_dir(&root)
        .output()
        .expect("run interpreter");
    let _ = std::fs::remove_file(&program);

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(!lines.is_empty(), "no winAPI results");
    assert!(
        lines.iter().all(|line| *line == "true" || *line == "false"),
        "unexpected winAPI results: {stdout}"
    );
}
