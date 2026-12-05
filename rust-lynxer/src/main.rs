use std::process::ExitCode;

use lynxer_config::Config;
use lynxer_lexer::{Lexer, TokenKind};
use lynxer_rust::{execute_program_from, parse_source_from, render_error, render_warning};

fn usage() {
    println!(
        "lynxer-rust — Rust port of the Lynxer interpreter (work in progress)\n\
         \n\
         Usage:\n\
           lynxer-rust <file.lynx>      run a program\n\
           lynxer-rust --tokens <file>  print the token stream (port tooling)\n\
           lynxer-rust --ast <file>     print the syntax tree (port tooling)\n\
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

fn main() -> ExitCode {
    let config = Config::load_defaults_and_files();
    let arguments: Vec<String> = std::env::args().skip(1).collect();

    if arguments.is_empty() {
        usage();
        return ExitCode::SUCCESS;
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
            match execute_program_from(&report.program, source_directory) {
                Ok(()) => ExitCode::SUCCESS,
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
