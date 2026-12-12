//! Command-line interface for the `wynxer` binary.

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use std::fs;

#[derive(Parser, Debug)]
#[command(name = "wynxer", version = "0.1.0", about = "Wynxer: a web language")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,

    /// Install npm packages via Node/npm and record them in .wynxcfg.
    #[arg(long, value_name = "PACKAGE", num_args = 1..)]
    pub add: Option<Vec<String>>,

    /// Uninstall npm packages via Node/npm and update .wynxcfg.
    #[arg(long, value_name = "PACKAGE", num_args = 1..)]
    pub remove: Option<Vec<String>>,

    /// With --add, save packages as devDependencies.
    #[arg(long, requires = "add")]
    pub dev: bool,

    /// Launch the Bobcat terminal IDE (optionally opening a file).
    #[arg(long, num_args = 0..=1, default_missing_value = "", value_name = "FILE")]
    pub cli_ide: Option<String>,

    /// Launch the Bobcat native GUI IDE.
    #[arg(long)]
    pub gui_ide: bool,

    /// Install this binary under WYNXER_PREFIX (disabled for Arch packages).
    #[arg(long)]
    pub install: bool,

    /// Remove a manual install (disabled for Arch packages).
    #[arg(long)]
    pub uninstall: bool,

    /// Build a self-contained HTML document (inline CSS and JS).
    #[arg(long)]
    pub compile: bool,

    /// Skip generated CSS optimisations (like lynxer --no-opt).
    #[arg(long)]
    pub no_opt: bool,

    /// Lint a single .wpf file and print warnings.
    #[arg(long, value_name = "FILE")]
    pub wpf: Option<String>,

    /// Run the stdio language server for .wynx / .wpf.
    #[arg(long)]
    pub lsp: bool,

    /// Emit a debug harness (source panel + devtools console bridge).
    #[arg(long)]
    pub debug: bool,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Print the Wynxer version.
    Version,
    /// List the element kinds Wynxer understands in .wpf.
    Elements,
    /// Parse a .wpf file and print its structure.
    Parse {
        /// Path to the .wpf file.
        path: String,
    },
    /// Build a Wynxer project into JS, WASM, HTML and CSS.
    Build {
        /// The project root (defaults to the current directory).
        #[arg(default_value = ".")]
        path: String,
    },
    /// Run the development server.
    Serve {
        #[arg(default_value = ".")]
        path: String,
        #[arg(long, default_value = "3000")]
        port: u16,
    },
    /// Check a Wynxer project for errors.
    Check {
        #[arg(default_value = ".")]
        path: String,
    },
    /// Scaffold a new Wynxer project in the current directory.
    Init {
        /// Optional project name (defaults to the directory name).
        name: Option<String>,
    },
    /// Build the project and serve it on the configured port.
    Run {
        #[arg(default_value = ".")]
        path: String,
        /// Override the port from .wynxcfg.
        #[arg(long)]
        port: Option<u16>,
    },
    /// Print the parsed AST of a .wynx or .wpf file.
    Ast {
        /// Path to the source file.
        path: String,
    },
    /// Lint a .wynx script or .wpf page for common issues.
    Lint {
        /// Path to the source file.
        path: String,
    },
    /// Format a .wynx or .wpf file (prints to stdout; use --write to save).
    Format {
        /// Path to the source file.
        path: String,
        /// Write the formatted source back to the file.
        #[arg(long)]
        write: bool,
    },
}

pub fn run() -> i32 {
    // Hide install/uninstall from help when pacman owns this binary. The
    // runtime still refuses the commands even if invoked directly.
    let managed = crate::installed::is_arch_package("wynxer");
    let mut command = Cli::command();
    if managed {
        command = command
            .mut_arg("install", |a| a.hide(true))
            .mut_arg("uninstall", |a| a.hide(true));
    }
    let matches = command.get_matches();
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(e) => e.exit(),
    };

    if cli.install || cli.uninstall {
        let result = if cli.install {
            crate::installer::install()
        } else {
            crate::installer::uninstall()
        };
        match result {
            Ok(msg) => {
                println!("{}", msg);
                return 0;
            }
            Err(e) => {
                eprintln!("{}", crate::errors::coded(e));
                return 1;
            }
        }
    }

    if cli.lsp {
        return match crate::lsp::serve() {
            Ok(()) => 0,
            Err(e) => {
                eprintln!(
                    "{}",
                    crate::errors::coded(format!("wynxer: language server failed: {e}"))
                );
                1
            }
        };
    }

    if let Some(path) = &cli.wpf {
        let file = std::path::Path::new(path);
        match crate::build::lint_wpf_file(file) {
            Ok(warnings) => {
                if warnings.is_empty() {
                    println!("WPF OK: {}", path);
                } else {
                    for warning in warnings {
                        println!("{}: warning: {}", path, warning);
                    }
                }
                return 0;
            }
            Err(e) => {
                eprintln!("{}", crate::errors::coded(format!("wynxer: {}", e)));
                return 1;
            }
        }
    }

    // IDE launchers hand this exact Wynxer binary to Bobcat.
    if cli.gui_ide {
        match crate::ide::launch(false, None) {
            Ok(code) => return code,
            Err(e) => {
                eprintln!("{}", crate::errors::coded(format!("wynxer: {}", e)));
                return 1;
            }
        }
    }
    if let Some(file) = &cli.cli_ide {
        match crate::ide::launch(true, Some(file)) {
            Ok(code) => return code,
            Err(e) => {
                eprintln!("{}", crate::errors::coded(format!("wynxer: {}", e)));
                return 1;
            }
        }
    }

    // Node/npm package management: `wynxer --add pkg [--dev]` and
    // `wynxer --remove pkg`. These take precedence over subcommands.
    let dir = std::path::Path::new(".");
    if let Some(packages) = &cli.add {
        match crate::init::add_packages(dir, packages, cli.dev) {
            Ok(msg) => {
                println!("{}", msg);
                return 0;
            }
            Err(e) => {
                eprintln!("{}", crate::errors::coded(format!("wynxer: {}", e)));
                return 1;
            }
        }
    }
    if let Some(packages) = &cli.remove {
        match crate::init::remove_packages(dir, packages) {
            Ok(msg) => {
                println!("{}", msg);
                return 0;
            }
            Err(e) => {
                eprintln!("{}", crate::errors::coded(format!("wynxer: {}", e)));
                return 1;
            }
        }
    }

    match cli.command {
        None | Some(Command::Version) => {
            println!("wynxer {}", env!("CARGO_PKG_VERSION"));
            0
        }
        Some(Command::Elements) => {
            for kind in crate::wpf::element_kinds() {
                println!("{}", kind);
            }
            0
        }
        Some(Command::Parse { path }) => match fs::read_to_string(&path) {
            Ok(source) => {
                if path.ends_with(".wpf") {
                    match crate::wpf::parse(&source) {
                        Ok(file) => {
                            println!("imports: {}", file.imports.len());
                            for p in &file.pages {
                                println!(
                                    "page: {} (title={:?}, contents={}, scripts={})",
                                    p.name,
                                    p.title,
                                    p.contents.len(),
                                    p.scripts.len()
                                );
                                for c in &p.contents {
                                    match c {
                                        crate::wpf::Content::Element(e) => {
                                            println!(
                                                "  element.{}({}) style={:?}",
                                                e.kind,
                                                e.args.join(", "),
                                                e.style
                                            );
                                        }
                                        crate::wpf::Content::Ignore(t) => {
                                            println!("  ignore({})", t);
                                        }
                                        crate::wpf::Content::Assignment { key, value } => {
                                            println!("  {} = {}", key, value);
                                        }
                                        crate::wpf::Content::Component { name, args } => {
                                            println!("  component {}({})", name, args.join(", "));
                                        }
                                    }
                                }
                            }
                            0
                        }
                        Err(e) => {
                            eprintln!(
                                "{}",
                                crate::diagnostic::format_parse_error(&e, &source, Some(&path))
                            );
                            1
                        }
                    }
                } else {
                    match crate::parser::parse_module(&source) {
                        Ok(m) => {
                            println!("functions: {}", m.functions.len());
                            for f in &m.functions {
                                println!(
                                    "  fn {}({}) -> {:?}",
                                    f.name,
                                    f.params
                                        .iter()
                                        .map(|(n, t)| format!("{}: {}", n, t))
                                        .collect::<Vec<_>>()
                                        .join(", "),
                                    f.return_type
                                );
                                println!("    statements: {}", f.body.len());
                            }
                            println!("imports: {}", m.imports.len());
                            0
                        }
                        Err(e) => {
                            eprintln!(
                                "{}",
                                crate::diagnostic::format_parse_error(&e, &source, Some(&path))
                            );
                            1
                        }
                    }
                }
            }
            Err(e) => {
                eprintln!(
                    "{}",
                    crate::errors::coded(format!("wynxer: cannot read '{}': {}", path, e))
                );
                1
            }
        },
        Some(Command::Build { path }) => {
            let dir = std::path::Path::new(&path);
            match crate::build::build_project_with(dir, cli.compile, cli.no_opt) {
                Ok(()) => {
                    if cli.debug {
                        match crate::build::build_debug_harness(dir) {
                            Ok(()) => 0,
                            Err(e) => {
                                eprintln!(
                                    "{}",
                                    crate::errors::coded(format!(
                                        "wynxer: debug build failed: {}",
                                        e
                                    ))
                                );
                                1
                            }
                        }
                    } else {
                        0
                    }
                }
                Err(e) => {
                    eprintln!(
                        "{}",
                        crate::errors::coded(format!("wynxer: build failed: {}", e))
                    );
                    1
                }
            }
        }
        Some(Command::Serve { path, port }) => {
            let dir = std::path::Path::new(&path);
            // Build first so there is something to serve.
            let _ = crate::build::build_project(dir);
            match crate::build::serve(&dir.join("build"), port) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!(
                        "{}",
                        crate::errors::coded(format!("wynxer: serve failed: {}", e))
                    );
                    1
                }
            }
        }
        Some(Command::Check { path }) => {
            let dir = std::path::Path::new(&path);
            match crate::build::check_project(dir) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!(
                        "{}",
                        crate::errors::coded(format!("wynxer: check failed: {}", e))
                    );
                    1
                }
            }
        }
        Some(Command::Init { name }) => {
            let dir = std::path::Path::new(".");
            match crate::init::init_project(dir, name.as_deref()) {
                Ok(msg) => {
                    println!("{}", msg);
                    0
                }
                Err(e) => {
                    eprintln!("{}", crate::errors::coded(format!("wynxer: {}", e)));
                    1
                }
            }
        }
        Some(Command::Run { path, port }) => {
            let dir = std::path::Path::new(&path);
            // Build first (mirrors `lynxer --run` building before launching).
            if let Err(e) = crate::build::build_project(dir) {
                eprintln!(
                    "{}",
                    crate::errors::coded(format!("wynxer: build failed: {}", e))
                );
                return 1;
            }
            // Determine port from .wynxcfg, with an optional CLI override.
            let config = crate::init::read_config(dir);
            let port = port.unwrap_or_else(|| {
                use crate::init::config_get;
                config_get(&config, "port", "3000")
                    .parse::<u16>()
                    .unwrap_or(3000)
            });
            let output = crate::init::config_get(&config, "output", "build");
            let serve_dir = dir.join(output);
            match crate::build::serve(&serve_dir, port) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!(
                        "{}",
                        crate::errors::coded(format!("wynxer: serve failed: {}", e))
                    );
                    1
                }
            }
        }
        Some(Command::Ast { path }) => match fs::read_to_string(&path) {
            Ok(source) => {
                if path.ends_with(".wpf") {
                    match crate::wpf::parse(&source) {
                        Ok(file) => {
                            println!("{:#?}", file);
                            0
                        }
                        Err(e) => {
                            eprintln!(
                                "{}",
                                crate::diagnostic::format_parse_error(&e, &source, Some(&path))
                            );
                            1
                        }
                    }
                } else {
                    match crate::parser::parse_module(&source) {
                        Ok(module) => {
                            println!("{:#?}", module);
                            0
                        }
                        Err(e) => {
                            eprintln!(
                                "{}",
                                crate::diagnostic::format_parse_error(&e, &source, Some(&path))
                            );
                            1
                        }
                    }
                }
            }
            Err(e) => {
                eprintln!(
                    "{}",
                    crate::errors::coded(format!("wynxer: cannot read '{}': {}", path, e))
                );
                1
            }
        },
        Some(Command::Lint { path }) => match fs::read_to_string(&path) {
            Ok(source) => {
                let (diagnostics, had_error) = if path.ends_with(".wpf") {
                    crate::lint::lint_wpf(&source, Some(&path))
                } else {
                    crate::lint::lint_script(&source, Some(&path))
                };
                for d in &diagnostics {
                    println!("{}", d.render(Some(&source)));
                }
                if had_error {
                    1
                } else {
                    0
                }
            }
            Err(e) => {
                eprintln!(
                    "{}",
                    crate::errors::coded(format!("wynxer: cannot read '{}': {}", path, e))
                );
                1
            }
        },
        Some(Command::Format { path, write }) => match fs::read_to_string(&path) {
            Ok(source) => {
                let formatted = crate::format::format_script(&source);
                if write {
                    if let Err(e) = fs::write(&path, &formatted) {
                        eprintln!(
                            "{}",
                            crate::errors::coded(format!("wynxer: cannot write '{}': {}", path, e))
                        );
                        return 1;
                    }
                    println!("wynxer: formatted {}", path);
                } else {
                    print!("{}", formatted);
                }
                0
            }
            Err(e) => {
                eprintln!(
                    "{}",
                    crate::errors::coded(format!("wynxer: cannot read '{}': {}", path, e))
                );
                1
            }
        },
    }
}
