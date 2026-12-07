use std::process::ExitCode;

use lynxer_config::Config;
use lynxer_lexer::{Lexer, TokenKind};
use lynxer_rust::{
    execute_program_from, parse_source_from, parse_source_with_warnings, render_error,
    render_warning,
};
use lynxer_rust::{formatter, lint, validate};

fn usage() {
    println!(
        "lynxer-rust — Rust port of the Lynxer interpreter (work in progress)\n\
         \n\
         Usage:\n\
           lynxer-rust <file.lynx>      run a program\n\
           lynxer-rust --no-opt <file.lynx>                 Run without the AST optimizer\n\
           lynxer-rust --emit-library <file.lynx> [out.so] [--runtime <lib>] [--cc <compiler>] emit an embedding library\n\
           lynxer-rust --lint <file.lynx>   check syntax and run static analysis\n\
           lynxer-rust --format <file.lynx> rewrite a file with canonical spacing\n\
           lynxer-rust --format-oneline <file.lynx> collapse a file onto one physical line\n\
           lynxer-rust --validate-executeable run the interpreter self-check\n\
           lynxer-rust --tokens <file>  print the token stream (port tooling)\n\
           lynxer-rust --ast <file>     print the syntax tree (port tooling)\n\
           lynxer-rust --list-stdlibs   list stdlib modules and docstrings\n\
           lynxer-rust --version        print the Lynxer version\n\
         \n\
         See rust-lynxer/TODO.md for the implemented language subset."
    );
}

fn read_source(display: &str, config: &Config) -> Result<String, String> {
    match std::fs::read_to_string(display) {
        Ok(source) => Ok(source),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(config.format(
            "error.file_not_found",
            "lynxer: file not found: '{0}'",
            "{0}",
            display,
        )),
        Err(error) => {
            let message = config.format(
                "error.could_not_read",
                "lynxer: could not read '{0}': {1}",
                "{0}",
                display,
            );
            Err(message.replace("{1}", &error.to_string()))
        }
    }
}

fn token_kind_name(kind: TokenKind) -> &'static str {
    match kind {
        TokenKind::End => "end",
        TokenKind::Identifier => "identifier",
        TokenKind::Number => "number",
        TokenKind::String => "string",
        TokenKind::Char => "char",
        TokenKind::InterpString => "interp-string",
        TokenKind::Symbol => "symbol",
    }
}

fn docstring(source: &str) -> Option<String> {
    if !source.starts_with("////") {
        return None;
    }
    let body = source.strip_prefix("////")?;
    let end = body.find("\n////")?;
    let text = body[..end]
        .lines()
        .map(|line| line.trim())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    Some(text)
}

fn list_stdlibs() -> i32 {
    let roots = [
        std::path::PathBuf::from("stdlib"),
        std::path::PathBuf::from("lynxer/stdlib"),
        std::path::PathBuf::from("../lynxer/stdlib"),
        std::path::PathBuf::from("../../lynxer/stdlib"),
    ];
    let mut entries = std::collections::BTreeMap::<String, Option<String>>::new();
    for root in roots {
        let Ok(files) = std::fs::read_dir(root) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
                continue;
            };
            let stem = if name.ends_with(".lynx") || name.ends_with(".lynxc") {
                name.rsplit_once('.').map(|(stem, _)| stem)
            } else {
                None
            };
            let Some(stem) = stem else {
                continue;
            };
            let description = std::fs::read_to_string(&path)
                .ok()
                .and_then(|source| docstring(source.trim_start()));
            entries.entry(stem.to_string()).or_insert(description);
        }
    }
    for (name, description) in entries {
        match description {
            Some(text) => println!("{name}\n{text}\n"),
            None => println!("{name}"),
        }
    }
    0
}

fn append_u64(output: &mut Vec<u8>, value: u64) {
    output.extend_from_slice(&value.to_le_bytes());
}

fn append_blob(output: &mut Vec<u8>, value: &str) {
    append_u64(output, value.len() as u64);
    output.extend_from_slice(value.as_bytes());
}

fn append_bytes(output: &mut Vec<u8>, value: &[u8]) {
    append_u64(output, value.len() as u64);
    output.extend_from_slice(value);
}

#[derive(Clone)]
struct ArchiveModule {
    name: String,
    source: String,
    library: Vec<u8>,
    asset: Vec<u8>,
}

struct ProgramArchive {
    main_path: String,
    main_source: String,
    modules: Vec<ArchiveModule>,
}

fn make_bundle_body(archive: &ProgramArchive) -> Vec<u8> {
    let mut payload = Vec::new();
    append_u64(&mut payload, 2);
    append_blob(&mut payload, &archive.main_path);
    append_blob(&mut payload, &archive.main_source);
    append_u64(&mut payload, archive.modules.len() as u64);
    for module in &archive.modules {
        append_blob(&mut payload, &module.name);
        append_blob(&mut payload, &module.source);
        append_bytes(&mut payload, &module.library);
        append_bytes(&mut payload, &module.asset);
    }
    payload
}

fn export_cpp_type(type_: lynxer_rust::ast::ExportType) -> &'static str {
    match type_ {
        lynxer_rust::ast::ExportType::Int64 => "int64_t",
        lynxer_rust::ast::ExportType::Float64 => "double",
        lynxer_rust::ast::ExportType::CString => "const char*",
        lynxer_rust::ast::ExportType::Bytes => "const uint8_t*",
        lynxer_rust::ast::ExportType::Void => "void",
    }
}

fn export_zero_value(type_: lynxer_rust::ast::ExportType) -> &'static str {
    match type_ {
        lynxer_rust::ast::ExportType::Int64 => "0",
        lynxer_rust::ast::ExportType::Float64 => "0.0",
        lynxer_rust::ast::ExportType::CString | lynxer_rust::ast::ExportType::Bytes => "nullptr",
        lynxer_rust::ast::ExportType::Void => "",
    }
}

fn platform_default_library_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.dll")
    } else if cfg!(target_os = "macos") {
        format!("lib{base}.dylib")
    } else {
        format!("lib{base}.so")
    }
}

fn runtime_library_name() -> &'static str {
    if cfg!(windows) { "lynxer_rust.dll" } else { "liblynxer_rust.so" }
}

fn find_runtime(runtime: Option<&str>, exe_dir: &std::path::Path) -> Option<std::path::PathBuf> {
    if let Some(runtime) = runtime {
        let path = std::path::PathBuf::from(runtime);
        if path.exists() {
            return Some(path);
        }
        return None;
    }
    let name = runtime_library_name();
    let candidates = [
        exe_dir.join(name),
        exe_dir.join("../lib").join(name),
        exe_dir.join("../lib/lynxer").join(name),
        std::path::PathBuf::from("rust-lynxer/target/release").join(name),
        std::path::PathBuf::from("target/release").join(name),
    ];
    candidates.into_iter().find(|path| path.exists())
}

fn collect_imported_sources(
    _path: &std::path::Path,
    _source: &str,
    _seen: &mut std::collections::BTreeSet<String>,
    _modules: &mut Vec<ArchiveModule>,
) {
    // TODO: recursively collect imported source/native modules like C++ collectArchive.
    // The Rust port currently embeds the main source and explicit --include inputs.
}

fn generate_export_shim(exports: &[(String, lynxer_rust::ast::ExportSignature)], archive: &[u8]) -> String {
    let mut out = String::new();
    out.push_str("// Generated by lynxer-rust --emit-library. Do not edit.\n");
    out.push_str("#include \"lynxer.h\"\n\n");
    out.push_str("#include <cstdint>\n#include <cstring>\n#include <vector>\n\n");
    out.push_str("static const unsigned char kLynxerArchive[] = {");
    for (index, byte) in archive.iter().enumerate() {
        if index % 16 == 0 { out.push_str("\n    "); }
        out.push_str(&format!("0x{byte:02X},"));
    }
    out.push_str("\n};\n\n");
    out.push_str("static LynxerEmbedContext* lynxer_export_context() {\n");
    out.push_str("    static LynxerEmbedContext* context = lynxer_embed_init(\n");
    out.push_str("        kLynxerArchive,\n");
    out.push_str("        static_cast<std::int64_t>(sizeof(kLynxerArchive)));\n");
    out.push_str("    return context;\n");
    out.push_str("}\n\n");
    out.push_str("static thread_local std::vector<std::uint8_t> lynxer_export_bytes;\n");
    out.push_str("static const std::uint8_t* lynxer_frame_bytes(const std::uint8_t* data,\n");
    out.push_str("                                              std::int64_t size) {\n");
    out.push_str("    if (size < 0) { return nullptr; }\n");
    out.push_str("    const std::size_t total = 8 + static_cast<std::size_t>(size);\n");
    out.push_str("    lynxer_export_bytes.assign(total, 0);\n");
    out.push_str("    for (int index = 0; index < 8; ++index) {\n");
    out.push_str("        lynxer_export_bytes[static_cast<std::size_t>(index)] =\n");
    out.push_str("            static_cast<std::uint8_t>(\n");
    out.push_str("                (static_cast<std::uint64_t>(size) >> (8 * index)) & 0xFF);\n");
    out.push_str("    }\n");
    out.push_str("    if (data != nullptr && size > 0) {\n");
    out.push_str("        std::memcpy(lynxer_export_bytes.data() + 8, data,\n");
    out.push_str("                    static_cast<std::size_t>(size));\n");
    out.push_str("    }\n");
    out.push_str("    return lynxer_export_bytes.data();\n");
    out.push_str("}\n\n");
    for (name, signature) in exports {
        let is_void = signature.return_type == lynxer_rust::ast::ExportType::Void;
        out.push_str(&format!("extern \"C\" {} {}(", export_cpp_type(signature.return_type), name));
        for (index, type_) in signature.parameters.iter().enumerate() {
            if index != 0 { out.push_str(", "); }
            if *type_ == lynxer_rust::ast::ExportType::Bytes {
                out.push_str(&format!("const std::uint8_t* a{index}, std::int64_t a{index}_length"));
            } else {
                out.push_str(&format!("{} a{index}", export_cpp_type(*type_)));
            }
        }
        out.push_str(") {\n");
        out.push_str("    LynxerEmbedContext* context = lynxer_export_context();\n");
        if is_void {
            out.push_str("    if (context == nullptr) { return; }\n");
        } else {
            out.push_str(&format!("    if (context == nullptr) {{ return {}; }}\n", export_zero_value(signature.return_type)));
        }
        if !signature.parameters.is_empty() {
            out.push_str(&format!("    LynxerFfiArg arguments[{}];\n", signature.parameters.len()));
            out.push_str("    std::memset(arguments, 0, sizeof(arguments));\n");
            for (index, type_) in signature.parameters.iter().enumerate() {
                match type_ {
                    lynxer_rust::ast::ExportType::Int64 => {
                        out.push_str(&format!("    arguments[{index}].tag = LYNXER_FFI_ARG_INT;\n"));
                        out.push_str(&format!("    arguments[{index}].i = a{index};\n"));
                    }
                    lynxer_rust::ast::ExportType::Float64 => {
                        out.push_str(&format!("    arguments[{index}].tag = LYNXER_FFI_ARG_FLOAT;\n"));
                        out.push_str(&format!("    arguments[{index}].f = a{index};\n"));
                    }
                    lynxer_rust::ast::ExportType::CString => {
                        out.push_str(&format!("    arguments[{index}].tag = LYNXER_FFI_ARG_STRING;\n"));
                        out.push_str(&format!("    arguments[{index}].s = a{index};\n"));
                    }
                    lynxer_rust::ast::ExportType::Bytes => {
                        out.push_str(&format!("    arguments[{index}].tag = LYNXER_FFI_ARG_BYTES;\n"));
                        out.push_str(&format!("    arguments[{index}].data = a{index};\n"));
                        out.push_str(&format!("    arguments[{index}].data_length = a{index}_length;\n"));
                    }
                    lynxer_rust::ast::ExportType::Void => {}
                }
            }
        }
        out.push_str("    LynxerFfiResult result = {};\n");
        let args_expr = if signature.parameters.is_empty() { "nullptr" } else { "arguments" };
        out.push_str(&format!(
            "    if (lynxer_embed_call(context, \"{name}\", {args_expr}, {}, &result) != 0) {{\n",
            signature.parameters.len()
        ));
        if is_void {
            out.push_str("        return;\n    }\n");
        } else {
            out.push_str(&format!("        return {};\n    }}\n", export_zero_value(signature.return_type)));
        }
        match signature.return_type {
            lynxer_rust::ast::ExportType::Int64 => out.push_str("    return result.i;\n"),
            lynxer_rust::ast::ExportType::Float64 => out.push_str("    return result.f;\n"),
            lynxer_rust::ast::ExportType::CString => out.push_str("    return result.s;\n"),
            lynxer_rust::ast::ExportType::Bytes => out.push_str("    return lynxer_frame_bytes(result.data, result.data_length);\n"),
            lynxer_rust::ast::ExportType::Void => out.push_str("    return;\n"),
        }
        out.push_str("}\n\n");
    }
    out
}

fn generate_export_header(exports: &[(String, lynxer_rust::ast::ExportSignature)]) -> String {
    let mut out = String::new();
    out.push_str("/* Generated export header for a Lynxer embedding library. */\n");
    out.push_str("#ifndef LYNXER_EXPORT_H\n#define LYNXER_EXPORT_H\n\n#include <stdint.h>\n\n#ifdef __cplusplus\nextern \"C\" {\n#endif\n\n");
    for (name, signature) in exports {
        out.push_str(&format!("{} {}(", export_cpp_type(signature.return_type), name));
        for (index, type_) in signature.parameters.iter().enumerate() {
            if index != 0 { out.push_str(", "); }
            if *type_ == lynxer_rust::ast::ExportType::Bytes {
                out.push_str(&format!("const uint8_t* a{index}, int64_t a{index}_length"));
            } else {
                out.push_str(&format!("{} a{index}", export_cpp_type(*type_)));
            }
        }
        out.push_str(");\n");
    }
    out.push_str("\n#ifdef __cplusplus\n}\n#endif\n\n#endif\n");
    out
}

fn generate_export_def(exports: &[(String, lynxer_rust::ast::ExportSignature)]) -> String {
    let mut out = String::from("EXPORTS\n");
    for (name, _) in exports { out.push_str(&format!("    {name}\n")); }
    out
}

fn generate_export_map(exports: &[(String, lynxer_rust::ast::ExportSignature)]) -> String {
    let mut out = String::from("{\n  global:\n");
    for (name, _) in exports { out.push_str(&format!("    {name};\n")); }
    out.push_str("  local:\n    *;\n};\n");
    out
}

fn emit_library(
    display: &str,
    extra_inputs: &[String],
    output: Option<&str>,
    runtime: Option<&str>,
    compiler: Option<&str>,
    config: &Config,
) -> i32 {
    let source = match read_source(display, config) {
        Ok(source) => source,
        Err(message) => { eprintln!("{message}"); return 1; }
    };
    let path = std::path::Path::new(display);
    let report = match parse_source_from(&source, path) {
        Ok(report) => report,
        Err(error) => { eprintln!("{}", render_error(display, &source, &error)); return 1; }
    };
    if report.program.exports.is_empty() {
        eprintln!("lynxer: emit-library failed: the program declares no exports");
        return 1;
    }

    let mut exports: Vec<(String, lynxer_rust::ast::ExportSignature)> = report
        .program
        .exports
        .iter()
        .map(|(name, signature)| (name.clone(), signature.clone()))
        .collect();
    exports.sort_by(|a, b| a.0.cmp(&b.0));

    let mut modules = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    collect_imported_sources(path, &source, &mut seen, &mut modules);
    for extra in extra_inputs {
        let extra_path = std::path::Path::new(extra);
        if extra.ends_with(".lynx") {
            if let Ok(extra_source) = std::fs::read_to_string(extra_path) {
                let key = std::fs::canonicalize(extra_path).unwrap_or_else(|_| extra_path.to_path_buf()).to_string_lossy().to_string();
                if seen.insert(key) {
                    collect_imported_sources(extra_path, &extra_source, &mut seen, &mut modules);
                    modules.push(ArchiveModule { name: extra.clone(), source: extra_source, library: Vec::new(), asset: Vec::new() });
                }
            } else {
                eprintln!("lynxer: emit-library failed: cannot read included file '{extra}'");
                return 1;
            }
        } else if let Ok(bytes) = std::fs::read(extra_path) {
            let is_native = [".so", ".dylib", ".dll"].iter().any(|s| extra.ends_with(s));
            modules.push(ArchiveModule { name: extra.clone(), source: String::new(), library: if is_native { bytes.clone() } else { Vec::new() }, asset: if is_native { Vec::new() } else { bytes } });
        } else {
            eprintln!("lynxer: emit-library failed: cannot read included file '{extra}'");
            return 1;
        }
    }

    let archive = ProgramArchive { main_path: display.to_string(), main_source: source, modules };
    let archive_bytes = make_bundle_body(&archive);

    let base = path.file_stem().and_then(|value| value.to_str()).unwrap_or("lynxer_export");
    let out_path = output
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(platform_default_library_name(base)));
    let out_dir = out_path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| std::path::Path::new("."));
    let _ = std::fs::create_dir_all(out_dir);
    let header_path = out_dir.join("lynxer_export.h");
    let temp_dir = std::env::temp_dir().join(format!("lynxer-rust-emit-{}", std::process::id()));
    if let Err(error) = std::fs::create_dir_all(&temp_dir) {
        eprintln!("lynxer: emit-library failed: {}", error);
        return 1;
    }
    let cpp_path = temp_dir.join("lynxer_export.cpp");
    let def_path = temp_dir.join("lynxer_export.def");
    let map_path = temp_dir.join("lynxer_export.map");

    if let Err(error) = std::fs::write(&header_path, generate_export_header(&exports)) {
        eprintln!("lynxer: emit-library failed: {}", error);
        return 1;
    }
    if let Err(error) = std::fs::write(&cpp_path, generate_export_shim(&exports, &archive_bytes)) {
        eprintln!("lynxer: emit-library failed: {}", error);
        return 1;
    }
    let _ = std::fs::write(&def_path, generate_export_def(&exports));
    let _ = std::fs::write(&map_path, generate_export_map(&exports));

    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())).unwrap_or_else(|| std::path::PathBuf::from("."));
    let runtime_path = find_runtime(runtime, &exe_dir);
    let Some(runtime_path) = runtime_path else {
        eprintln!("lynxer: emit-library failed: cannot find {}; build Rust Lynxer first or pass --runtime <path>", runtime_library_name());
        return 1;
    };

    let compiler = compiler.unwrap_or("c++");
    let mut command = std::process::Command::new(compiler);
    command.arg("-std=c++17").arg("-O2");
    let include_dir = exe_dir.join("../include/lynxer");
    if include_dir.exists() { command.arg("-I").arg(&include_dir); }
    let lynxer_include = std::path::PathBuf::from("lynxer");
    if lynxer_include.exists() { command.arg("-I").arg(&lynxer_include); }
    let source_dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    command.arg("-I").arg(source_dir);
    command.arg("-I").arg(out_dir);

    #[cfg(windows)]
    {
        command.args(["-shared"]).arg(&cpp_path).arg("-o").arg(&out_path).arg(&runtime_path);
    }
    #[cfg(not(windows))]
    {
        command.args(["-fPIC", "-shared"]).arg(&cpp_path).arg("-o").arg(&out_path).arg(&runtime_path);
        command.arg(format!("-Wl,--version-script={}", map_path.display()));
    }

    match command.status() {
        Ok(status) if status.success() => {
            let _ = std::fs::remove_file(&cpp_path);
            let _ = std::fs::remove_file(&def_path);
            let _ = std::fs::remove_file(&map_path);
            let _ = std::fs::remove_dir(&temp_dir);
            0
        }
        Ok(_) => { eprintln!("lynxer: emit-library failed: compiler invocation failed"); 1 }
        Err(error) => { eprintln!("lynxer: emit-library failed: {}", error); 1 }
    }
}

fn lint_file(display: &str, source: &str, config: &Config) -> i32 {
    let (warnings, report) =
        parse_source_with_warnings(source, std::path::Path::new(display));
    for warning in &warnings {
        eprintln!("{}", render_warning(display, warning));
    }
    let report = match report {
        Ok(report) => report,
        Err(error) => {
            eprintln!("{}", render_error(display, source, &error));
            return 1;
        }
    };
    let diagnostics = lint::analyze_lint(&report.program);
    let mut errors = 0usize;
    let mut warnings = warnings.len();
    for diagnostic in &diagnostics {
        if diagnostic.severity == lint::Severity::Error {
            errors += 1;
        } else {
            warnings += 1;
        }
        let code = lynxer_rust::error::display_code(&lynxer_rust::error::code_name(
            &diagnostic.message,
        ));
        eprint!("{display}");
        if diagnostic.line > 0 {
            eprint!(":{}", diagnostic.line);
            if diagnostic.column > 0 {
                eprint!(":{}", diagnostic.column);
            }
        }
        eprintln!(
            ": {}[{code}]: {}",
            diagnostic.severity.name(),
            diagnostic.message
        );
    }
    if errors != 0 {
        return 1;
    }
    println!(
        "{} ({warnings} warning(s))",
        config.format("status.lint_ok", "Lint OK: {0}", "{0}", display)
    );
    0
}

fn format_file(display: &str, source: &str, oneline: bool, config: &Config) -> i32 {
    match formatter::format_source(source, display, oneline) {
        Ok(formatted) => {
            if let Err(error) = std::fs::write(display, formatted) {
                eprintln!(
                    "{}: {error}",
                    config.format(
                        "error.could_not_write",
                        "lynxer: could not write '{0}'",
                        "{0}",
                        display,
                    )
                );
                return 1;
            }
        }
        Err(error) => {
            eprintln!("{}", render_error(display, source, &error));
            return 1;
        }
    }
    println!(
        "{}",
        config.format("status.format_ok", "Formatted {0}", "{0}", display)
    );
    0
}

fn main() -> ExitCode {
    let config = Config::load_defaults_and_files();
    let mut arguments: Vec<String> = std::env::args().skip(1).collect();
    let mut optimizer_disabled = false;
    let mut retained: Vec<String> = Vec::new();
    for argument in arguments.drain(..) {
        if argument == "--no-opt" || argument == "-no-opt" {
            optimizer_disabled = true;
        } else {
            retained.push(argument);
        }
    }
    arguments = retained;

    if arguments.is_empty() {
        usage();
        return ExitCode::SUCCESS;
    }
    if arguments[0] == "--list-stdlibs" {
        if arguments.len() != 1 {
            eprintln!("lynxer: --list-stdlibs does not take arguments");
            return ExitCode::FAILURE;
        }
        return if list_stdlibs() == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if arguments[0] == "--emit-library" {
        let mut source: Option<String> = None;
        let mut output: Option<String> = None;
        let mut runtime: Option<String> = None;
        let mut compiler: Option<String> = None;
        let mut extra_inputs: Vec<String> = Vec::new();
        let mut index = 1usize;
        while index < arguments.len() {
            let arg = arguments[index].as_str();
            match arg {
                "--runtime" => {
                    index += 1;
                    let Some(value) = arguments.get(index) else {
                        eprintln!("{}", config.format(
                            "error.runtime_requires_path",
                            "lynxer: --runtime requires a library path",
                            "{0}", "",
                        ));
                        return ExitCode::FAILURE;
                    };
                    runtime = Some(value.clone());
                }
                "--cc" => {
                    index += 1;
                    let Some(value) = arguments.get(index) else {
                        eprintln!("{}", config.format(
                            "error.cc_requires_command",
                            "lynxer: --cc requires a compiler command",
                            "{0}", "",
                        ));
                        return ExitCode::FAILURE;
                    };
                    compiler = Some(value.clone());
                }
                "--include" => {
                    index += 1;
                    let Some(value) = arguments.get(index) else {
                        eprintln!("lynxer: --include requires a file path");
                        return ExitCode::FAILURE;
                    };
                    extra_inputs.push(value.clone());
                }
                value => {
                    if source.is_none() {
                        source = Some(value.to_string());
                    } else if value.ends_with(".lynx") {
                        // Extra source module input (C++: positional .lynx after main).
                        extra_inputs.push(value.to_string());
                    } else if output.is_none() {
                        output = Some(value.to_string());
                    } else {
                        eprintln!("lynxer: unexpected argument '{value}'");
                        return ExitCode::FAILURE;
                    }
                }
            }
            index += 1;
        }
        let Some(source) = source else {
            eprintln!("lynxer: --emit-library requires a source file");
            return ExitCode::FAILURE;
        };
        return if emit_library(&source, &extra_inputs, output.as_deref(), runtime.as_deref(), compiler.as_deref(), &config) == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    if arguments[0] == "--validate-executeable" || arguments[0] == "--validate-executable" {
        return if validate::validate_interpreter() == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if matches!(
        arguments[0].as_str(),
        "--lint" | "--format" | "--format-oneline"
    ) {
        if arguments.len() != 2 {
            eprintln!(
                "{}",
                config.format(
                    "error.requires_one_file",
                    "lynxer: {0} requires exactly one file argument",
                    "{0}",
                    &arguments[0],
                )
            );
            return ExitCode::FAILURE;
        }
        let flag = arguments[0].as_str();
        let display = arguments[1].as_str();
        let source = match read_source(display, &config) {
            Ok(source) => source,
            Err(message) => {
                eprintln!("{message}");
                return ExitCode::FAILURE;
            }
        };
        let status = if flag == "--lint" {
            lint_file(display, &source, &config)
        } else {
            format_file(display, &source, flag == "--format-oneline", &config)
        };
        return if status == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    match arguments[0].as_str() {
        "--version" | "-v" => {
            let version = config.get("version", "0.0.0");
            println!(
                "{}",
                config.format("version.line", "Lynxer {0}", "{0}", &version)
            );
            return ExitCode::SUCCESS;
        }
        "--help" | "-h" => {
            usage();
            return ExitCode::SUCCESS;
        }
        _ => {}
    }

    let (mode, display) = match arguments[0].as_str() {
        "--tokens" => ("tokens", arguments.get(1)),
        "--ast" => ("ast", arguments.get(1)),
        flag if flag.starts_with('-') => {
            eprintln!("lynxer: unrecognized option '{flag}'");
            return ExitCode::FAILURE;
        }
        _ => ("run", arguments.first()),
    };
    let Some(display) = display else {
        eprintln!(
            "lynxer: {} requires exactly one file argument",
            arguments[0]
        );
        return ExitCode::FAILURE;
    };

    let source = match read_source(display, &config) {
        Ok(source) => source,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    };

    if mode == "tokens" {
        match Lexer::new(&source).scan() {
            Ok(tokens) => {
                for token in tokens {
                    println!(
                        "{}:{}:{} {} {:?}",
                        token.line,
                        token.column,
                        token.kind as i32,
                        token_kind_name(token.kind),
                        token.text
                    );
                }
                return ExitCode::SUCCESS;
            }
            Err(error) => {
                eprintln!(
                    "{}:{}:{}: {}",
                    display, error.line, error.column, error.message
                );
                return ExitCode::FAILURE;
            }
        }
    }

    if mode == "ast" {
        return match parse_source_from(&source, std::path::Path::new(display)) {
            Ok(report) => {
                println!("{:#?}", report.program);
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{}", render_error(display, &source, &error));
                ExitCode::FAILURE
            }
        };
    }

    match parse_source_from(&source, std::path::Path::new(display)) {
        Ok(report) => {
            for warning in &report.warnings {
                eprintln!("{}", render_warning(display, warning));
            }
            let source_directory = std::path::Path::new(display)
                .parent()
                .filter(|directory| !directory.as_os_str().is_empty())
                .unwrap_or_else(|| std::path::Path::new("."));
            lynxer_rust::set_optimizer_enabled(!optimizer_disabled);
            match execute_program_from(&report.program, source_directory) {
                Ok(()) => {
                    lynxer_rust::report_optimization();
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("{}", render_error(display, &source, &error));
                    ExitCode::FAILURE
                }
            }
        }
        Err(error) => {
            eprintln!("{}", render_error(display, &source, &error));
            ExitCode::FAILURE
        }
    }
}
