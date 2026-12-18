# Changelog

## 0.1.9b4 (in progress)

- Native compiler (`--compile-new` / `--compile-native`, alias): direct machine-code generation (M1 subset) for x86-64/AArch64 ELF and Windows x64/ARM64 PE, with `--arch/--target`, `-o`, `--verbose`, `--emit-ir`.
- Native compiler supports core control flow/functions and Linux x86-64 low-level memory builtins (M1 runtime stubs).
- Old bundling `--compile` kept temporarily for compatibility.
- Syntax/docs/bobcat updates: operator demos, low-level memory demo in `syntax.lynx`, Bobcat IDE/CLI improvements.
