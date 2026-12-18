# Modules

`import` and `importAs` load a module and bind its members under a namespace.
`importAll` additionally imports the module's top-level functions into the
current function namespace.

## Importing

Imports are **statements**, so they run from a function body — `setup()` is the
conventional place, but any function works:

```lynx
fn setup(){
    import("math");
    importAs("json", "j");
    importAll("math");
}

fn main(){}
```

A native shared library is named with its `.so` suffix:

```lynx
import("mylib.so");          // loads ./mylib.so or an stdlib library
```

A bare `import("math");` at file scope is a syntax error
(`expected top-level function declaration`).

Both arguments must be **string literals**; an expression such as
`importAs(path, "m")` is rejected with `expected module path string`. See
[importAs.md](importAs.md) for the alias rules.

## Search order

1. Embedded modules in a compiled executable.
2. The importing source file's directory, then the current working directory.
3. For a bare extensionless name, the nearest matching project module under
   `modules/<name>/`.
4. Local `stdlib/`, `lynxer/stdlib/` or `../lynxer/stdlib/` directories.
5. The stdlib shipped beside the interpreter.

Set `LYNXER_STDLIB` to an existing directory to choose the interpreter's
bundled-stdlib location. It also selects the directory read by
`--list-stdlibs`. For imports, this override is used at the final bundled
fallback, after source-relative, project and local stdlib paths. If the
variable is unset, empty, or names a missing directory, Lynxer uses its normal
executable-relative lookup. See [install.md](install.md#environment-variables).

- `import("math")` and `import("math.lynx")` are equivalent.
- A relative path such as `import("helpers/text.lynx")` is resolved from the
  importing source file's directory. Imports inside that module are resolved
  from the module's own directory, so modules and their dependencies may live
  in separate directories.
- A native library is named with its `.so` suffix; the stdlib `.lynx` wrappers
  load their own `.so` (for example `math.lynx` imports `math.so` as
  `nativeMath`).
- Imports are idempotent: importing the same module twice is a no-op.
- `importAll("math")` also makes the module's top-level functions callable by
  their unqualified names. It can be combined with `import` and `importAs`, and
  repeating `importAll` for the same module is harmless.
- A wildcard import exposes only top-level functions; nested functions remain
  available through their qualified path. If two wildcard imports export the
  same name, or a name conflicts with a function declared by the importing
  program, the later import fails with a source-located name-conflict error.
  Built-in functions may be shadowed, matching ordinary function lookup.
- A module that cannot be found reports
  `module 'nope' was not found` with the importing source location.

There is **no** `.lynxc` bytecode import in Lynxer.

## Directory modules

A bare import name can also load a **directory module**: a directory named after
the module with a manifest that names its entry point. This mirrors Node's
`node_modules/<name>/`.

```text
<project>/
  modules/foo/
    module.toml        # [module] ... entry = "src/main.lynx"
    src/main.lynx      # the module source
  main.lynx            # fn setup(){ import("foo"); }
```

`import("foo")` searches for `modules/foo/` by walking up from the importing
file's directory (and the current working directory) to the filesystem root, and
takes the nearest match — so a project's own `modules/` shadows a stdlib module
of the same name. Inside the directory it reads `entry` from the `[module]` table
of `module.toml` and loads that file; without a manifest it falls back to
`index.lynx`, then `main.lynx`.

The namespace is always the requested name, so `import("foo")` binding
`modules/foo/src/main.lynx` is reached as `foo.<function>()` — the entry
filename does not matter. Relative paths and native (`.so`) imports are
unaffected; only a bare, extensionless name looks in `modules/`.

Source files may export compile-time macros with `pub macro`. Those macros are
available to a file that imports the declaring source module; unprefixed macros
remain private to their source file. See [macros.md](macros.md).

## Calling module members

Members are reached through the module namespace: `<module>.<name>(...)`
(or `<alias>.<name>(...)` after `importAs`).

```lynx
fn setup(){
    import("math");
    importAs("json", "j");
    importAll("math");
}

fn main(){
    println(math.max(2, 5));                    // 5
    println(sqrt(9.0));                          // 3
    println(j.jsonGet("{\"a\": 1}", "a"));      // 1
}
```

Inside the module file itself, call its own functions by bare name. Functions
imported from another module use that module's name or alias as the prefix.

## Writing a module

Any `.lynx` file with functions is a module; `setup()` and `main()` are not
required for imported modules. Open it with a `////` docstring line so
`--list-stdlibs` can describe it:

```lynx
////
Small helper module.
////
fn setup(){}

fn twice(int n) -> int {
    return n * 2;
}

fn main(){}
```

A native backend exports `lynxer_module_init_v1`; see
[native-module-abi.md](native-module-abi.md).

## Errors inside a module

A syntax or run-time error raised while a module is loaded, or inside one of
its functions, is reported against **the module file** and its own line and
column — not against the program that imported it:

```
lynxer: lynxer/examples/module_error_lib.lynx:7:23: charAt() index is out of range
```

## Compiled programs

`--compile-legacy` embeds every transitively imported `.lynx` source and `.so` library
into the executable, so a compiled program needs nothing from the build tree.
Positional extra inputs and `--include` files are embedded too. See
[CLI.md](CLI.md).

## See also

- [importAs.md](importAs.md)
- [native-module-abi.md](native-module-abi.md)
- [builtins.md](builtins.md) — the builtins available without an import.
