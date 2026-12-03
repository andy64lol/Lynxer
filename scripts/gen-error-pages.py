#!/usr/bin/env python3
"""Generate one Markdown and HTML help page for each stable Lynxer LE code."""
from __future__ import annotations

import html
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TABLE = ROOT / "docs" / "errorlist.md"
MD_DIR = ROOT / "docs" / "errors"
HTML_DIR = ROOT / "site" / "docs" / "errors"

GUIDANCE = {
    "binaryOperatorUnsupported": "Use an operator supported for both operand types, or convert an operand to a compatible type first.",
    "charEscapeCharacterUnknown": "Replace the escape with one supported by Lynxer, or remove the backslash if you meant a literal character.",
    "charEscapeUnterminated": "Complete the escape sequence and close the character literal. Check that the backslash is followed by a valid escape character.",
    "charLengthInvalid": "Make the character literal contain exactly one character (or use a string literal for multiple characters).",
    "charUnterminated": "Add the missing closing quote and check for an unescaped quote inside the literal.",
    "characterUnexpected": "Remove or correct the unexpected character. Check nearby punctuation, quotes, and operator spelling.",
    "classUnknown": "Check the class name for a spelling or capitalization mistake and make sure its declaration is in scope. For new code, prefer a template.",
    "commentMultilineUnterminated": "Close the multiline comment with its matching delimiter, or remove the opening delimiter if it was unintended.",
    "deprecatedClassDeclaration": "Replace the deprecated class declaration with a template and move construction behavior to the supported template form.",
    "deprecatedFunctionDeclaration": "Replace the old function declaration spelling with `fn` and update any affected call sites.",
    "deprecatedGlobalPrefix": "Remove the deprecated `global.` prefix and use the current declaration syntax.",
    "deprecatedOperator": "Replace the deprecated operator with the alternative named in the diagnostic message.",
    "deprecatedTupleCoercion": "Construct a tuple explicitly instead of relying on an implicit conversion from a bracketed list.",
    "deprecatedWinApiBuiltin": "Use the documented WinAPI module interface in place of the deprecated built-in call.",
    "divisionByZero": "Check the divisor before dividing. Handle a zero value explicitly or choose a valid nonzero divisor.",
    "fieldAccessOnNone": "Check that the value is present before reading its field, and handle the `none` case explicitly.",
    "fieldUnknown": "Check the field spelling and the value's type. Use a field declared for that type.",
    "foreverMissingBreak": "Add a reachable `break` to the `forever` loop, or use a loop form with an explicit condition.",
    "functionDuplicated": "Rename one function or remove the duplicate declaration so each function name is defined only once in that scope.",
    "functionUnknown": "Check the function name and imports, and confirm the function is declared and visible at this call site.",
    "integerLiteralOutOfRange": "Use an integer within the supported range, or represent the value with a suitable numeric type or calculation.",
    "iterateCountInvalid": "Pass `iterate()` a valid nonnegative count in the supported integer range.",
    "lintConversionMayLoseInformation": "Use a conversion that preserves the value, or make the possible truncation or precision loss explicit and intentional.",
    "lintTypeMismatch": "Make the assigned value match the destination type, or convert it explicitly using a valid conversion.",
    "lintUnreachableStatement": "Move the statement to a reachable path or remove it. Check earlier `return`, `break`, and condition branches.",
    "lintUnusedParameter": "Use the parameter, remove it if it is unnecessary, or rename it according to the project's unused-parameter convention.",
    "lintUnusedVariable": "Use the variable, or remove its declaration if it is unnecessary.",
    "macroBodyExpected": "Add a valid macro body after the declaration, using the required braces and variadic parameter form.",
    "macroCodeblockUnterminated": "Close the caller-supplied macro code block with its matching delimiter.",
    "macroDeclarationExpected": "Use the documented macro declaration form and include a valid macro name and parameter list.",
    "macroDuplicated": "Rename or remove the duplicate macro declaration so the name is unique in the current file.",
    "macroExpansionLimitExceeded": "Reduce recursive or deeply nested macro expansion. Check macros that invoke themselves directly or indirectly.",
    "macroImportDuplicated": "Remove the repeated imported macro or give the conflicting macro a distinct name.",
    "macroInvocationUnterminated": "Close the macro invocation with its matching delimiter and check its argument list.",
    "macroUnknown": "Check the macro name, import the file that declares it, and confirm the declaration is visible here.",
    "mainFunctionMissing": "Add the required `fn main()` entry point to the program.",
    "methodUnknown": "Check the method spelling and confirm that the receiver's type provides that method.",
    "moduleNameMissing": "Give the module file or import path a valid name, including a file name where required.",
    "moduleNotFound": "Check the import path and file name, then ensure the module exists in a configured search location.",
    "nameDuplicated": "Rename or remove one of the declarations so the name is unique in the current scope.",
    "nameUnknown": "Check the spelling and scope of the name, and declare it or import the module that provides it.",
    "nativeModuleLifecycleFailure": "Check that the native module is initialized and shut down in the required order, and avoid using it after teardown.",
    "nativeModuleLoadFailed": "Verify the module path, file permissions, platform, and shared-library dependencies. Rebuild the module for the current system if needed.",
    "nativeValueInvalid": "Return a value that follows the native value ABI, with valid tags, lengths, and backing data.",
    "nativeValueNestingExceeded": "Reduce the nesting depth of the value returned across the native ABI boundary.",
    "nativeValueResultNull": "Return a valid result from the native function, or use the ABI's documented representation for an absent result.",
    "nativeValueTooManyItems": "Return fewer items or split the result into smaller values within the ABI's supported limit.",
    "nativeValueTypeTagUnknown": "Use a type tag defined by the native value ABI and ensure the tag matches the returned value.",
    "nativeValueTypeUnsupported": "Convert the value to a type supported by the native value ABI before returning it.",
    "numericValueExpected": "Pass a numeric value where the operation expects one, and convert text or other values explicitly when appropriate.",
    "parameterExpected": "Add the missing parameter in the function or macro declaration, or remove the extra separator.",
    "parserExpected": "Read the expected token in the diagnostic and correct the surrounding syntax, delimiters, or declaration form.",
    "rangeStepZero": "Choose a nonzero step for the range, or use a loop that does not require a step.",
    "rangeTypeInvalid": "Use numeric bounds and a numeric step with compatible types in the range loop.",
    "runtimeError": "Read the runtime message and traceback to find the failing operation, then correct its input or handle the failure explicitly.",
    "setupFunctionMissing": "Define the required `setup()` function when the program or target requires it.",
    "stringEscapeCharacterUnknown": "Replace the escape with a supported string escape, or remove the backslash to keep it literal.",
    "stringEscapeUnterminated": "Complete the escape sequence and close the string. Check that the trailing backslash is intentional.",
    "stringUnterminated": "Add the missing closing quote and check for an unescaped quote inside the string.",
    "structHasNoField": "Check the field name and the struct declaration. Add the field to the struct or use an existing field.",
    "typeDuplicated": "Rename or remove the duplicate type declaration so the type name is unique in the current scope.",
    "typeUnknown": "Check the type spelling and imports, and use a type declared or provided by the current module.",
    "unaryNumberRequired": "Apply unary minus to a numeric value, or convert the value to a supported number first.",
    "unaryOperatorUnsupported": "Use a unary operator supported for this value's type, or convert the value to a compatible type.",
    "valueNotCallable": "Call a function value. Check that the name was not shadowed by a non-function value.",
    "valueTypeMismatch": "Make the value compatible with the destination type or add an explicit supported conversion.",
    "variableUnknown": "Check the variable spelling and scope, and declare it before use.",
}

rows = []
section = "Diagnostic"
for line in TABLE.read_text(encoding="utf-8").splitlines():
    heading = re.match(r"^### (.+)$", line)
    if heading:
        section = heading.group(1)
    row = re.match(r"\| `LE(\d{3})` \| `([^`]+)` \| (.+) \|$", line)
    if row:
        number, name, pattern = row.groups()
        rows.append(("LE" + number, name, pattern.strip().strip("`"), section))

if not rows:
    raise SystemExit("No LE codes found in docs/errorlist.md")
if len({code for code, *_ in rows}) != len(rows):
    raise SystemExit("Duplicate LE code in docs/errorlist.md")

MD_DIR.mkdir(parents=True, exist_ok=True)
HTML_DIR.mkdir(parents=True, exist_ok=True)

for code, name, pattern, section in rows:
    guidance = GUIDANCE.get(name, "Read the full diagnostic and adjust the code or input so it follows the documented language rule.")
    title = f"{code}: {name}"
    markdown = f"""# {title}

**Category:** {section}  
**Message pattern:** `{pattern}`

## How to resolve it

{guidance}

## Catch this runtime error

For catchable runtime errors, match the stable code directly:

```lynx
try {{
    // operation that may raise {name}
}} catch ({code}) {{
    println(exceptionInfo());
}}
```

Some codes describe lexer, parser, lint, or warning diagnostics and cannot be caught at runtime. See the [complete error reference](../errorlist.md) for diagnostic behavior and details.
"""
    (MD_DIR / f"{code}.md").write_text(markdown, encoding="utf-8")

    page = f"""<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>{html.escape(title)} - Lynxer errors</title>
  <link rel="stylesheet" href="../../style.css">
</head>
<body>
<header><div class="wrap header-inner"><div class="header-text"><h1><a href="../../index.html">Lynxer</a></h1><p>Error reference</p></div></div></header>
<main class="wrap">
  <p><a href="index.html">All error codes</a> · <a href="../errorlist.html">Full error reference</a></p>
  <h1>{html.escape(title)}</h1>
  <p><strong>Category:</strong> {html.escape(section)}<br><strong>Message pattern:</strong> <code>{html.escape(pattern)}</code></p>
  <h2>How to resolve it</h2>
  <p>{html.escape(guidance)}</p>
  <h2>Catch this runtime error</h2>
  <p>For catchable runtime errors, match the stable code directly:</p>
  <pre><code>try {{
    // operation that may raise {html.escape(name)}
}} catch ({code}) {{
    println(exceptionInfo());
}}</code></pre>
  <p>Some codes describe lexer, parser, lint, or warning diagnostics and cannot be caught at runtime. See the <a href="../errorlist.html">complete error reference</a> for details.</p>
</main>
</body>
</html>
"""
    (HTML_DIR / f"{code}.html").write_text(page, encoding="utf-8")

index_md = "# Lynxer error code guides\n\nIndividual resolution guides for every stable `LE###` diagnostic.\n\n" + "\n".join(f"- [`{code}` — `{name}`]({code}.md)" for code, name, *_ in rows) + "\n\nSee the [complete error and warning reference](../errorlist.md).\n"
(MD_DIR / "index.md").write_text(index_md, encoding="utf-8")

items = "\n".join(f'<li><a href="{code}.html"><code>{code}</code> — <code>{html.escape(name)}</code></a></li>' for code, name, *_ in rows)
index_html = f"""<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Error code guides - Lynxer</title><link rel="stylesheet" href="../../style.css"></head>
<body><header><div class="wrap header-inner"><div class="header-text"><h1><a href="../../index.html">Lynxer</a></h1><p>Error reference</p></div></div></header>
<main class="wrap"><p><a href="../errorlist.html">Complete error reference</a></p><h1>Lynxer error code guides</h1><p>Individual resolution guides for every stable <code>LE###</code> diagnostic.</p><ul>{items}</ul></main></body></html>
"""
(HTML_DIR / "index.html").write_text(index_html, encoding="utf-8")
print(f"Generated {len(rows)} Markdown and HTML error pages")
