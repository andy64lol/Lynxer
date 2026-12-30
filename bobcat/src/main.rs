//! Unified Bobcat entry point.
//!
//! One binary hosts both IDEs. The GUI is the default when a display is
//! available; headless environments fall back to the terminal IDE. `--cli` and
//! `--gui` force either mode, and remaining arguments are forwarded unchanged.

use std::process::ExitCode;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Cli,
    Gui,
}

enum Selection {
    Run(Option<Mode>, Vec<String>),
    Help,
    Version,
    Conflict,
}

/// Separate Bobcat's own selectors from the arguments forwarded to an IDE.
fn select(arguments: impl IntoIterator<Item = String>) -> Selection {
    let mut mode: Option<Mode> = None;
    let mut forwarded: Vec<String> = Vec::new();
    for argument in arguments {
        match argument.as_str() {
            "--cli" => {
                if mode == Some(Mode::Gui) {
                    return Selection::Conflict;
                }
                mode = Some(Mode::Cli);
            }
            "--gui" => {
                if mode == Some(Mode::Cli) {
                    return Selection::Conflict;
                }
                mode = Some(Mode::Gui);
            }
            "--help" | "-h" => return Selection::Help,
            "--version" | "-V" => return Selection::Version,
            _ => forwarded.push(argument),
        }
    }
    Selection::Run(mode, forwarded)
}

fn main() -> ExitCode {
    match select(std::env::args().skip(1)) {
        Selection::Help => {
            print_help();
            ExitCode::SUCCESS
        }
        Selection::Version => {
            println!("Bobcat {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Selection::Conflict => {
            eprintln!("bobcat: choose either --cli or --gui");
            ExitCode::FAILURE
        }
        Selection::Run(mode, arguments) => match mode {
            Some(Mode::Cli) => run_cli(&arguments),
            Some(Mode::Gui) => {
                if !gui_available() {
                    eprintln!(
                        "bobcat: no graphical display found (DISPLAY/WAYLAND_DISPLAY is not set); use --cli"
                    );
                    return ExitCode::FAILURE;
                }
                run_gui(&arguments, true)
            }
            None => {
                if gui_available() {
                    run_gui(&arguments, false)
                } else {
                    run_cli(&arguments)
                }
            }
        },
    }
}

fn run_cli(arguments: &[String]) -> ExitCode {
    match bobcat_cli::run(arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("bobcat: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run_gui(arguments: &[String], explicit: bool) -> ExitCode {
    match bobcat_ide::run(arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if explicit {
                eprintln!("bobcat: could not start the GUI: {error}");
                ExitCode::FAILURE
            } else {
                eprintln!("bobcat: the GUI could not start ({error}); using the terminal IDE.");
                run_cli(arguments)
            }
        }
    }
}

/// The default mode is GUI where a display exists. Linux is the only host
/// where a normal build can run without one; Windows and macOS always have a
/// window server available to a desktop process.
fn gui_available() -> bool {
    #[cfg(target_os = "linux")]
    {
        // A display variable alone is not enough: a headless session can
        // inherit `DISPLAY=:0` from a parent that never started an X server.
        // Probe the local socket for `:N` displays; remote displays and
        // unusual Wayland layouts are assumed usable.
        if let Ok(wayland) = std::env::var("WAYLAND_DISPLAY") {
            if !wayland.is_empty() {
                if let Ok(runtime) = std::env::var("XDG_RUNTIME_DIR") {
                    let socket = std::path::Path::new(&runtime).join(&wayland);
                    return socket.exists();
                }
                return true;
            }
        }
        let Ok(display) = std::env::var("DISPLAY") else {
            return false;
        };
        if display.is_empty() {
            return false;
        }
        if let Some(number) = display.strip_prefix(':') {
            let number = number.split('.').next().unwrap_or(number);
            return std::path::Path::new(&format!("/tmp/.X11-unix/X{number}")).exists();
        }
        true
    }
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        true
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        false
    }
}

fn print_help() {
    println!(
        "Bobcat - the Lynxer and Wynxer IDE\n\
         \n\
         Usage:\n\
           bobcat                 open the GUI; use the terminal IDE when no display is available\n\
           bobcat --gui           force the GUI\n\
           bobcat --cli [file]    force the terminal IDE, optionally opening a file\n\
           bobcat --version       print the version\n\
           bobcat --help          show this help\n\
         \n\
         Remaining arguments are passed to the IDE:\n\
           --lynxer <path>        interpreter used for Run / Lint / Format
           --lynxer-rs <path>     Rust interpreter used for Run / Lint / Format\n\
           --wynxer <path>        compiler used for .wynx / .wpf projects"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selection(arguments: &[&str]) -> Selection {
        select(arguments.iter().map(|argument| argument.to_string()))
    }

    #[test]
    fn selectors_are_removed_and_the_rest_forwarded() {
        match selection(&["--cli", "app.lynx", "--lynxer", "/opt/lynxer"]) {
            Selection::Run(Some(Mode::Cli), forwarded) => {
                assert_eq!(forwarded, vec!["app.lynx", "--lynxer", "/opt/lynxer"])
            }
            _ => panic!("expected terminal mode"),
        }
        match selection(&["--gui", "--wynxer", "/opt/wynxer"]) {
            Selection::Run(Some(Mode::Gui), forwarded) => {
                assert_eq!(forwarded, vec!["--wynxer", "/opt/wynxer"])
            }
            _ => panic!("expected GUI mode"),
        }
    }

    #[test]
    fn no_selector_means_auto_mode() {
        match selection(&["app.lynx"]) {
            Selection::Run(None, forwarded) => assert_eq!(forwarded, vec!["app.lynx"]),
            _ => panic!("expected auto mode"),
        }
    }

    #[test]
    fn conflicting_selectors_and_meta_flags() {
        assert!(matches!(
            selection(&["--cli", "--gui"]),
            Selection::Conflict
        ));
        assert!(matches!(selection(&["--help"]), Selection::Help));
        assert!(matches!(selection(&["-V"]), Selection::Version));
    }
}
