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

fn export_cpp_type(type_: lynxer_rust::ast::ExportType) -> &'static str {
    match type_ {
        lynxer_rust::ast::ExportType::Int64 => "int64_t",
        lynxer_rust::ast::ExportType::Float64 => "double",
        lynxer_rust::ast::ExportType::CString => "const char*",
        lynxer_rust::ast::ExportType::Bytes => "const uint8_t*",
        lynxer_rust::ast::ExportType::Void => "void",
    }
}

fn emit_library(
    display: &str,
    output: Option<&str>,
    runtime: Option<&str>,
    compiler: Option<&str>,
    config: &Config,
) -> i32 {
    let source = match read_source(display, config) {
        Ok(source) => source,
        Err(message) => {
            eprintln!("{message}");
            return 1;
        }
    };
    let path = std::path::Path::new(display);
    let report = match parse_source_from(&source, path) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("{}", render_error(display, &source, &error));
            return 1;
        }
    };
    if report.program.exports.is_empty() {
        eprintln!("lynxer: emit-library failed: the program declares no exports");
        return 1;
    }

    let stem = path.file_stem().and_then(|value| value.to_str()).unwrap_or("lynxer_export");
    let out_path = output
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(format!("{stem}.so")));
    let header_path = out_path.with_extension("h");
    let cpp_path = std::env::temp_dir().join(format!("lynxer_rust_export_{}.cpp", std::process::id()));

    let mut archive = Vec::new();
    append_u64(&mut archive, 2);
    append_blob(&mut archive, display);
    append_blob(&mut archive, &source);
    append_u64(&mut archive, 0);

    let mut cpp = String::from("#include \"lynxer.h\"\n\n");
    cpp.push_str("#include <cstdint>\n#include <cstring>\n#include <vector>\n\n");
    cpp.push_str("static const unsigned char kLynxerArchive[] = {");
    for (index, byte) in archive.iter().enumerate() {
        if index % 16 == 0 {
            cpp.push('\n');
        }
        cpp.push_str(&format!("0x{byte:02X},"));
    }
    cpp.push_str("\n};\n\n");
    cpp.push_str("static LynxerEmbedContext* lynxer_export_context() {\n");
    cpp.push_str("    static LynxerEmbedContext* context = lynxer_embed_init(kLynxerArchive, static_cast<int64_t>(sizeof(kLynxerArchive)));\n");
    cpp.push_str("    return context;\n}\n\n");

    let mut header = format!("/* Generated by lynxer-rust --emit-library for {}. */\n#ifndef LYNXER_EXPORT_{}_H\n#define LYNXER_EXPORT_{}_H\n\n#include <stdint.h>\n#ifdef __cplusplus\nextern \"C\" {{\n#endif\n\n",
        stem,
        stem.to_uppercase().replace(['-', '.'], "_"),
        stem.to_uppercase().replace(['-', '.'], "_"));
    for (name, signature) in &report.program.exports {
        let mut parameters = Vec::new();
        for (index, type_) in signature.parameters.iter().enumerate() {
            if *type_ == lynxer_rust::ast::ExportType::Bytes {
                parameters.push(format!("const uint8_t* a{index}, int64_t a{index}_length"));
            } else {
                parameters.push(format!("{} a{index}", export_cpp_type(*type_)));
            }
        }
        header.push_str(&format!(
            "{} {}({});\n",
            export_cpp_type(signature.return_type),
            name,
            parameters.join(", ")
        ));

        cpp.push_str(&format!("extern \"C\" {} {}({}) {{\n",
            export_cpp_type(signature.return_type), name, parameters.join(", ")));
        cpp.push_str("    LynxerEmbedContext* context = lynxer_export_context();\n");
        if signature.return_type == lynxer_rust::ast::ExportType::Void {
            cpp.push_str("    if (context == nullptr) { return; }\n");
        } else {
            let zero = match signature.return_type {
                lynxer_rust::ast::ExportType::Int64 => "0",
                lynxer_rust::ast::ExportType::Float64 => "0.0",
                lynxer_rust::ast::ExportType::CString => "nullptr",
                lynxer_rust::ast::ExportType::Bytes => "nullptr",
                lynxer_rust::ast::ExportType::Void => "0",
            };
            cpp.push_str(&format!("    if (context == nullptr) {{ return {zero}; }}\n"));
        }
        if !signature.parameters.is_empty() {
            cpp.push_str(&format!("    LynxerFfiArg arguments[{}];\n", signature.parameters.len()));
            cpp.push_str("    std::memset(arguments, 0, sizeof(arguments));\n");
            for (index, type_) in signature.parameters.iter().enumerate() {
                let (tag, assignment) = match type_ {
                    lynxer_rust::ast::ExportType::Int64 => ("LYNXER_FFI_ARG_INT", format!("arguments[{index}].i = a{index};")),
                    lynxer_rust::ast::ExportType::Float64 => ("LYNXER_FFI_ARG_FLOAT", format!("arguments[{index}].f = a{index};")),
                    lynxer_rust::ast::ExportType::CString => ("LYNXER_FFI_ARG_STRING", format!("arguments[{index}].s = a{index};")),
                    lynxer_rust::ast::ExportType::Bytes => ("LYNXER_FFI_ARG_BYTES", format!("arguments[{index}].data = a{index};\n    arguments[{index}].data_length = a{index}_length;")),
                    lynxer_rust::ast::ExportType::Void => ("LYNXER_FFI_ARG_INT", String::new()),
                };
                cpp.push_str(&format!("    arguments[{index}].tag = {tag};\n"));
                cpp.push_str(&format!("    {assignment}\n"));
            }
        }
        cpp.push_str("    LynxerFfiResult result = {};\n");
        cpp.push_str(&format!(
            "    if (lynxer_embed_call(context, \"{}\", {}, {}, &result) != 0) {{",
            name,
            if signature.parameters.is_empty() { "nullptr" } else { "arguments" },
            signature.parameters.len()
        ));
        if signature.return_type == lynxer_rust::ast::ExportType::Void {
            cpp.push_str(" return; }\n");
        } else {
            let zero = match signature.return_type {
                lynxer_rust::ast::ExportType::Int64 => "0",
                lynxer_rust::ast::ExportType::Float64 => "0.0",
                lynxer_rust::ast::ExportType::CString | lynxer_rust::ast::ExportType::Bytes => "nullptr",
                lynxer_rust::ast::ExportType::Void => "0",
            };
            cpp.push_str(&format!(" return {zero}; }}\n"));
        }
        match signature.return_type {
            lynxer_rust::ast::ExportType::Int64 => cpp.push_str("    return result.i;\n"),
            lynxer_rust::ast::ExportType::Float64 => cpp.push_str("    return result.f;\n"),
            lynxer_rust::ast::ExportType::CString => cpp.push_str("    return result.s;\n"),
            lynxer_rust::ast::ExportType::Bytes => cpp.push_str("    return result.data;\n"),
            lynxer_rust::ast::ExportType::Void => cpp.push_str("    return;\n"),
        }
        cpp.push_str("}\n\n");
    }
    header.push_str("#ifdef __cplusplus\n}\n#endif\n\n#endif\n");

    if let Err(error) = std::fs::write(&header_path, header) {
        eprintln!("lynxer: emit-library failed: {}", error);
        return 1;
    }
    if let Err(error) = std::fs::write(&cpp_path, cpp) {
        eprintln!("lynxer: emit-library failed: {}", error);
        return 1;
    }

    let runtime_path = runtime
        .map(std::path::PathBuf::from)
        .filter(|path| path.exists());
    let compiler = compiler.unwrap_or("c++");
    let mut command = std::process::Command::new(compiler);
    command.arg("-std=c++17").arg("-fPIC").arg("-shared")
        .arg("-I").arg(path.parent().unwrap_or_else(|| std::path::Path::new(".")))
        .arg("-I").arg("lynxer");
    if let Some(runtime) = &runtime_path {
        command.arg(format!("-L{}", runtime.parent().unwrap().display()))
            .arg("-llynxer_rust");
    } else {
        command.arg("-I").arg("rust-lynxer/src");
    }
    command.arg(&cpp_path).arg("-o").arg(&out_path);
    match command.status() {
        Ok(status) if status.success() => 0,
        Ok(_) => {
            eprintln!("lynxer: emit-library failed: compiler invocation failed");
            1
        }
        Err(error) => {
            eprintln!("lynxer: emit-library failed: {}", error);
            1
        }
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
        let mut args_iter = arguments[1..].iter();
        let mut source = None;
        let mut output = None;
        let mut runtime = None;
        let mut compiler = None;
        while let Some(arg) = args_iter.next() {
            match arg.as_str() {
                "--runtime" => {
                    match args_iter.next().map(String::as_str) {
                        Some(value) => runtime = Some(value),
                        None => {
                            eprintln!("{}", config.format(
                                "error.runtime_requires_path",
                                "lynxer: --runtime requires a library path",
                                "{0}", "",
                            ));
                            return ExitCode::FAILURE;
                        }
                    }
                }
                "--cc" => {
                    match args_iter.next().map(String::as_str) {
                        Some(value) => compiler = Some(value),
                        None => {
                            eprintln!("{}", config.format(
                                "error.cc_requires_command",
                                "lynxer: --cc requires a compiler command",
                                "{0}", "",
                            ));
                            return ExitCode::FAILURE;
                        }
                    }
                }
                value if source.is_none() => source = Some(value),
                value if output.is_none() => output = Some(value),
                _ => {
                    eprintln!("lynxer: unexpected argument '{arg}'");
                    return ExitCode::FAILURE;
                }
            }
        }
        let Some(source) = source else {
            eprintln!("lynxer: --emit-library requires a source file");
            return ExitCode::FAILURE;
        };
        return if emit_library(source, output, runtime, compiler, &config) == 0 {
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
