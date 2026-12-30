//! Bobcat terminal IDE.
//!
//! Extracted from Lynxer's built-in `--cli-ide` (kept intact in `lynxer/`) and
//! exposed as a library behind the unified `bobcat` binary. It edits `.lynx`,
//! `.wynx` and `.wpf` files and drives the matching engine (`lynxer` or
//! `wynxer`) for Run / Lint / Format.

mod config;
mod project;

use crossterm::{
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Wrap},
    Frame, Terminal,
};
use std::fs;
use std::io::{self, stdout};
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Run,
    Lint,
    Format,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PromptAction {
    Open,
    Command,
}

struct App {
    path: Option<PathBuf>,
    lines: Vec<String>,
    cursor: (usize, usize), // (line, column) in characters
    scroll: usize,
    output: Vec<String>,
    status: String,
    show_output: bool,
    dirty: bool,
    quit: bool,
    prompt: Option<(PromptAction, String)>,
    /// Set when launched inside a Wynxer project (`.wynxcfg` + `.wpf`).
    project: Option<project::WynxerProject>,
    /// Explicit engine paths supplied by a launcher (`wynxer --cli-ide`).
    wynxer_bin: String,
    lynxer_bin: String,
    config: config::Config,
    /// Optional second editor buffer (split panes).
    secondary: Option<(PathBuf, Vec<String>, (usize, usize))>,
    active_pane: usize,
    /// Integrated terminal panel: visible flag, input buffer, output lines.
    terminal_open: bool,
    terminal_input: String,
    terminal_output: Vec<String>,
}

impl App {
    fn new() -> Self {
        // Enter the specialised Wynxer mode automatically when the current
        // directory looks like a Wynxer project.
        let project = project::detect(std::path::Path::new("."));
        let mut app = Self {
            path: None,
            lines: vec![String::new()],
            cursor: (0, 0),
            scroll: 0,
            output: vec!["Bobcat IDE — Ctrl+O open, Ctrl+H help, Ctrl+E command console.".to_string()],
            status: "Ready".to_string(),
            show_output: true,
            dirty: false,
            quit: false,
            prompt: None,
            project: project.clone(),
            wynxer_bin: "wynxer".to_string(),
            lynxer_bin: "lynxer".to_string(),
            config: config::Config::load(),
            secondary: None,
            active_pane: 0,
            terminal_open: false,
            terminal_input: String::new(),
            terminal_output: Vec::new(),
        };
        // Configured workspace roots: open the first valid one on startup.
        for root in app.config.roots.clone() {
            if root.is_dir() {
                app.status = format!("Workspace root: {}", root.display());
                app.log(&app.status.clone());
                break;
            }
        }
        if let Some(p) = &project {
            // Open the configured entry page so the specialised mode starts
            // with the project's page already loaded.
            let entry = p.root.join(&p.entry);
            if entry.is_file() {
                app.open(entry);
            }
            app.status = format!(
                "Wynxer project: {} ({} -> {}/{}) — Ctrl+R build+serve, Ctrl+G check, Ctrl+F format, Ctrl+E commands",
                p.name, p.script, p.output, "index.html"
            );
            app.log(&app.status.clone());
        }
        app
    }

    fn engine(&self) -> &'static str {
        match self.path.as_deref().and_then(|p| p.extension()).and_then(|s| s.to_str()) {
            Some("wynx") | Some("wpf") => "wynxer",
            _ => "lynxer",
        }
    }

    fn open(&mut self, path: PathBuf) {
        match fs::read_to_string(&path) {
            Ok(text) => {
                let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
                if lines.is_empty() {
                    lines.push(String::new());
                }
                self.lines = lines;
                self.path = Some(path);
                self.cursor = (0, 0);
                self.scroll = 0;
                self.dirty = false;
                self.status = format!("Opened {}", self.path.as_ref().unwrap().display());
                self.log(&self.status.clone());
            }
            Err(e) => {
                self.status = format!("Cannot open: {}", e);
                self.log(&self.status.clone());
            }
        }
    }

    fn save(&mut self) {
        let Some(path) = self.path.clone() else {
            self.status = "No file open (Ctrl+O to open, Ctrl+E commands)".to_string();
            return;
        };
        let mut text = self.lines.join("\n");
        text.push('\n');
        match fs::write(&path, text) {
            Ok(()) => {
                self.dirty = false;
                self.status = format!("Saved {}", path.display());
                self.log(&self.status.clone());
            }
            Err(e) => {
                self.status = format!("Cannot save: {}", e);
                self.log(&self.status.clone());
            }
        }
    }

    fn log(&mut self, msg: &str) {
        self.output.push(msg.to_string());
        if self.output.len() > 500 {
            self.output.remove(0);
        }
    }

    fn run_command(&mut self, action: Action) {
        if self.dirty {
            self.save();
        }
        // Specialised Wynxer mode: act on the whole project, not just the
        // open file. Run builds and serves; Lint validates the project.
        if let Some(project) = self.project.clone() {
            let root = project.root.display().to_string();
            let (program, args): (String, Vec<String>) = match action {
                Action::Run => (
                    self.wynxer_bin.clone(),
                    vec!["run".into(), root.clone(), "--port".into(), project.port.to_string()],
                ),
                Action::Lint => (self.wynxer_bin.clone(), vec!["check".into(), root]),
                Action::Format => {
                    let file = self
                        .path
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| project.root.join(&project.entry).display().to_string());
                    (self.wynxer_bin.clone(), vec!["format".into(), file, "--write".into()])
                }
            };
            self.log(&format!("> {} {}", program, args.join(" ")));
            self.show_output = true;
            match Command::new(&program).args(&args).output() {
                Ok(result) => {
                    for line in String::from_utf8_lossy(&result.stdout).lines() {
                        self.log(line);
                    }
                    for line in String::from_utf8_lossy(&result.stderr).lines() {
                        self.log(line);
                    }
                    self.status = format!(
                        "{} exited with code {}",
                        program,
                        result.status.code().unwrap_or(-1)
                    );
                    if action == Action::Format {
                        if let Some(path) = self.path.clone() {
                            if let Ok(text) = fs::read_to_string(&path) {
                                let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
                                if lines.is_empty() {
                                    lines.push(String::new());
                                }
                                self.lines = lines;
                                self.cursor = (0, 0);
                                self.dirty = false;
                            }
                        }
                    }
                }
                Err(e) => {
                    self.status = format!("Cannot run {}: {}", program, e);
                    self.log(&self.status.clone());
                }
            }
            return;
        }

        let Some(path) = self.path.clone() else {
            self.status = "No file open (Ctrl+O to open, Ctrl+E commands)".to_string();
            return;
        };
        let engine = self.engine().to_string();
        let display = path.display().to_string();
        let dir = path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));

        let (program, args): (String, Vec<String>) = match (engine.as_str(), action) {
            ("wynxer", Action::Run) => (self.wynxer_bin.clone(), vec!["build".into(), dir.display().to_string()]),
            ("wynxer", Action::Lint) => (self.wynxer_bin.clone(), vec!["lint".into(), display.clone()]),
            ("wynxer", Action::Format) => (self.wynxer_bin.clone(), vec!["format".into(), display.clone(), "--write".into()]),
            (_, Action::Run) => (self.lynxer_bin.clone(), vec![display.clone()]),
            (_, Action::Lint) => (self.lynxer_bin.clone(), vec!["--lint".into(), display.clone()]),
            (_, Action::Format) => (self.lynxer_bin.clone(), vec!["--format".into(), display.clone()]),
        };

        self.log(&format!("> {} {}", program, args.join(" ")));
        self.show_output = true;
        match Command::new(&program).args(&args).output() {
            Ok(result) => {
                for line in String::from_utf8_lossy(&result.stdout).lines() {
                    self.log(line);
                }
                for line in String::from_utf8_lossy(&result.stderr).lines() {
                    self.log(line);
                }
                self.status = format!(
                    "{} exited with code {}",
                    program,
                    result.status.code().unwrap_or(-1)
                );
                if action == Action::Format {
                    if let Ok(text) = fs::read_to_string(&path) {
                        let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
                        if lines.is_empty() {
                            lines.push(String::new());
                        }
                        self.lines = lines;
                        self.cursor = (0, 0);
                        self.dirty = false;
                    }
                }
            }
            Err(e) => {
                self.status = format!("Cannot run {}: {}", program, e);
                self.log(&self.status.clone());
            }
        }
    }

    // ---- editing ----

    fn line_len(&self) -> usize {
        self.lines.get(self.cursor.0).map(|l| l.chars().count()).unwrap_or(0)
    }

    fn move_cursor(&mut self, dx: isize, dy: isize) {
        let (line, col) = self.cursor;
        let new_line = (line as isize + dy).max(0).min(self.lines.len().saturating_sub(1) as isize) as usize;
        let col_len = self.lines.get(new_line).map(|l| l.chars().count()).unwrap_or(0);
        let new_col = (col as isize + dx).max(0).min(col_len as isize) as usize;
        self.cursor = (new_line, new_col);
        self.ensure_visible();
    }

    fn ensure_visible(&mut self) {
        let (line, _) = self.cursor;
        if line < self.scroll {
            self.scroll = line;
        }
    }

    fn insert(&mut self, text: &str) {
        let (line, col) = *self.active_cursor();
        if line >= self.active_lines().len() {
            return;
        }
        let chars: Vec<char> = self.active_lines()[line].chars().collect();
        let mut new_line = String::new();
        for c in chars.iter().take(col) {
            new_line.push(*c);
        }
        new_line.push_str(text);
        for c in chars.iter().skip(col) {
            new_line.push(*c);
        }
        self.active_lines()[line] = new_line;
        self.active_cursor().1 += text.chars().count();
        self.dirty = true;
    }

    fn backspace(&mut self) {
        let (line, col) = *self.active_cursor();
        if col > 0 {
            if let Some(cur) = self.active_lines().get_mut(line) {
                let mut chars: Vec<char> = cur.chars().collect();
                if col <= chars.len() {
                    chars.remove(col - 1);
                    *cur = chars.into_iter().collect();
                }
            }
            self.active_cursor().1 -= 1;
        } else if line > 0 {
            let current = self.active_lines().remove(line);
            let prev_len = self.active_lines()[line - 1].chars().count();
            self.active_lines()[line - 1].push_str(&current);
            *self.active_cursor() = (line - 1, prev_len);
        }
        self.ensure_visible();
        self.dirty = true;
    }

    fn delete(&mut self) {
        let (line, col) = *self.active_cursor();
        if let Some(cur) = self.active_lines().get_mut(line) {
            let mut chars: Vec<char> = cur.chars().collect();
            if col < chars.len() {
                chars.remove(col);
                *cur = chars.into_iter().collect();
                self.dirty = true;
            }
        }
    }

    fn enter(&mut self) {
        let (line, col) = *self.active_cursor();
        let current = self.active_lines()[line].clone();
        let chars: Vec<char> = current.chars().collect();
        let before: String = chars.iter().take(col).collect();
        let after: String = chars.iter().skip(col).collect();
        self.active_lines()[line] = before;
        self.active_lines().insert(line + 1, after);
        *self.active_cursor() = (line + 1, 0);
        self.ensure_visible();
        self.dirty = true;
    }

    /// Lines of the focused pane.
    fn active_lines(&mut self) -> &mut Vec<String> {
        if self.active_pane == 1 {
            &mut self.secondary.as_mut().expect("split pane").1
        } else {
            &mut self.lines
        }
    }

    /// Cursor of the focused pane.
    fn active_cursor(&mut self) -> &mut (usize, usize) {
        if self.active_pane == 1 {
            &mut self.secondary.as_mut().expect("split pane").2
        } else {
            &mut self.cursor
        }
    }

    fn run_command_prompt(&mut self, input: &str) {
        let cmd = input.trim().to_lowercase();
        match cmd.as_str() {
            "" => {}
            "help" | "?" => {
                self.log("Keys: Ctrl+O open | Ctrl+S save | Ctrl+R run | Ctrl+G lint | Ctrl+F format | Ctrl+P panel | Ctrl+E commands | Ctrl+H help | Ctrl+Q quit");
                self.log("Edit: Ctrl+D duplicate | Ctrl+K delete line | Ctrl+B comment | Ctrl+Left/Right word");
                self.log("Panes/terminal: Ctrl+/ split | Ctrl+Tab next pane | Ctrl+` terminal");
                self.show_output = true;
            }
            "open" => { self.prompt = Some((PromptAction::Open, String::new())); }
            "save" => self.save(),
            "run" | "build" => self.run_command(Action::Run),
            "lint" | "check" => self.run_command(Action::Lint),
            "format" | "fmt" => self.run_command(Action::Format),
            "split" => self.toggle_split(),
            "panel" | "output" => { self.show_output = !self.show_output; }
            "terminal" | "term" => { self.terminal_open = !self.terminal_open; }
            "quit" | "exit" => self.quit = true,
            _ => {
                self.status = format!("Unknown command: {} (try: help open save run lint format split panel terminal quit)", input.trim());
                self.log(&self.status.clone());
                self.show_output = true;
            }
        }
    }

    fn toggle_split(&mut self) {
        if self.secondary.is_none() {
            let path = self.path.clone().unwrap_or_else(|| PathBuf::from("<untitled>"));
            self.secondary = Some((path, self.lines.clone(), self.cursor));
            self.status = "Split pane opened (Ctrl+Tab to switch)".into();
        } else {
            self.secondary = None;
            self.active_pane = 0;
            self.status = "Split pane closed".into();
        }
    }

    fn next_pane(&mut self) {
        if self.secondary.is_some() {
            self.active_pane = if self.active_pane == 0 { 1 } else { 0 };
            self.status = format!("Pane {}", self.active_pane + 1);
        }
    }

    fn run_terminal(&mut self, command: &str) {
        if command.trim().is_empty() {
            return;
        }
        self.terminal_output.push(format!("$ {}", command));
        let result = if cfg!(windows) {
            std::process::Command::new("cmd").args(["/C", command]).output()
        } else {
            std::process::Command::new("sh").args(["-c", command]).output()
        };
        match result {
            Ok(output) => {
                for line in String::from_utf8_lossy(&output.stdout).lines() {
                    self.terminal_output.push(line.to_string());
                }
                for line in String::from_utf8_lossy(&output.stderr).lines() {
                    self.terminal_output.push(line.to_string());
                }
            }
            Err(e) => self.terminal_output.push(format!("error: {e}")),
        }
        if self.terminal_output.len() > 200 {
            self.terminal_output.drain(..self.terminal_output.len() - 200);
        }
    }

    /// Move the cursor to the start of the previous / next word.
    fn move_word(&mut self, direction: isize) {
        let line = self.cursor.0;
        let chars: Vec<char> = self.active_lines()[line].chars().collect();
        let mut col = self.cursor.1 as isize;
        loop {
            col += direction;
            if col < 0 { col = 0; break; }
            if col as usize >= chars.len() { col = chars.len() as isize; break; }
            if !chars[col as usize].is_alphanumeric() && chars[col as usize] != '_' { break; }
        }
        self.cursor.1 = col as usize;
    }

    fn duplicate_line(&mut self) {
        let line = self.cursor.0;
        if let Some(text) = self.active_lines().get(line).cloned() {
            self.active_lines().insert(line + 1, text);
            *self.active_cursor() = (line + 1, self.cursor.1);
            self.dirty = true;
        }
    }

    fn delete_line(&mut self) {
        let line = self.cursor.0;
        if self.active_lines().len() <= 1 {
            self.active_lines()[0].clear();
            self.cursor.1 = 0;
        } else {
            self.active_lines().remove(line);
            self.cursor.0 = line.min(self.active_lines().len() - 1);
            self.cursor.1 = 0;
        }
        self.dirty = true;
    }

    fn toggle_comment(&mut self) {
        let line = self.cursor.0;
        if let Some(text) = self.active_lines().get_mut(line) {
            if let Some(rest) = text.strip_prefix("// ") {
                *text = rest.to_string();
            } else {
                *text = format!("// {}", text);
            }
            self.dirty = true;
        }
    }

    fn handle_key(&mut self, key: KeyEvent) {
        if key.kind != KeyEventKind::Press {
            return;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

        // Prompt input takes priority.
        if let Some((action, ref mut value)) = self.prompt {
            match key.code {
                KeyCode::Esc => self.prompt = None,
                KeyCode::Enter => {
                    let input = value.clone();
                    self.prompt = None;
                    match action {
                        PromptAction::Open => self.open(PathBuf::from(input)),
                        PromptAction::Command => self.run_command_prompt(&input),
                    }
                }
                KeyCode::Backspace => {
                    value.pop();
                }
                KeyCode::Char(c) => value.push(c),
                _ => {}
            }
            return;
        }

        // Integrated terminal panel input takes priority over editor keys.
        if self.terminal_open {
            match key.code {
                KeyCode::Esc => self.terminal_open = false,
                KeyCode::Enter => {
                    let command = std::mem::take(&mut self.terminal_input);
                    self.run_terminal(&command);
                }
                KeyCode::Backspace => { self.terminal_input.pop(); }
                KeyCode::Char(c) if !ctrl => self.terminal_input.push(c),
                _ => {}
            }
            return;
        }

        let key_name = match key.code {
            KeyCode::Char(c) => c.to_ascii_lowercase().to_string(),
            KeyCode::Backspace => "backspace".to_string(),
            KeyCode::Tab => "tab".to_string(),
            _ => String::new(),
        };
        if self.config.matches("quit", ctrl, &key_name) { self.quit = true; }
        if self.config.matches("save", ctrl, &key_name) { self.save(); }
        if self.config.matches("open", ctrl, &key_name) {
            self.prompt = Some((PromptAction::Open, String::new()));
        }
        if self.config.matches("panel", ctrl, &key_name) {
            self.show_output = !self.show_output;
        }
        if self.config.matches("split", ctrl, &key_name) { self.toggle_split(); }
        if self.config.matches("next-pane", ctrl, &key_name) { self.next_pane(); }
        if self.config.matches("terminal", ctrl, &key_name) {
            self.terminal_open = !self.terminal_open;
        }

        match key.code {
            KeyCode::Char('q') if ctrl && !self.config.matches("quit", true, "q") => self.quit = true,
            KeyCode::Esc => self.show_output = false,
            KeyCode::Char('s') if ctrl && !self.config.matches("save", true, "s") => self.save(),
            KeyCode::Char('o') if ctrl && !self.config.matches("open", true, "o") => {
                self.prompt = Some((PromptAction::Open, String::new()));
            }
            KeyCode::Char('p') if ctrl && !self.config.matches("panel", true, "p") => {
                self.show_output = !self.show_output;
            }
            KeyCode::Char('e') if ctrl => {
                self.prompt = Some((PromptAction::Command, String::new()));
            }
            KeyCode::Char('/') if ctrl => self.toggle_split(),
            KeyCode::Tab if ctrl => self.next_pane(),
            KeyCode::Char('`') if ctrl => self.terminal_open = !self.terminal_open,
            KeyCode::Left if ctrl => self.move_word(-1),
            KeyCode::Right if ctrl => self.move_word(1),
            KeyCode::Char('d') if ctrl => self.duplicate_line(),
            KeyCode::Char('k') if ctrl => self.delete_line(),
            KeyCode::Char('b') if ctrl => self.toggle_comment(),
            KeyCode::Char('h') if ctrl => {
                self.log("Keys: Ctrl+O open | Ctrl+S save | Ctrl+R run | Ctrl+G lint | Ctrl+F format | Ctrl+P panel | Ctrl+E commands | Ctrl+H help | Ctrl+Q quit");
                self.log("Edit: Ctrl+D duplicate | Ctrl+K delete line | Ctrl+B comment | Ctrl+Left/Right word");
                self.log("Panes/terminal: Ctrl+/ split | Ctrl+Tab next pane | Ctrl+` terminal");
                self.log("Commands (Ctrl+E): help, open, save, run, lint, format, split, panel, terminal, quit");
                if let Some(project) = &self.project {
                    self.log(&format!("Wynxer project ({}): Ctrl+R build+serve :{} | Ctrl+G check | Ctrl+F format {}", project.name, project.port, project.entry));
                }
                self.show_output = true;
            }
            KeyCode::Char('r') if ctrl => self.run_command(Action::Run),
            KeyCode::Char('g') if ctrl => self.run_command(Action::Lint),
            KeyCode::Char('f') if ctrl => self.run_command(Action::Format),
            KeyCode::Left => self.move_cursor(-1, 0),
            KeyCode::Right => self.move_cursor(1, 0),
            KeyCode::Up => self.move_cursor(0, -1),
            KeyCode::Down => self.move_cursor(0, 1),
            KeyCode::Home => self.cursor.1 = 0,
            KeyCode::End => self.cursor.1 = self.line_len(),
            KeyCode::PageUp => self.move_cursor(0, -10),
            KeyCode::PageDown => self.move_cursor(0, 10),
            KeyCode::Backspace => self.backspace(),
            KeyCode::Delete => self.delete(),
            KeyCode::Enter => self.enter(),
            KeyCode::Tab => self.insert("    "),
            KeyCode::Char(c) if !ctrl => self.insert(&c.to_string()),
            _ => {}
        }
    }
}

fn highlight_style(text: &str, theme: config::Theme) -> Vec<Span<'static>> {
    let trimmed = text.trim_start();
    let style = match theme {
        config::Theme::Dark => Style::default().fg(Color::Rgb(0x56, 0x9c, 0xd6)),
        config::Theme::Light => Style::default().fg(Color::Rgb(0x0b, 0x4d, 0x82)),
    };
    let comment = match theme {
        config::Theme::Dark => Style::default().fg(Color::Rgb(0x6a, 0x99, 0x55)),
        config::Theme::Light => Style::default().fg(Color::Rgb(0x3a, 0x6b, 0x2a)),
    };
    if trimmed.starts_with("//") || trimmed.starts_with('#') {
        return vec![Span::styled(text.to_string(), comment)];
    }
    let keywords = ["fn", "int", "str", "float", "bool", "if", "elif", "else",
                    "while", "for", "return", "import", "export", "struct",
                    "enum", "macro", "pub", "js", "jsExpr", "jsImport"];
    if keywords.iter().any(|k| trimmed.starts_with(k)
        && trimmed[k.len()..].chars().next().map(|c| !c.is_alphanumeric() && c != '_').unwrap_or(true)) {
        return vec![Span::styled(text.to_string(), style)];
    }
    vec![Span::raw(text.to_string())]
}

fn render_editor(frame: &mut Frame, area: ratatui::layout::Rect, app: &App, pane: usize) {
    let (lines, cursor, scroll, active) = if pane == 1 {
        if let Some((_, secondary, secondary_cursor)) = &app.secondary {
            (secondary.as_slice(), *secondary_cursor, 0usize, app.active_pane == 1)
        } else {
            return;
        }
    } else {
        (app.lines.as_slice(), app.cursor, app.scroll, app.active_pane == 0)
    };
    let blocks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(5), Constraint::Min(1)])
        .split(area);
    let height = blocks[1].height as usize;
    let gutter: Vec<Line> = (scroll..scroll + height)
        .map(|n| Line::from(if n < lines.len() { format!("{:>4}", n + 1) } else { "    ".into() }))
        .collect();
    frame.render_widget(
        Paragraph::new(gutter).style(Style::default().fg(Color::DarkGray)),
        blocks[0],
    );
    let body: Vec<Line> = lines
        .iter()
        .skip(scroll)
        .take(height)
        .enumerate()
        .map(|(i, text)| {
            let absolute = scroll + i;
            if active && absolute == cursor.0 {
                let chars: Vec<char> = text.chars().collect();
                let col = cursor.1.min(chars.len());
                let before: String = chars.iter().take(col).collect();
                let at: String = chars.iter().skip(col).take(1).collect();
                let after: String = chars.iter().skip(col + 1).collect();
                Line::from(vec![
                    Span::raw(before),
                    Span::styled(if at.is_empty() { " ".into() } else { at },
                                 Style::default().bg(Color::Yellow).fg(Color::Black)),
                    Span::raw(after),
                ])
            } else {
                let mut spans = highlight_style(text, app.config.theme);
                spans.insert(0, Span::raw(""));
                Line::from(spans)
            }
        })
        .collect();
    let border = if app.secondary.is_some() {
        Block::default().borders(Borders::LEFT).title(if pane == 0 { " Pane 1 " } else { " Pane 2 " })
    } else {
        Block::default()
    };
    frame.render_widget(
        Paragraph::new(body).block(border).wrap(Wrap { trim: false }),
        blocks[1],
    );
}

fn ui(frame: &mut Frame, app: &App) {
    let size = frame.size();
    let panels = if app.terminal_open || app.show_output { 10 } else { 1 };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(panels),
            Constraint::Length(1),
        ])
        .split(size);

    let title = if let Some(project) = &app.project {
        format!(
            " Bobcat IDE [Wynxer project: {}] — {}{} | theme={}",
            project.name,
            app.path.as_ref().and_then(|p| p.file_name()).and_then(|s| s.to_str()).unwrap_or(&project.entry),
            if app.dirty { " *" } else { "" },
            if app.config.theme == config::Theme::Light { "light" } else { "dark" }
        )
    } else {
        match &app.path {
            Some(p) => format!(
                " Bobcat IDE — {} [{}]{}",
                p.file_name().and_then(|s| s.to_str()).unwrap_or("?"),
                app.engine(),
                if app.dirty { " *" } else { "" }
            ),
            None => " Bobcat IDE — no file (Ctrl+O)".to_string(),
        }
    };
    frame.render_widget(
        Paragraph::new(title).style(Style::default().bg(Color::DarkGray).fg(Color::White)),
        chunks[0],
    );

    if app.secondary.is_some() {
        let panes = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(chunks[1]);
        render_editor(frame, panes[0], app, 0);
        render_editor(frame, panes[1], app, 1);
    } else {
        render_editor(frame, chunks[1], app, 0);
    }

    if app.terminal_open {
        let mut items: Vec<Line> = app.terminal_output.iter().rev().take(8).rev()
            .map(|line| Line::from(line.clone())).collect();
        items.push(Line::from(format!("$ {}_", app.terminal_input)));
        frame.render_widget(
            Paragraph::new(items)
                .block(Block::default().borders(Borders::TOP).title(" Terminal (Esc to close) "))
                .wrap(Wrap { trim: false }),
            chunks[2],
        );
    } else if app.show_output {
        let out: Vec<Line> = app.output.iter().rev().take(10).rev().map(|l| Line::from(l.clone())).collect();
        frame.render_widget(
            Paragraph::new(out)
                .block(Block::default().borders(Borders::TOP).title(" Output "))
                .wrap(Wrap { trim: false }),
            chunks[2],
        );
    } else {
        frame.render_widget(Paragraph::new(""), chunks[2]);
    }

    let status = if let Some((action, value)) = &app.prompt {
        match action {
            PromptAction::Open => format!(" Open file: {}_", value),
            PromptAction::Command => format!(" Command (help/open/save/run/lint/format/split/panel/terminal/quit): {}_", value),
        }
    } else {
        let (line, col) = app.cursor;
        format!(
            " {} | Ln {}, Col {} | {} | pane {} | Ctrl+/ split  Ctrl+Tab next  Ctrl+` terminal  Ctrl+E commands  Ctrl+H help  Ctrl+Q quit",
            app.status, line + 1, col + 1, app.engine(), app.active_pane + 1
        )
    };
    frame.render_widget(
        Paragraph::new(status).style(Style::default().bg(Color::Blue).fg(Color::White)),
        chunks[3],
    );
}

fn run_app(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>, app: &mut App) -> io::Result<()> {
    while !app.quit {
        terminal.draw(|f| ui(f, app))?;
        if event::poll(Duration::from_millis(100))? {
            if let Event::Key(key) = event::read()? {
                app.handle_key(key);
            }
        }
    }
    Ok(())
}

/// Run the terminal IDE with the arguments after the `bobcat` binary's own
/// `--cli` selector. The first positional argument is a file to open.
pub fn run(arguments: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    enable_raw_mode()?;
    let mut stdout = stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut app = App::new();
    // Launcher arguments: --wynxer <path> / --lynxer <path> / --lynxer-rs <path>
    // select explicit engine binaries; the first positional argument is a file to open.
    let mut args = arguments.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--wynxer" => {
                if let Some(path) = args.next() {
                    app.wynxer_bin = path.clone();
                }
            }
            "--lynxer" | "--lynxer-rs" => {
                if let Some(path) = args.next() {
                    app.lynxer_bin = path.clone();
                }
            }
            other if !other.starts_with('-') => {
                app.open(PathBuf::from(other));
                break;
            }
            _ => {}
        }
    }

    let result = run_app(&mut terminal, &mut app);

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    result?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_insert_and_backspace() {
        let mut app = App::new();
        app.insert("int x = 5;");
        assert_eq!(app.lines[0], "int x = 5;");
        assert_eq!(app.cursor.1, 10);
        app.backspace();
        assert_eq!(app.lines[0], "int x = 5");
        assert_eq!(app.cursor.1, 9);
    }

    #[test]
    fn test_enter_splits_line() {
        let mut app = App::new();
        app.insert("abc");
        app.cursor.1 = 1;
        app.enter();
        assert_eq!(app.lines, vec!["a", "bc"]);
        assert_eq!(app.cursor, (1, 0));
    }

    #[test]
    fn test_tab_inserts_four_spaces() {
        let mut app = App::new();
        app.insert("    ");
        assert_eq!(app.lines[0], "    ");
    }

    #[test]
    fn test_engine_detection() {
        let mut app = App::new();
        assert_eq!(app.engine(), "lynxer");
        app.path = Some(PathBuf::from("app.wynx"));
        assert_eq!(app.engine(), "wynxer");
        app.path = Some(PathBuf::from("index.wpf"));
        assert_eq!(app.engine(), "wynxer");
    }
}
