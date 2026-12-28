use lynxer_abi::{export_int, export_string, lynxer_module};
use slint_interpreter::{ComponentDefinition, ComponentHandle};
use std::path::PathBuf;

fn compile_source(source: &str, path: PathBuf) -> Option<ComponentDefinition> {
    let compiler = slint_interpreter::Compiler::default();
    let result = spin_on::spin_on(compiler.build_from_source(source.to_owned(), path));
    let name = result.component_names().last()?.to_string();
    result.component(&name)
}

export_int!(lynx_slintAvailable, _args, { 1 });

export_string!(lynx_slintVersion, _args, {
    "slint-interpreter-rust".to_string()
});

export_int!(lynx_slintRunString, args, {
    let source = args.string(0);
    let Some(def) = compile_source(&source, PathBuf::from("inline.slint")) else {
        return 0;
    };
    let Ok(component) = def.create() else {
        return 0;
    };
    match component.run() {
        Ok(()) => 1,
        Err(_) => 0,
    }
});

export_int!(lynx_slintRunFile, args, {
    let path_str = args.string(0);
    let source = match std::fs::read_to_string(&path_str) {
        Ok(s) => s,
        Err(_) => return 0,
    };
    let Some(def) = compile_source(&source, PathBuf::from(&path_str)) else {
        return 0;
    };
    let Ok(component) = def.create() else {
        return 0;
    };
    match component.run() {
        Ok(()) => 1,
        Err(_) => 0,
    }
});

export_string!(lynx_slintPreviewString, args, {
    let s = args.string(0);
    let first = s.lines().next().unwrap_or("").to_string();
    let mut out = format!("len={}", s.len());
    if !first.is_empty() {
        out.push_str(";first=");
        out.push_str(&first);
    }
    out
});

static OPS: &[(&str, &str, &str)] = &[
    ("slintAvailable", "lynx_slintAvailable", "cdecl:int64()"),
    ("slintVersion", "lynx_slintVersion", "cdecl:cstring()"),
    ("slintRunString", "lynx_slintRunString", "cdecl:int64(cstring)"),
    ("slintRunFile", "lynx_slintRunFile", "cdecl:int64(cstring)"),
    ("slintPreviewString", "lynx_slintPreviewString", "cdecl:cstring(cstring)"),
];

lynxer_module!(OPS);
