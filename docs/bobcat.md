# Bobcat

Bobcat is the IDE for Lynxer and Wynxer. A single `bobcat` binary hosts both
frontends; `--cli` and `--gui` select one explicitly, and a headless session
starts the terminal IDE by default.

| Component | Directory | What it is |
| --- | --- | --- |
| **Entry point** | `bobcat/src/main.rs` | mode selection and display detection |
| **Terminal IDE** | `bobcat/cli/` | full-screen terminal IDE (ratatui) for `.lynx`, `.wynx`, `.wpf` |
| **GUI IDE** | `bobcat/ide/` | native GUI IDE (iced) |

Both IDEs enter a **specialised Wynxer mode** when launched in a project
with `.wynxcfg` and a `.wpf` page: the entry page opens automatically and the
toolbar becomes Build & Serve / Check / Format for the whole project.

Both IDEs are clients of the language engines: they detect the file type and
drive `lynxer` for `.lynx` and `wynxer` for `.wynx`/`.wpf` (highlighting,
completions, build/lint/format). Neither embeds a compiler.

## Quick start

From the repository root:

```bash
make buildBobcat   # release binary at bobcat/target/release/bobcat
make testBobcat    # workspace tests for both frontends
```

Then:

```bash
./bobcat/target/release/bobcat                    # GUI, or terminal IDE without a display
./bobcat/target/release/bobcat --cli file.lynx    # terminal IDE
./bobcat/target/release/bobcat --gui              # force the GUI
```

The GUI needs X11/Wayland and a GPU or software renderer; without them the
default mode falls back to the terminal IDE.

## Where to go next

| Page | Contents |
| --- | --- |
| [bobcat-cli.md](bobcat-cli.md) | Keys, engine detection, build and run |
| [bobcat-ide.md](bobcat-ide.md) | Native GUI features and runtime dependency |

## Relationship to Lynxer

Lynxer's built-in IDEs (`--cli-ide`, `--gui-ide`, and the `lynxer/ide/` crate)
were removed after Bobcat was extracted:

- `bobcat/cli/` reimplements the former terminal IDE as a library, and keeps a
  verbatim reference copy of the C++ code under `extracted/`.
- `bobcat/ide/` is a rebranded copy of the former native IDE (package
  `bobcat-ide`), also exposed as a library.
- `bobcat/src/main.rs` dispatches to either library.
