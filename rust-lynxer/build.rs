fn main() {
    println!("cargo:rerun-if-changed=cpp/lynxer_bridge.cpp");
    cc::Build::new()
        .cpp(true)
        .file("cpp/lynxer_bridge.cpp")
        .flag_if_supported("-std=c++17")
        .compile("lynxer_bridge");
}
