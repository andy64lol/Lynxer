#!/usr/bin/env python3
"""Small stdio Language Server Protocol implementation for Lynxer."""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Any
from urllib.parse import unquote, urlparse


def project_root() -> Path:
    configured = os.environ.get("LYNXER_ROOT")
    if configured:
        return Path(configured)
    try:
        return Path(__file__).resolve().parents[1]
    except NameError:
        return Path.cwd()


ROOT = project_root()
DECLARATION = re.compile(
    r"^\s*(?:(fn|global|func|local|lambda|async|template|class|struct|enum)\s+)?"
    r"([A-Za-z_]\w*)"
)
FUNCTION = re.compile(
    r"^\s*(fn|global|func|local|lambda|async)\s+([A-Za-z_]\w*)\s*\((.*)"
)
VARIABLE = re.compile(
    r"^\s*(?:const\s+)?(?:[A-Za-z_]\w*)\s+([A-Za-z_]\w*)\s*="
)
BUILD = re.compile(
    r"^\s*build\s+[A-Za-z_]\w*\s*\(.*\)\s+named\s+([A-Za-z_]\w*)\s*;"
)
STATIC_DIAGNOSTIC = re.compile(
    r"^(.+):(\d+):(\d+): (error|warning)(?:\[([A-Za-z0-9]+(?: [A-Za-z0-9]+)?)\])?: (.*)$"
)
SOURCE_DIAGNOSTIC = re.compile(
    r"^lynxer: (.+):(\d+):(\d+): (?:\[([A-Za-z0-9]+(?: [A-Za-z0-9]+)?)\] )?(.*)$"
)

KEYWORDS = [
    "fn", "global", "func", "local", "lambda", "template", "build", "named",
    "extending", "class", "extends", "struct",
    "enum", "setup", "main", "return", "if", "elif", "else", "while",
    "for", "doWhile", "iterate", "forever", "switch", "case", "default",
    "try", "catch", "raise", "break", "continue", "restart", "new",
    "this", "super", "import", "importAs", "export", "const", "shared",
    "type", "of", "await", "exec", "codeblock", "inter", "true", "false",
    "none", "and", "or", "not", "xor", "is", "isnt",
]
TYPES = [
    "any", "int", "float", "num", "char", "str", "bool", "numBool", "bit",
    "byte", "int8", "int16", "int32", "int64", "uint8", "uint16", "uint32",
    "uint64", "float32", "float64", "list", "tuple", "sentinel", "object",
    "codeblock", "function", "functionAddress", "bytes",
]


def executable() -> str | None:
    configured = os.environ.get("LYNXER_EXECUTABLE")
    if configured:
        return configured
    candidate = ROOT / "lynxer" / ("lynxer.exe" if os.name == "nt" else "lynxer")
    if candidate.is_file():
        return str(candidate)
    return shutil.which("lynxer")


def uri_path(uri: str) -> str:
    parsed = urlparse(uri)
    path = unquote(parsed.path)
    if os.name == "nt" and path.startswith("/") and len(path) > 2 and path[2] == ":":
        path = path[1:]
    return path


def position_offset(text: str, line: int, character: int) -> int:
    lines = text.splitlines(keepends=True)
    if not lines:
        return 0
    line = min(max(line, 0), len(lines) - 1)
    return sum(len(item) for item in lines[:line]) + min(character, len(lines[line]))


def word_at(text: str, position: dict[str, int]) -> tuple[str, int, int]:
    offset = position_offset(text, position.get("line", 0), position.get("character", 0))
    start = offset
    end = offset
    while start > 0 and (text[start - 1].isalnum() or text[start - 1] == "_"):
        start -= 1
    while end < len(text) and (text[end].isalnum() or text[end] == "_"):
        end += 1
    return text[start:end], start, end


def declaration_locations(uri: str, text: str) -> list[dict[str, Any]]:
    declarations: list[dict[str, Any]] = []
    for line_number, line in enumerate(text.splitlines()):
        function = FUNCTION.match(line)
        if function:
            kind, name, _signature = function.groups()
            start = line.find(name)
            declarations.append({
                "name": name, "kind": kind, "signature": line.strip(),
                "line": line_number, "character": start, "uri": uri,
            })
            continue
        match = DECLARATION.match(line)
        if match and match.group(1) in {"template", "class", "struct", "enum"}:
            kind, name = match.groups()
            declarations.append({
                "name": name, "kind": kind, "signature": line.strip(),
                "line": line_number, "character": line.find(name), "uri": uri,
            })
            continue
        build = BUILD.match(line)
        if build:
            name = build.group(1)
            declarations.append({
                "name": name, "kind": "variable", "signature": line.strip(),
                "line": line_number, "character": build.start(1), "uri": uri,
            })
            continue
        variable = VARIABLE.match(line)
        if variable:
            name = variable.group(1)
            declarations.append({
                "name": name, "kind": "variable", "signature": line.strip(),
                "line": line_number, "character": line.find(name), "uri": uri,
            })
    return declarations


class LynxerLanguageServer:
    def __init__(self) -> None:
        self.documents: dict[str, dict[str, Any]] = {}
        self.shutdown_requested = False
        self.docs_root = ROOT / "docs"
        self.binary = executable()
        self.workspace_root: Path | None = None
        self.workspace_index: dict[str, list[dict[str, Any]]] = {}

    def set_workspace_root(self, root: str | Path | None) -> None:
        if not root:
            self.workspace_root = None
            self.workspace_index = {}
            return
        candidate = Path(root)
        self.workspace_root = candidate if candidate.is_dir() else None
        self.index_workspace()

    def index_workspace(self) -> None:
        self.workspace_index = {}
        if self.workspace_root is None:
            return
        for path in sorted(self.workspace_root.rglob("*.lynx")):
            try:
                text = path.read_text(encoding="utf-8")
            except OSError:
                continue
            uri = path.resolve().as_uri()
            if uri in self.documents:
                continue
            self.workspace_index[uri] = declaration_locations(uri, text)

    def refresh_workspace_file(self, uri: str, text: str | None = None) -> None:
        if uri in self.documents:
            self.workspace_index.pop(uri, None)
            return
        if text is None:
            path = Path(uri_path(uri))
            try:
                text = path.read_text(encoding="utf-8")
            except OSError:
                self.workspace_index.pop(uri, None)
                return
        self.workspace_index[uri] = declaration_locations(uri, text)

    def workspace_declarations(self) -> list[dict[str, Any]]:
        result: list[dict[str, Any]] = []
        for uri, decls in self.workspace_index.items():
            if uri in self.documents:
                continue
            result.extend(decls)
        return result

    def all_open_and_workspace_texts(self) -> dict[str, str]:
        texts = {uri: doc["text"] for uri, doc in self.documents.items()}
        if self.workspace_root is None:
            return texts
        for path in sorted(self.workspace_root.rglob("*.lynx")):
            uri = path.resolve().as_uri()
            if uri in texts:
                continue
            try:
                texts[uri] = path.read_text(encoding="utf-8")
            except OSError:
                continue
        return texts

    def send(self, payload: dict[str, Any]) -> None:
        body = json.dumps(payload, separators=(",", ":")).encode("utf-8")
        sys.stdout.buffer.write(f"Content-Length: {len(body)}\r\n\r\n".encode())
        sys.stdout.buffer.write(body)
        sys.stdout.buffer.flush()

    def respond(self, request_id: Any, result: Any) -> None:
        self.send({"jsonrpc": "2.0", "id": request_id, "result": result})

    def notify(self, method: str, params: dict[str, Any]) -> None:
        self.send({"jsonrpc": "2.0", "method": method, "params": params})

    def diagnostics(self, uri: str) -> list[dict[str, Any]]:
        document = self.documents.get(uri)
        if document is None:
            return []
        if self.binary is None:
            return [self.make_diagnostic(
                1, 1, "warning",
                "Lynxer executable not found; set LYNXER_EXECUTABLE to enable diagnostics",
            )]
        text = document["text"]
        diagnostics: list[dict[str, Any]] = []
        try:
            original_path = uri_path(uri)
            temp_directory = Path(original_path).parent if original_path else None
            if temp_directory is not None and not temp_directory.is_dir():
                temp_directory = None
            with tempfile.NamedTemporaryFile(
                mode="w", suffix=".lynx", encoding="utf-8", newline="\n",
                delete=False, dir=temp_directory,
            ) as source:
                source.write(text)
                source_path = source.name
            try:
                result = subprocess.run(
                    [self.binary, "--lint", source_path],
                    capture_output=True, text=True, timeout=15, check=False,
                )
            finally:
                os.unlink(source_path)
        except (OSError, subprocess.TimeoutExpired) as error:
            return [{
                "range": {"start": {"line": 0, "character": 0},
                          "end": {"line": 0, "character": 1}},
                "severity": 2, "source": "lynxer-lsp",
                "message": f"Could not run Lynxer static analysis: {error}",
            }]

        output = (result.stderr + "\n" + result.stdout).splitlines()
        for line in output:
            match = STATIC_DIAGNOSTIC.match(line)
            if match:
                _, line_number, column, severity, code, message = match.groups()
                if code:
                    code = code.split()[-1]
                diagnostics.append(self.make_diagnostic(
                    int(line_number), int(column), severity, message, code
                ))
                continue
            match = SOURCE_DIAGNOSTIC.match(line)
            if match:
                _, line_number, column, code, message = match.groups()
                if code:
                    code = code.split()[-1]
                diagnostics.append(self.make_diagnostic(
                    int(line_number), int(column), "error", message, code
                ))
        if result.returncode != 0 and not diagnostics:
            message = (result.stderr or result.stdout).strip()
            if message:
                diagnostics.append(self.make_diagnostic(1, 1, "error", message))
        return diagnostics

    @staticmethod
    def make_diagnostic(line: int, column: int, severity: str,
                        message: str, code: str | None = None) -> dict[str, Any]:
        start_line = max(0, line - 1)
        start_column = max(0, column - 1)
        diagnostic = {
            "range": {
                "start": {"line": start_line, "character": start_column},
                "end": {"line": start_line, "character": start_column + 1},
            },
            "severity": 1 if severity == "error" else 2,
            "source": "lynxer",
            "message": message,
        }
        if code:
            diagnostic["code"] = code
        return diagnostic

    def publish_diagnostics(self, uri: str) -> None:
        document = self.documents.get(uri, {})
        self.notify("textDocument/publishDiagnostics", {
            "uri": uri,
            "version": document.get("version"),
            "diagnostics": self.diagnostics(uri),
        })

    def all_declarations(self) -> list[dict[str, Any]]:
        result: list[dict[str, Any]] = []
        for uri, document in self.documents.items():
            result.extend(declaration_locations(uri, document["text"]))
        result.extend(self.workspace_declarations())
        return result

    def completion(self, uri: str, position: dict[str, int]) -> dict[str, Any]:
        document = self.documents.get(uri, {"text": ""})
        text = document["text"]
        offset = position_offset(text, position.get("line", 0),
                                 position.get("character", 0))
        before = text[:offset]
        prefix_match = re.search(r"[A-Za-z_]\w*$", before)
        prefix = prefix_match.group(0) if prefix_match else ""
        items: dict[str, dict[str, Any]] = {}
        # imported module member completion: foo.<prefix>
        for item in self.imported_member_completions(uri, text, position):
            name = item['label']
            if name not in items:
                items[name] = item
        # import module name completion
        if re.search(r"\bimport(?:As|All)?\s+[A-Za-z_]*\w*$", before):
            for item in self.module_completions(prefix):
                items.setdefault(item['label'], item)
        for word in KEYWORDS + TYPES:
            if word.startswith(prefix):
                items[word] = {"label": word, "kind": 14, "detail": "Lynxer keyword/type"}
        for declaration in self.all_declarations():
            name = declaration["name"]
            if name.startswith(prefix):
                kind = 3 if declaration["kind"] in {
                    "fn", "global", "func", "local", "lambda", "async"
                } else (7 if declaration["kind"] in {
                    "template", "class", "struct", "enum"
                } else 6)
                items[name] = {
                    "label": name, "kind": kind,
                    "detail": declaration["signature"],
                    "data": {"name": name},
                }
        for name in self.builtin_names():
            if name.startswith(prefix):
                items.setdefault(name, {
                    "label": name, "kind": 3, "detail": "Lynxer built-in",
                    "data": {"name": name},
                })
        start_character = position.get("character", 0) - len(prefix)
        for item in items.values():
            item["textEdit"] = {
                "range": {
                    "start": {"line": position.get("line", 0),
                              "character": max(0, start_character)},
                    "end": {"line": position.get("line", 0),
                            "character": position.get("character", 0)},
                },
                "newText": item["label"],
            }
        return {"isIncomplete": False, "items": list(items.values())}

    def builtin_names(self) -> list[str]:
        page = self.docs_root / "builtins.md"
        if not page.is_file():
            return []
        names: set[str] = set()
        for match in re.finditer(r"`([A-Za-z_]\w*)\(", page.read_text(encoding="utf-8")):
            names.add(match.group(1))
        return sorted(names)

    def definition(self, name: str) -> list[dict[str, Any]]:
        matches = []
        for declaration in self.all_declarations():
            if declaration["name"] != name:
                continue
            line = declaration["line"]
            column = declaration["character"]
            matches.append({
                "uri": declaration["uri"],
                "range": {"start": {"line": line, "character": column},
                          "end": {"line": line, "character": column + len(name)}},
            })
        return matches

    def references(self, name: str) -> list[dict[str, Any]]:
        references = []
        for uri, text in self.all_open_and_workspace_texts().items():
            for line_number, line in enumerate(text.splitlines()):
                for match in re.finditer(rf"\b{re.escape(name)}\b", line):
                    references.append({
                        "uri": uri,
                        "range": {"start": {"line": line_number,
                                             "character": match.start()},
                                  "end": {"line": line_number,
                                           "character": match.end()}},
                    })
        return references

    def documentation(self, name: str) -> str:
        for page_name in ("functions.md", "templates.md", "classes.md",
                          "types.md", "builtins.md"):
            page = self.docs_root / page_name
            if not page.is_file():
                continue
            lines = page.read_text(encoding="utf-8").splitlines()
            for index, line in enumerate(lines):
                if f"`{name}`" not in line and not re.search(
                    rf"\b{re.escape(name)}\s*\(", line
                ):
                    continue
                heading = index
                while heading > 0 and not lines[heading].startswith("#"):
                    heading -= 1
                excerpt = lines[heading:min(len(lines), heading + 12)]
                return "\n".join(excerpt).strip()
        return ""

    def hover(self, uri: str, position: dict[str, int]) -> dict[str, Any] | None:
        document = self.documents.get(uri)
        if document is None:
            return None
        name, _, _ = word_at(document["text"], position)
        if not name:
            return None
        declaration = next((item for item in self.all_declarations()
                            if item["name"] == name), None)
        content = f"`{name}`"
        if declaration:
            content = f"```lynx\n{declaration['signature']}\n```"
        hint = self.documentation(name)
        if hint:
            content += "\n\n" + hint
        elif name in self.builtin_names():
            content += "\n\nLynxer built-in function."
        return {"contents": {"kind": "markdown", "value": content}}

    def signature_help(self, uri: str, position: dict[str, int]) -> dict[str, Any] | None:
        document = self.documents.get(uri)
        if document is None:
            return None
        text = document["text"]
        offset = position_offset(text, position.get("line", 0), position.get("character", 0))
        before = text[:offset]
        # find the function name before the last unmatched '('
        depth = 0
        call_start = None
        for i in range(len(before) - 1, -1, -1):
            ch = before[i]
            if ch == ')':
                depth += 1
            elif ch == '(':
                if depth == 0:
                    call_start = i
                    break
                depth -= 1
        if call_start is None:
            return None
        prefix = before[:call_start]
        m = re.search(r"([A-Za-z_]\w*)\s*$", prefix)
        if not m:
            return None
        name = m.group(1)
        # count active parameter by commas at depth 0
        active = 0
        depth = 0
        for ch in before[call_start + 1:]:
            if ch in '([':
                depth += 1
            elif ch in ')]':
                depth = max(0, depth - 1)
            elif ch == ',' and depth == 0:
                active += 1
        signatures = []
        for decl in self.all_declarations():
            if decl["name"] != name or decl.get("kind") not in {"fn", "global", "func", "local", "lambda", "async"}:
                continue
            sig = decl.get("signature", "")
            params_match = re.search(r"\((.*)\)", sig)
            params = []
            if params_match:
                raw = params_match.group(1).strip()
                if raw:
                    # split top-level commas
                    buf = ''
                    depth2 = 0
                    for c in raw:
                        if c in '([':
                            depth2 += 1
                        elif c in ')]':
                            depth2 = max(0, depth2 - 1)
                        if c == ',' and depth2 == 0:
                            params.append({'label': buf.strip()})
                            buf = ''
                        else:
                            buf += c
                    if buf.strip():
                        params.append({'label': buf.strip()})
            signatures.append({
                'label': sig,
                'parameters': params,
                'documentation': self.documentation(name) or None,
            })
        # also check builtin docs
        if not signatures:
            doc = self.documentation(name)
            if doc:
                # try to extract a signature line
                for line in doc.splitlines():
                    if name + '(' in line:
                        sig = line.strip().strip('`')
                        params_match = re.search(r"\((.*)\)", sig)
                        params = []
                        if params_match:
                            raw = params_match.group(1).strip()
                            if raw:
                                params = [{'label': p.strip()} for p in raw.split(',') if p.strip()]
                        signatures.append({'label': sig, 'parameters': params, 'documentation': doc})
                        break
        if not signatures:
            return None
        return {'signatures': signatures, 'activeSignature': 0, 'activeParameter': active}

    def format_document(self, uri: str) -> list[dict[str, Any]]:
        document = self.documents.get(uri)
        if document is None or self.binary is None:
            return []
        text = document["text"]
        original_path = uri_path(uri)
        temp_directory = Path(original_path).parent if original_path else None
        if temp_directory is not None and not temp_directory.is_dir():
            temp_directory = None
        try:
            with tempfile.NamedTemporaryFile(
                mode="w", suffix=".lynx", encoding="utf-8", newline="\n",
                delete=False, dir=temp_directory,
            ) as source:
                source.write(text)
                source_path = source.name
            try:
                result = subprocess.run(
                    [self.binary, "--format", source_path],
                    capture_output=True, text=True, timeout=15, check=False,
                )
                if result.returncode != 0:
                    return []
                formatted = Path(source_path).read_text(encoding="utf-8")
            finally:
                os.unlink(source_path)
        except (OSError, subprocess.TimeoutExpired):
            return []
        if formatted == text:
            return []
        lines = text.splitlines()
        end_line = max(0, len(lines) - 1)
        end_char = len(lines[-1]) if lines else 0
        return [{
            'range': {
                'start': {'line': 0, 'character': 0},
                'end': {'line': end_line, 'character': end_char},
            },
            'newText': formatted,
        }]

    def prepare_rename(self, uri: str, position: dict[str, int]) -> dict[str, Any] | None:
        document = self.documents.get(uri)
        if document is None:
            return None
        name, start, end = word_at(document["text"], position)
        if not name:
            return None
        # compute line/character for start/end
        text = document["text"]
        # convert offsets to positions
        def offset_to_pos(off: int) -> dict[str, int]:
            line = text.count('\n', 0, off)
            col = off - (text.rfind('\n', 0, off) + 1)
            return {'line': line, 'character': col}
        return {'range': {'start': offset_to_pos(start), 'end': offset_to_pos(end)}, 'placeholder': name}

    def rename(self, uri: str, position: dict[str, int], new_name: str) -> dict[str, Any]:
        document = self.documents.get(uri)
        if document is None:
            return {'changes': {}}
        name, _, _ = word_at(document["text"], position)
        if not name or not new_name:
            return {'changes': {}}
        changes: dict[str, list[dict[str, Any]]] = {}
        for ref in self.references(name):
            changes.setdefault(ref['uri'], []).append({
                'range': ref['range'],
                'newText': new_name,
            })
        # sort edits in reverse order per file
        for uri_key in changes:
            changes[uri_key].sort(key=lambda e: (e['range']['start']['line'], e['range']['start']['character']), reverse=True)
        return {'changes': changes}

    def module_completions(self, prefix: str) -> list[dict[str, Any]]:
        items = []
        seen = set()
        roots = []
        if self.workspace_root:
            roots.extend([self.workspace_root / 'modules', self.workspace_root / 'lynxer' / 'stdlib'])
        roots.append(self.docs_root.parent / 'lynxer' / 'stdlib')
        roots.append(ROOT / 'lynxer' / 'stdlib')
        for root in roots:
            if not root.is_dir():
                continue
            for path in root.glob('*.lynx'):
                name = path.stem
                if name.startswith(prefix) and name not in seen:
                    seen.add(name)
                    items.append({'label': name, 'kind': 9, 'detail': 'Lynxer module'})
            for path in root.iterdir():
                if path.is_dir():
                    name = path.name
                    if name.startswith(prefix) and name not in seen and (path / 'module.toml').is_file():
                        seen.add(name)
                        items.append({'label': name, 'kind': 9, 'detail': 'Lynxer module'})
        return items

    def imported_member_completions(self, uri: str, text: str, position: dict[str, int]) -> list[dict[str, Any]]:
        offset = position_offset(text, position.get("line", 0), position.get("character", 0))
        before = text[:offset]
        m = re.search(r"([A-Za-z_]\w*)\.([A-Za-z_]\w*)?$", before)
        if not m:
            return []
        module_name = m.group(1)
        member_prefix = m.group(2) or ''
        # find module source
        candidates = []
        if self.workspace_root:
            candidates += [
                self.workspace_root / 'modules' / module_name / f'{module_name}.lynx',
                self.workspace_root / 'modules' / module_name / 'src' / f'{module_name}.lynx',
                self.workspace_root / 'lynxer' / 'stdlib' / f'{module_name}.lynx',
                self.workspace_root / 'stdlib' / f'{module_name}.lynx',
            ]
        candidates += [
            ROOT / 'lynxer' / 'stdlib' / f'{module_name}.lynx',
            ROOT / 'stdlib' / f'{module_name}.lynx',
        ]
        for p in candidates:
            if p.is_file():
                try:
                    src = p.read_text(encoding='utf-8')
                except OSError:
                    return []
                items = []
                for decl in declaration_locations(p.resolve().as_uri(), src):
                    name = decl['name']
                    if name.startswith(member_prefix):
                        kind = 3 if decl['kind'] in {"fn","global","func","local","lambda","async"} else 6
                        items.append({'label': name, 'kind': kind, 'detail': decl['signature']})
                return items
        return []

    def document_symbols(self, uri: str) -> list[dict[str, Any]]:
        document = self.documents.get(uri)
        if document is None:
            return []
        symbols = []
        kinds = {"fn": 12, "global": 12, "func": 12, "local": 12, "lambda": 12,
                 "async": 12, "template": 5, "class": 5, "struct": 23, "enum": 10,
                 "variable": 13}
        lines = document["text"].splitlines()
        for declaration in declaration_locations(uri, document["text"]):
            line = declaration["line"]
            column = declaration["character"]
            name = declaration["name"]
            symbols.append({
                "name": name, "kind": kinds.get(declaration["kind"], 13),
                "detail": declaration["signature"],
                "range": {"start": {"line": line, "character": 0},
                          "end": {"line": line,
                                   "character": len(lines[line])}},
                "selectionRange": {
                    "start": {"line": line, "character": column},
                    "end": {"line": line, "character": column + len(name)},
                },
            })
        return symbols

    def handle(self, message: dict[str, Any]) -> None:
        method = message.get("method")
        params = message.get("params", {})
        request_id = message.get("id")
        if method == "initialize":
            root_uri = params.get("rootUri")
            root_path = params.get("rootPath")
            if root_uri and isinstance(root_uri, str) and root_uri.startswith("file:"):
                self.set_workspace_root(uri_path(root_uri))
            elif isinstance(root_path, str) and root_path:
                self.set_workspace_root(root_path)
            elif self.workspace_root is None:
                self.set_workspace_root(ROOT)
            self.respond(request_id, {
                "capabilities": {
                    "textDocumentSync": 1,
                    "completionProvider": {
                        "resolveProvider": True,
                        "triggerCharacters": [".", " ", "("],
                    },
                    "definitionProvider": True,
                    "referencesProvider": True,
                    "hoverProvider": True,
                    "documentSymbolProvider": True,
                    "workspaceSymbolProvider": True,
                    "renameProvider": {"prepareProvider": True},
                    "documentFormattingProvider": True,
                    "signatureHelpProvider": {"triggerCharacters": ["(", ","]},
                },
                "serverInfo": {"name": "lynxer-lsp", "version": "0.2.0"},
            })
            return
        if method == "initialized":
            return
        if method == "shutdown":
            self.shutdown_requested = True
            self.respond(request_id, None)
            return
        if method == "exit":
            return
        if method == "textDocument/didOpen":
            item = params["textDocument"]
            self.documents[item["uri"]] = {
                "text": item["text"], "version": item.get("version", 0)
            }
            self.publish_diagnostics(item["uri"])
            return
        if method == "textDocument/didChange":
            item = params["textDocument"]
            changes = params.get("contentChanges", [])
            if item["uri"] in self.documents and changes:
                self.documents[item["uri"]]["text"] = changes[-1]["text"]
                self.documents[item["uri"]]["version"] = item.get("version")
                self.publish_diagnostics(item["uri"])
            return
        if method == "textDocument/didSave":
            uri = params["textDocument"]["uri"]
            if "text" in params and uri in self.documents:
                self.documents[uri]["text"] = params["text"]
            self.refresh_workspace_file(uri, self.documents.get(uri, {}).get("text"))
            self.publish_diagnostics(uri)
            return
        if method == "textDocument/didClose":
            uri = params["textDocument"]["uri"]
            self.documents.pop(uri, None)
            self.refresh_workspace_file(uri)
            self.notify("textDocument/publishDiagnostics", {"uri": uri, "diagnostics": []})
            return
        if method == "textDocument/completion":
            uri = params["textDocument"]["uri"]
            self.respond(request_id, self.completion(uri, params["position"]))
            return
        if method == "completionItem/resolve":
            item = params
            name = item.get("data", {}).get("name", item.get("label", ""))
            detail = self.documentation(name)
            if detail:
                item["documentation"] = {"kind": "markdown", "value": detail}
            self.respond(request_id, item)
            return
        if method == "textDocument/hover":
            result = self.hover(params["textDocument"]["uri"], params["position"])
            self.respond(request_id, result)
            return
        if method == "textDocument/definition":
            uri = params["textDocument"]["uri"]
            name, _, _ = word_at(self.documents.get(uri, {}).get("text", ""),
                                 params["position"])
            matches = self.definition(name)
            same = [m for m in matches if m.get("uri") == uri]
            if len(same) == 1:
                self.respond(request_id, same[0])
            elif len(matches) == 1:
                self.respond(request_id, matches[0])
            else:
                self.respond(request_id, same if same else matches)
            return
        if method == "textDocument/references":
            uri = params["textDocument"]["uri"]
            name, _, _ = word_at(self.documents.get(uri, {}).get("text", ""),
                                 params["position"])
            self.respond(request_id, self.references(name))
            return
        if method == "textDocument/documentSymbol":
            self.respond(request_id,
                         self.document_symbols(params["textDocument"]["uri"]))
            return
        if method == "textDocument/signatureHelp":
            uri = params["textDocument"]["uri"]
            self.respond(request_id, self.signature_help(uri, params["position"]))
            return
        if method == "textDocument/formatting":
            uri = params["textDocument"]["uri"]
            self.respond(request_id, self.format_document(uri))
            return
        if method == "textDocument/prepareRename":
            uri = params["textDocument"]["uri"]
            self.respond(request_id, self.prepare_rename(uri, params["position"]))
            return
        if method == "textDocument/rename":
            uri = params["textDocument"]["uri"]
            new_name = params.get("newName", "")
            self.respond(request_id, self.rename(uri, params["position"], new_name))
            return
        if method == "workspace/didChangeWatchedFiles":
            for change in params.get("changes", []):
                uri = change.get("uri")
                if isinstance(uri, str) and uri.endswith(".lynx"):
                    self.refresh_workspace_file(uri)
            return
        if method == "workspace/symbol":
            query = params.get("query", "").lower()
            symbols = []
            for declaration in self.all_declarations():
                if query and query not in declaration["name"].lower():
                    continue
                line = declaration["line"]
                column = declaration["character"]
                name = declaration["name"]
                symbols.append({
                    "name": name, "kind": 12, "containerName": declaration["kind"],
                    "location": {
                        "uri": declaration["uri"],
                        "range": {"start": {"line": line, "character": column},
                                  "end": {"line": line,
                                           "character": column + len(name)}},
                    },
                })
            self.respond(request_id, symbols)
            return
        if request_id is not None:
            self.send({"jsonrpc": "2.0", "id": request_id,
                       "error": {"code": -32601, "message": f"Method not found: {method}"}})


def read_message() -> dict[str, Any] | None:
    headers: dict[str, str] = {}
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        if line in (b"\r\n", b"\n"):
            break
        key, separator, value = line.decode("ascii", errors="replace").partition(":")
        if separator:
            headers[key.lower()] = value.strip()
    length = int(headers.get("content-length", "0"))
    if length <= 0:
        return None
    body = sys.stdin.buffer.read(length)
    if len(body) != length:
        return None
    return json.loads(body.decode("utf-8"))


def main() -> int:
    server = LynxerLanguageServer()
    while True:
        message = read_message()
        if message is None:
            return 0
        if message.get("method") == "exit":
            return 0
        server.handle(message)


if __name__ == "__main__":
    raise SystemExit(main())
