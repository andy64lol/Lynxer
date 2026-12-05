# Bobcat showcase

A tour of the two standalone IDEs, with the key flows you'll actually use.

## Native GUI IDE

```text
+------------------------------------------------------------------------------+
| (logo) LYNXER IDE   [Open Folder] [Open File] [New] [Save] [Run] [Check] ...  |
+-------------+----------------------------------------------------------------+
| explorer    | breadcrumb: project / src / main.lynx                          |
| > src       +----------------------------------------------------------------+
|   main.lynx | fn main() {                                                    |
|   app.wynx  |     int count = 5;                                             |
| > tests     |     println("Hello, Bobcat!");                                 |
|             | }                                                              |
|             +----------------------------------------------------------------+
|             | Problems (0) | Output                                          |
|             | Lynxer 0.1.9b3          Ln 3, Col 12   UTF-8   Lynxer           |
+------------------------------------------------------------------------------+
```

The GUI mode (`bobcat --gui`) is an iced application with:

- a compact top command bar with **Open Folder**, **Open File**, **New**,
  **Save**, **Run**, **Lint/Check**, **Format** and the two engine pickers
  (**Set Lynxer**, **Set Wynxer**);
- a left activity rail and collapsible directory tree;
- styled tabs, a breadcrumb bar, and a Problems / Output bottom panel;
- autocomplete after three characters, with arrow-key navigation and
  `Tab`/`Enter` to accept;
- a status bar showing error/warning counts, cursor position, language and the
  active engine version.

### Typical flow

1. `bobcat --gui` (or `lynxer --gui-ide` / `wynxer --gui-ide`).
2. Open a Lynxer or Wynxer project folder.
3. Edit a `.lynx`, `.wynx` or `.wpf` file — highlighting and completions follow
   the file type.
4. `F5` to run (Lynxer programs) or build-and-serve (Wynxer projects), `F6` to
   lint/check, `Ctrl+S` to save.

## Terminal IDE

`bobcat --cli` (or `lynxer --cli-ide [file]` / `wynxer --cli-ide [file]`) is a
full-screen ratatui editor. It works over SSH and in a plain terminal.

| Keys | Action |
|------|--------|
| `Ctrl+O` / `Ctrl+S` / `Ctrl+Q` | Open / save / quit |
| `Ctrl+P` | Toggle output panel |
| `Ctrl+\\` / `Ctrl+Tab` | Split panes / switch pane |
| `Ctrl+\`` | Toggle the integrated terminal |
| `Ctrl+D` / `Ctrl+K` / `Ctrl+/` | Duplicate line / delete line / toggle comment |
| `Ctrl+Left` / `Ctrl+Right` | Word movement |
| `F5` / `F6` / `F7` | Run / lint / format |
| `F1` | Key help |

Keybindings, theme (`dark`/`light`) and workspace roots are configurable in
`~/.config/bobcat/config` (or `$BOBCAT_CONFIG`):

```text
theme = light
key.quit = ctrl-x
root = /home/me/projects/lynxer
```

## Specialised Wynxer mode

When launched from a directory containing `.wynxcfg` and a `.wpf` page, both
IDEs switch to project mode: the entry page opens automatically, the brand
reads WYNXER, and Run becomes **Build & Serve** (`F5`), Lint becomes **Check**
(`F6`). See [bobcat.md](bobcat.md) and [wynxer-wpf.md](wynxer-wpf.md).

## Configuration reference

See [bobcat-cli.md](bobcat-cli.md) and [bobcat-ide.md](bobcat-ide.md) for the
complete command and key lists.
