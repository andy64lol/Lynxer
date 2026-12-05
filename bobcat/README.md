# Bobcat

Bobcat is the IDE for Lynxer and Wynxer. One binary hosts both frontends:

- the **native GUI** (iced), opened by default when a display is available;
- the **terminal IDE** (ratatui), used automatically in headless environments.

Both modes drive the language engines: they detect the file type and shell out
to `lynxer` for `.lynx` and `wynxer` for `.wynx`/`.wpf` for Run, Lint and
Format. Bobcat embeds no compiler.

| Path | What it is |
| --- | --- |
| `src/main.rs` | the unified entry point and mode selection |
| `cli/` | terminal IDE library (`bobcat-cli`) |
| `ide/` | GUI library (`bobcat-ide`, iced) |

Both IDEs enter a **specialised Wynxer mode** when launched in a project with
`.wynxcfg` and a `.wpf` page: the entry page opens automatically and the
toolbar becomes Build & Serve / Check / Format for the whole project.

## Build and run

```bash
make buildBobcat                      # release build: bobcat/target/release/bobcat

bobcat                                # GUI when a display exists, else the terminal IDE
bobcat --gui                          # force the GUI
bobcat --cli                          # force the terminal IDE
bobcat --cli path/to/file.lynx        # terminal IDE opening a file
bobcat --gui --lynxer /path/to/lynxer # GUI with an explicit interpreter
```

`--lynxer <path>` and `--wynxer <path>` select the engines explicitly. In a
headless session (no `DISPLAY`/`WAYLAND_DISPLAY` on Linux) `bobcat` starts the
terminal IDE; an explicit `--gui` reports the missing display instead of
falling back.

## Keys (terminal IDE)

| Key | Action |
| --- | --- |
| `Ctrl+O` | Open a file (type a path, Enter) |
| `Ctrl+S` | Save |
| `F5` / `F6` / `F7` | Run / Lint / Format |
| `Ctrl+P` | Toggle the output panel |
| `F1` | Show the key help in the output panel |
| `Ctrl+Q` / `Esc` | Quit / close the output panel |

Editing uses standard arrows, Home/End, PageUp/PageDown, Backspace, Delete,
Enter, and `Tab` (four spaces).

See [`cli/README.md`](cli/README.md) and [`ide/README.md`](ide/README.md) for
the per-frontend details.
