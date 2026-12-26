use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=PKG_CONFIG");
    let output = Command::new("pkg-config")
        .args(["--cflags", "--libs", "gtk+-3.0"])
        .output()
        .expect("pkg-config is required to build lynxer_gtk");
    if !output.status.success() {
        panic!("pkg-config gtk+-3.0 failed: {}", String::from_utf8_lossy(&output.stderr));
    }
    let flags = String::from_utf8_lossy(&output.stdout);
    for token in flags.split_whitespace() {
        if let Some(lib) = token.strip_prefix("-l") {
            println!("cargo:rustc-link-lib={lib}");
        } else if let Some(path) = token.strip_prefix("-L") {
            println!("cargo:rustc-link-search=native={path}");
        } else if let Some(path) = token.strip_prefix("-I") {
            println!("cargo:include={path}");
        }
    }
}
