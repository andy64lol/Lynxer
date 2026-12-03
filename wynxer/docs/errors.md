# Wynxer error codes

Wynxer diagnostics carry a stable numeric code (`WE001` …), printed as
`file:line:column: error[WE###]: message` or `[WE###] message` for CLI errors.
Codes are stable across releases; message text may change.

| Code | Name | Typical message |
| --- | --- | --- |
| `WE001` | `InvalidProjectName` | `invalid project name '...'` |
| `WE002` | `FileExists` | `'...' already exists; --init will not overwrite files` |
| `WE003` | `ExpectedIdentifier` | `expected identifier at L:C` |
| `WE004` | `ExpectedTypeName` | `expected type name at L:C` |
| `WE005` | `ExpectedModuleName` | `expected module name at L:C` |
| `WE006` | `ExpectedToken` | `expected ... at L:C` |
| `WE007` | `UnexpectedToken` | `unexpected token at L:C` |
| `WE008` | `UnexpectedCharacter` | `unexpected character '...' at L:C` |
| `WE009` | `JsExpectsString` | `js() expects a string literal at L:C` |
| `WE010` | `UnknownImportKind` | `unknown import kind '...'` |
| `WE011` | `PageHasNoBody` | `page '...' has no body` |
| `WE012` | `ContentsHasNoBody` | `contents block has no body` |
| `WE013` | `ScriptsHasNoBody` | `scripts block has no body` |
| `WE014` | `UnknownElementKind` | `unknown element kind '...'` |
| `WE015` | `NoPackageNames` | `no package names given` |
| `WE016` | `NpmFailed` | `npm ... failed with status ...` |
| `WE017` | `ArchManagedInstall` | `this installation is managed by an Arch package` |
| `WE018` | `NothingInstalled` | `nothing installed to remove` |
| `WE019` | `IdeNotFound` | `Bobcat IDE ... was not found` |
| `WE020` | `GuiIdeArguments` | `--gui-ide takes no arguments` |
| `WE021` | `CannotReadFile` | `cannot read '...'` / `could not read '...'` |
| `WE022` | `ParseFailed` | `parse failed: ...` |
| `WE023` | `BuildFailed` | `build failed: ...` |
| `WE024` | `CheckFailed` | `check failed: ...` |
| `WE025` | `Generic` | fallback for any other error |

`wynxer/src/errors.rs` is the single source of truth: `code_for_message`
classifies a message and `coded()` prefixes it with its code. The
`Diagnostic` type stores the code and renders it in source diagnostics.

## Lynxer codes

Lynxer uses its own `LE###` codes, documented in
[../docs/errorlist.md](../docs/errorlist.md) and generated from
`lynxer/errorcodes.txt`.
