// C ABI for running the interpreter's tool commands in-process.
//
// `liblynxer.so`/`lynxer.dll` already contains the C++ lexer, parser, linter,
// formatter, LSP and debugger. Rust hosts (including `rust-lynxer`) can call
// this entry point instead of spawning a separate `lynxer` executable, so the
// tool implementations are shared through the same library boundary as the
// embedding API in `lynxer.h`.
#ifndef LYNXER_TOOL_ABI_H
#define LYNXER_TOOL_ABI_H

#if defined(__cplusplus)
extern "C" {
#endif

// Runs one CLI/tool command. `argv[0]` must be the path of the calling
// executable (it is what the installer and IDE launcher report), followed by
// the arguments normally passed after `lynxer`. Returns the process exit code.
// The call is synchronous; the caller keeps ownership of every string.
int lynxer_run_tool(int argc, const char* const* argv);

#if defined(__cplusplus)
} // extern "C"
#endif

#endif // LYNXER_TOOL_ABI_H
