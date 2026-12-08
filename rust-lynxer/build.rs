fn main() {
    // The C++ C ABI bridge currently uses POSIX fork/execv, so it is only
    // built on Unix hosts. Windows uses the Rust fallback path instead.
    #[cfg(unix)]
    {
        println!("cargo:rerun-if-changed=cpp/lynxer_bridge.cpp");
        cc::Build::new()
            .cpp(true)
            .file("cpp/lynxer_bridge.cpp")
            .flag_if_supported("-std=c++17")
            .compile("lynxer_bridge");
    }
}
