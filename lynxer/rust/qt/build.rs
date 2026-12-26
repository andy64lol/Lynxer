use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=PKG_CONFIG");
    println!("cargo:rerun-if-changed=src/qt_shim.cpp");
    let output = Command::new("pkg-config")
        .args(["--cflags", "--libs", "Qt5Widgets"])
        .output()
        .expect("pkg-config is required to build lynxer_qt");
    if !output.status.success() {
        panic!("pkg-config Qt5Widgets failed: {}", String::from_utf8_lossy(&output.stderr));
    }
    let flags = String::from_utf8_lossy(&output.stdout);
    let mut cxx = Command::new("c++");
    cxx.arg("-std=c++17").arg("-O2").arg("-fPIC").arg("-c").arg("src/qt_shim.cpp").arg("-o");
    let out_dir = std::env::var("OUT_DIR").unwrap();
    let obj = format!("{out_dir}/qt_shim.o");
    cxx.arg(&obj);
    for token in flags.split_whitespace() {
        if token.starts_with("-I") || token.starts_with("-D") || token.starts_with("-f") {
            cxx.arg(token);
        }
    }
    let status = cxx.status().expect("failed to run c++");
    if !status.success() { panic!("failed to compile qt_shim.cpp"); }

    // link object directly so all symbols are included
    println!("cargo:rustc-link-arg={obj}");
    println!("cargo:rustc-link-lib=stdc++");
    for token in flags.split_whitespace() {
        if let Some(lib) = token.strip_prefix("-l") {
            println!("cargo:rustc-link-lib={lib}");
        } else if let Some(path) = token.strip_prefix("-L") {
            println!("cargo:rustc-link-search=native={path}");
        }
    }
}
