//! Tree-walking interpreter. Variables live in a stack of function frames:
//! frame 0 is the top-level scope shared by `setup()` and `main()`, and every
//! call pushes a frame. Lookups walk the whole stack, which reproduces the
//! C++ environment's observed behaviour (a callee can see its caller's locals;
//! declarations still never escape their frame).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::io::{BufRead, Write};
use std::path::PathBuf;

use crate::ast::{
    CatchSelector, CodeblockArgument, Expression, Function, Program, Statement, StatementKind,
};
use crate::error::{display_code, Diagnostic};
use crate::ops::{apply_binary, apply_unary};
use crate::types::convert;
use crate::value::{value_to_string, CapturedVariable, FunctionValue, Value};

#[derive(Clone)]
struct Variable {
    type_name: String,
    value: Value,
    constant: bool,
    alias_of: Option<String>,
    borrow_mutable: bool,
    borrowers: HashSet<String>,
    moved: bool,
}

enum Flow {
    Normal,
    Break,
    Continue,
    Return(Value),
}

static ERROR_NAMESPACE: std::sync::OnceLock<std::sync::Mutex<String>> = std::sync::OnceLock::new();
static WARNING_NAMESPACE: std::sync::OnceLock<std::sync::Mutex<String>> = std::sync::OnceLock::new();

fn error_namespace() -> String {
    ERROR_NAMESPACE.get_or_init(|| std::sync::Mutex::new("GE".to_string())).lock().unwrap().clone()
}
fn warning_namespace() -> String {
    WARNING_NAMESPACE.get_or_init(|| std::sync::Mutex::new("GW".to_string())).lock().unwrap().clone()
}
fn set_error_namespace(v: String) { *ERROR_NAMESPACE.get_or_init(|| std::sync::Mutex::new("GE".to_string())).lock().unwrap() = v; }
fn set_warning_namespace(v: String) { *WARNING_NAMESPACE.get_or_init(|| std::sync::Mutex::new("GW".to_string())).lock().unwrap() = v; }
fn format_user_code(ns: &str, n: i64) -> String { format!("{}{:03}", ns, if n < 0 { 0 } else { n }) }

fn ownership_copy(value: &Value) -> Value {
    match value {
        Value::List(items) => Value::List(std::rc::Rc::new(items.as_ref().clone())),
        Value::Tuple(items) => Value::Tuple(std::rc::Rc::new(items.as_ref().clone())),
        Value::Enum(value) => Value::Enum(std::rc::Rc::new((**value).clone())),
        _ => value.clone(),
    }
}

fn add_template_field(
    fields: &mut Vec<(String, crate::value::VargroupFieldValue)>,
    name: &str,
    type_name: &str,
    value: Value,
    constant: bool,
) {
    let field = crate::value::VargroupFieldValue {
        type_name: type_name.to_string(),
        value,
        constant,
    };
    if let Some((_, existing)) = fields.iter_mut().find(|(field_name, _)| field_name == name) {
        *existing = field;
    } else {
        fields.push((name.to_string(), field));
    }
}

/// A loaded source module. `frames` is its persistent variable scope: it is
/// swapped into the interpreter while one of the module's functions runs, then
/// swapped back, matching the C++ module `Environment`.
#[derive(Clone)]
struct Module {
    /// Resolved source path, kept for module-attributed diagnostics.
    #[allow(dead_code)]
    display: String,
    source: String,
    frames: Vec<HashMap<String, Variable>>,
    functions: HashMap<String, Function>,
    structs: HashMap<String, crate::ast::StructDefinition>,
}

pub struct Interpreter<'a> {
    program: &'a Program,
    frames: Vec<HashMap<String, Variable>>,
    generic_type_scopes: Vec<HashMap<String, String>>,
    setup_in_progress: bool,
    main_override: Option<String>,
    active_exception_info: String,
    active_exception_code: String,
    modules: HashMap<String, Module>,
    /// Import key (module name or native path) to the namespace it was given.
    imported: HashMap<String, String>,
    /// Qualified call name to `(namespace, function name)`.
    module_functions: HashMap<String, (String, String)>,
    /// Structs imported from modules (module-scoped structs merged for lookup).
    imported_structs: HashMap<String, crate::ast::StructDefinition>,
    imported_struct_modules: HashMap<String, String>,
    /// Functions brought in by `importAll()`.
    wildcard_functions: HashMap<String, (String, String)>,
    /// Native functions registered by imported shared libraries.
    native_functions: HashMap<String, (usize, String)>,
    native_constants: HashMap<String, i64>,
    native_types: HashMap<String, String>,
    libraries: Vec<libloading::Library>,
    source_directory: PathBuf,
    module_loading: std::collections::HashSet<PathBuf>,
    current_module: Option<String>,
    current_module_functions: HashMap<String, Function>,
    current_function: Option<String>,
    forever_warning_suppressed: bool,
    deprecation_warning_suppressed: bool,
    warned_forever: HashSet<(i32, i32)>,
    warned_operators: HashSet<(i32, i32)>,
    debug_mode: bool,
    debug_breakpoints: std::collections::BTreeSet<i32>,
    debug_watches: std::collections::BTreeSet<String>,
    debug_step: bool,
    debug_next_depth: Option<usize>,
    debug_selected_frame: usize,
    debug_source: Vec<String>,
    program_frames: Vec<HashMap<String, Variable>>,
    in_module_call: usize,
    suspended_modules: Vec<(String, Module)>,
}

thread_local! {
    static HOST_PROGRAM_ARGS: RefCell<CString> =
        RefCell::new(CString::new("[]").expect("static JSON"));
    static PROGRAM_ARGS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

pub fn set_program_args(args: Vec<String>) {
    PROGRAM_ARGS.with(|slot| *slot.borrow_mut() = args);
}

extern "C" fn host_invoke(
    context: *mut c_void,
    name: *const c_char,
    has_argument: c_int,
    argument: f64,
) -> c_int {
    if context.is_null() || name.is_null() {
        return 1;
    }
    let interpreter = unsafe { &mut *(context as *mut Interpreter<'static>) };
    let name = unsafe { CStr::from_ptr(name) }
        .to_string_lossy()
        .to_string();
    let arguments = if has_argument != 0 {
        vec![Value::Float(argument)]
    } else {
        Vec::new()
    };
    let switched = interpreter.in_module_call > 0;
    let (saved_frames, saved_module, saved_module_funcs, suspended) = if switched {
        let suspended = interpreter.suspended_modules.pop();
        if let Some((ref ns, ref module)) = suspended {
            interpreter.modules.insert(ns.clone(), module.clone());
        }
        (
            std::mem::replace(
                &mut interpreter.frames,
                std::mem::take(&mut interpreter.program_frames),
            ),
            interpreter.current_module.take(),
            std::mem::take(&mut interpreter.current_module_functions),
            suspended,
        )
    } else {
        (Vec::new(), None, HashMap::new(), None)
    };
    let result = interpreter.call_with_codeblocks(&name, arguments, Vec::new(), 0, 0);
    if switched {
        interpreter.program_frames = std::mem::replace(&mut interpreter.frames, saved_frames);
        interpreter.current_module = saved_module;
        interpreter.current_module_functions = saved_module_funcs;
        if let Some((ns, module)) = suspended {
            interpreter.modules.remove(&ns);
            interpreter.suspended_modules.push((ns, module));
        }
    }
    match result {
        Ok(_) => 0,
        Err(_) => 1,
    }
}

extern "C" fn host_interrupted(_context: *mut c_void) -> c_int {
    c_int::from(crate::was_interrupted())
}

extern "C" fn host_program_args(context: *mut c_void) -> *const c_char {
    let _ = context;
    let args: Vec<String> = PROGRAM_ARGS.with(|slot| slot.borrow().clone());
    let args = if args.is_empty() {
        std::env::args().collect()
    } else {
        args
    };
    let json = format!(
        "[{}]",
        args.iter()
            .map(|value| format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\"")))
            .collect::<Vec<_>>()
            .join(",")
    );
    HOST_PROGRAM_ARGS.with(|slot| {
        *slot.borrow_mut() =
            CString::new(json).unwrap_or_else(|_| CString::new("[]").expect("static JSON"));
        slot.borrow().as_ptr()
    })
}

extern "C" fn host_blocking(
    _context: *mut c_void,
    body: unsafe extern "C" fn(*mut c_void),
    user: *mut c_void,
) -> c_int {
    unsafe { body(user) };
    0
}

extern "C" fn host_request_exit(_context: *mut c_void, code: i64) -> c_int {
    crate::request_exit(code as i32);
    0
}

fn collect_exec_names(_statements: &[Statement], out: &mut Vec<String>) {
    // Minimal fallback: support the common single-argument exec(value){{body}} pattern.
    if out.is_empty() {
        out.push("value".to_string());
    }
}

impl<'a> Interpreter<'a> {
    pub fn new(program: &'a Program) -> Self {
        crate::types::set_type_aliases(program.type_aliases.clone());
        Self {
            program,
            frames: vec![HashMap::new()],
            generic_type_scopes: vec![HashMap::new()],
            setup_in_progress: false,
            main_override: None,
            active_exception_info: String::new(),
            active_exception_code: String::new(),
            modules: HashMap::new(),
            imported: HashMap::new(),
            module_functions: HashMap::new(),
            imported_structs: HashMap::new(),
            imported_struct_modules: HashMap::new(),
            wildcard_functions: HashMap::new(),
            native_functions: HashMap::new(),
            native_constants: HashMap::new(),
            native_types: HashMap::new(),
            libraries: Vec::new(),
            source_directory: PathBuf::from("."),
            module_loading: std::collections::HashSet::new(),
            current_module: None,
            current_module_functions: HashMap::new(),
            current_function: None,
            forever_warning_suppressed: false,
            deprecation_warning_suppressed: false,
            warned_forever: HashSet::new(),
            warned_operators: HashSet::new(),
            debug_mode: false,
            debug_breakpoints: std::collections::BTreeSet::new(),
            debug_watches: std::collections::BTreeSet::new(),
            debug_step: false,
            debug_next_depth: None,
            debug_selected_frame: 0,
            debug_source: Vec::new(),
            program_frames: Vec::new(),
            in_module_call: 0,
            suspended_modules: Vec::new(),
        }
    }

    /// Set the directory relative imports are resolved against.
    pub fn with_source_directory(mut self, directory: &std::path::Path) -> Self {
        self.source_directory = directory.to_path_buf();
        self
    }

    fn resolve_type_name(&self, type_name: &str) -> String {
        self.generic_type_scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(type_name))
            .cloned()
            .unwrap_or_else(|| type_name.to_string())
    }

    fn convert_with_type_bindings(
        &self,
        value: Value,
        type_name: &str,
        line: i32,
        column: i32,
    ) -> Result<Value, Diagnostic> {
        let resolved = self.resolve_type_name(type_name);
        if let Value::Struct(record) = &value {
            if record.type_name == resolved { return Ok(value); }
        }
        if let Value::Struct(record) = &value {
            let mut current = record.type_name.as_str();
            while current != resolved.as_str() {
                let parent = self
                    .program
                    .classes
                    .get(current)
                    .and_then(|definition| definition.parent.as_deref())
                    .or_else(|| {
                        self.program
                            .templates
                            .get(current)
                            .and_then(|definition| definition.parent.as_deref())
                    });
                let Some(parent) = parent else {
                    break;
                };
                current = parent;
            }
            if current == resolved.as_str() {
                return Ok(value);
            }
        }
        convert(value, &resolved, line, column)
    }

    pub fn run(&mut self) -> Result<(), Diagnostic> {
        if let Some(setup) = self.program.functions.get("setup") {
            self.setup_in_progress = true;
            for parameter in &setup.parameters {
                let Some(default) = &parameter.default else {
                    self.setup_in_progress = false;
                    return Err(Diagnostic::new(
                        "setup() parameters must have defaults",
                        0,
                        0,
                    ));
                };
                let value = self.evaluate(default)?;
                let value = self.convert_with_type_bindings(value, &parameter.type_name, 0, 0)?;
                self.frames[0].insert(
                    parameter.name.clone(),
                    Variable {
                        type_name: parameter.type_name.clone(),
                        value,
                        constant: false,
                        alias_of: None,
                        borrow_mutable: false,
                        borrowers: HashSet::new(),
                        moved: false,
                    },
                );
            }
            self.execute_statements(&setup.statements)?;
            self.setup_in_progress = false;
        }

        let entry_name = self
            .main_override
            .clone()
            .unwrap_or_else(|| "main".to_string());
        let Some(entry) = self.program.functions.get(&entry_name) else {
            return Err(Diagnostic::new(
                format!("entry-point function '{entry_name}' was not found"),
                0,
                0,
            ));
        };
        self.invoke(entry, Vec::new(), 0, 0)?;
        if let Some(code) = crate::exit_request_should_unwind() {
            return Err(Diagnostic::new("", 0, 0).with_exit_code(code));
        }
        Ok(())
    }

    pub fn run_setup_only(&mut self) -> Result<(), Diagnostic> {
        let Some(setup) = self.program.functions.get("setup").cloned() else {
            return Ok(());
        };
        self.setup_in_progress = true;
        for parameter in &setup.parameters {
            let Some(default) = &parameter.default else {
                self.setup_in_progress = false;
                return Err(Diagnostic::new(
                    "setup() parameters must have defaults",
                    0,
                    0,
                ));
            };
            let value = self.evaluate(default)?;
            let value = self.convert_with_type_bindings(value, &parameter.type_name, 0, 0)?;
            self.frames[0].insert(
                parameter.name.clone(),
                Variable {
                    type_name: parameter.type_name.clone(),
                    value,
                    constant: false,
                    alias_of: None,
                    borrow_mutable: false,
                    borrowers: HashSet::new(),
                    moved: false,
                },
            );
        }
        self.execute_statements(&setup.statements)?;
        self.setup_in_progress = false;
        Ok(())
    }

    pub fn call_exported(
        &mut self,
        name: &str,
        arguments: Vec<Value>,
    ) -> Result<Value, Diagnostic> {
        self.call_with_codeblocks(name, arguments, Vec::new(), 0, 0)
    }

    fn invoke(
        &mut self,
        function: &Function,
        arguments: Vec<Value>,
        line: i32,
        column: i32,
    ) -> Result<Value, Diagnostic> {
        self.invoke_with_codeblocks(function, arguments, Vec::new(), line, column)
    }

    fn invoke_with_codeblocks(
        &mut self,
        function: &Function,
        arguments: Vec<Value>,
        codeblocks: Vec<Value>,
        line: i32,
        column: i32,
    ) -> Result<Value, Diagnostic> {
        if arguments.len() > function.parameters.len() {
            return Err(Diagnostic::new(
                format!(
                    "function '{}' expects at most {} arguments, received {}",
                    function.name,
                    function.parameters.len(),
                    arguments.len()
                ),
                line,
                column,
            ));
        }
        if codeblocks.len() != function.codeblock_parameters.len() {
            return Err(Diagnostic::new(
                format!(
                    "function '{}' expects exactly {} code block(s), but got {}",
                    function.name,
                    function.codeblock_parameters.len(),
                    codeblocks.len()
                ),
                line,
                column,
            ));
        }

        self.frames.push(HashMap::new());
        self.generic_type_scopes.push(HashMap::new());
        let saved_function = self.current_function.replace(function.name.clone());
        let result = (|| {
            for (index, parameter) in function.parameters.iter().enumerate() {
                let value = if index < arguments.len() {
                    arguments[index].clone()
                } else if let Some(default) = &parameter.default {
                    self.evaluate(default)?
                } else {
                    return Err(Diagnostic::new(
                        format!(
                            "function '{}' expects at least {} arguments, received {}",
                            function.name,
                            index + 1,
                            arguments.len()
                        ),
                        line,
                        column,
                    ));
                };
                let parameter_type = if parameter.infers_generic_type {
                    let inferred = value.type_name_owned();
                    let bindings = self.generic_type_scopes.last_mut().expect("generic scope");
                    if let Some(previous) = bindings.get(&parameter.type_name) {
                        if previous != &inferred {
                            return Err(Diagnostic::new(
                                format!(
                                    "generic type '{}' was inferred as both '{}' and '{}'",
                                    parameter.type_name, previous, inferred
                                ),
                                line,
                                column,
                            ));
                        }
                    } else {
                        bindings.insert(parameter.type_name.clone(), inferred.clone());
                    }
                    inferred
                } else {
                    self.resolve_type_name(&parameter.type_name)
                };
                let value =
                    self.convert_with_type_bindings(value, &parameter_type, line, column)?;
                self.frames.last_mut().expect("pushed frame").insert(
                    parameter.name.clone(),
                    Variable {
                        type_name: parameter_type,
                        value,
                        constant: false,
                        alias_of: None,
                        borrow_mutable: false,
                        borrowers: HashSet::new(),
                        moved: false,
                    },
                );
            }
            for (name, value) in function.codeblock_parameters.iter().zip(codeblocks) {
                let value = self.convert_with_type_bindings(value, "codeblock", line, column)?;
                self.frames.last_mut().expect("pushed frame").insert(
                    name.clone(),
                    Variable {
                        type_name: "codeblock".to_string(),
                        value,
                        constant: false,
                        alias_of: None,
                        borrow_mutable: false,
                        borrowers: HashSet::new(),
                        moved: false,
                    },
                );
            }

            // require contracts
            for req in &function.requires {
                let ok = self.evaluate(&req.expression)?;
                if !ok.is_truthy() {
                    return Err(Diagnostic::new(format!("require contract failed in function '{}'", function.name), req.line, req.column));
                }
            }

            let mut result = Value::None;
            if let Flow::Return(value) = self.execute_statements(&function.statements)? {
                result = value;
            }
            if let Some(return_type) = &function.return_type {
                result = self.convert_with_type_bindings(result, return_type, line, column)?;
            }
            // ensure contracts
            if !function.ensures.is_empty() {
                let has_result = self.frames.last().map(|f| f.contains_key("result")).unwrap_or(false);
                if !has_result {
                    let ty = function.return_type.clone().unwrap_or_else(|| "any".to_string());
                    self.frames.last_mut().expect("pushed frame").insert(
                        "result".to_string(),
                        Variable { type_name: ty, value: result.clone(), constant: false, alias_of: None, borrow_mutable: false, borrowers: HashSet::new(), moved: false },
                    );
                }
            }
            for ens in &function.ensures {
                let ok = self.evaluate(&ens.expression)?;
                if !ok.is_truthy() {
                    return Err(Diagnostic::new(format!("ensure contract failed in function '{}'", function.name), ens.line, ens.column));
                }
            }
            Ok(result)
        })();
        self.current_function = saved_function;
        self.frames.pop();
        self.generic_type_scopes.pop();
        result
    }

    fn execute_statements(&mut self, statements: &[Statement]) -> Result<Flow, Diagnostic> {
        for statement in statements {
            let flow = self.execute_statement(statement)?;
            if !matches!(flow, Flow::Normal) {
                return Ok(flow);
            }
        }
        Ok(Flow::Normal)
    }

    pub fn enable_debug(&mut self, breakpoints: std::collections::BTreeSet<i32>) {
        self.debug_mode = true;
        self.debug_breakpoints = breakpoints;
        self.debug_step = true; // break at first statement
        self.debug_next_depth = None;
    }

    pub fn set_debug_source(&mut self, source: &str) {
        self.debug_source = source.lines().map(|s| s.to_string()).collect();
    }

    fn debug_pause(&mut self, line: i32, column: i32) {
        if !self.debug_mode {
            return;
        }
        let at_break = line > 0 && self.debug_breakpoints.contains(&line);
        let at_step = self.debug_step
            || self
                .debug_next_depth
                .map(|d| self.frames.len() <= d)
                .unwrap_or(false);
        if !at_break && !at_step {
            return;
        }
        self.debug_step = false;
        self.debug_next_depth = None;
        eprintln!("(debug) stopped at line {line}:{column}");
        if line > 0 {
            if let Some(src) = self.debug_source.get((line - 1) as usize) {
                eprintln!("> {line}: {src}");
            }
        }
        self.debug_selected_frame = 0;
        if !self.debug_watches.is_empty() {
            for expression in self.debug_watches.clone() {
                match crate::parser::parse_expression_text(&expression)
                    .and_then(|parsed| self.evaluate(&parsed))
                {
                    Ok(value) => eprintln!(
                        "  watch {expression}: {} = {}",
                        value.type_name_owned(),
                        crate::value::value_to_string(&value)
                    ),
                    Err(error) => eprintln!("  watch {expression}: error: {}", error.message),
                }
            }
        }
        loop {
            use std::io::Write;
            eprint!("(dbg) ");
            let _ = std::io::stderr().flush();
            let mut input = String::new();
            if std::io::stdin().read_line(&mut input).is_err() {
                self.debug_mode = false;
                return;
            }
            let trimmed = input.trim();
            let parts: Vec<&str> = trimmed.split_whitespace().collect();
            // Newest frame is index 0, matching the C++ debugger's `frame n`.
            let selected = if self.frames.is_empty() {
                None
            } else {
                Some(self.frames.len() - 1 - self.debug_selected_frame.min(self.frames.len() - 1))
            };
            match parts.as_slice() {
                ["c"] | ["continue"] => {
                    return;
                }
                ["s"] | ["step"] => {
                    self.debug_step = true;
                    return;
                }
                ["n"] | ["next"] => {
                    self.debug_next_depth = Some(self.frames.len());
                    return;
                }
                ["out"] | ["finish"] => {
                    let d = self.frames.len().saturating_sub(1);
                    self.debug_next_depth = Some(d);
                    return;
                }
                ["bt"] | ["backtrace"] | ["where"] => {
                    for (i, frame) in self.frames.iter().enumerate().rev() {
                        let depth = self.frames.len() - 1 - i;
                        let mark = if depth == self.debug_selected_frame {
                            ">"
                        } else {
                            " "
                        };
                        eprintln!("{mark} frame {depth} ({} local(s))", frame.len());
                    }
                }
                ["frame", n] => match n.parse::<usize>() {
                    Ok(index) if index < self.frames.len() => {
                        self.debug_selected_frame = index;
                        eprintln!("selected frame {index}");
                    }
                    _ => {
                        let max = self.frames.len().saturating_sub(1);
                        eprintln!("frame index must be between 0 and {max}");
                    }
                },
                ["locals"] | ["vars"] | ["info", "locals"] => {
                    if let Some(frame) = selected.and_then(|i| self.frames.get(i)) {
                        let mut names: Vec<_> = frame.keys().cloned().collect();
                        names.sort();
                        if names.is_empty() {
                            eprintln!("(no visible variables)");
                        }
                        for name in names {
                            if let Some(var) = frame.get(&name) {
                                eprintln!(
                                    "  {}: {} = {}",
                                    name,
                                    var.type_name,
                                    crate::value::value_to_string(&var.value)
                                );
                            }
                        }
                    }
                }
                ["l"] | ["list"] => {
                    let center = if line > 0 { line as usize } else { 1usize };
                    let start = center.saturating_sub(3);
                    let end = (center + 3).min(self.debug_source.len());
                    for i in start..end {
                        let mark = if (i as i32 + 1) == line { ">" } else { " " };
                        eprintln!("{mark} {:>4}: {}", i + 1, self.debug_source[i]);
                    }
                }
                ["p", name] | ["print", name] => {
                    let mut found = false;
                    // Search the selected frame first, then outer frames.
                    let start = selected.unwrap_or(0);
                    for index in (0..=start).rev() {
                        if let Some(frame) = self.frames.get(index) {
                            if let Some(var) = frame.get(*name) {
                                eprintln!(
                                    "{}: {} = {}",
                                    name,
                                    var.type_name,
                                    crate::value::value_to_string(&var.value)
                                );
                                found = true;
                                break;
                            }
                        }
                    }
                    if !found {
                        eprintln!("no local named '{name}'");
                    }
                }
                ["p", rest @ ..] | ["print", rest @ ..] | ["eval", rest @ ..]
                    if !rest.is_empty() =>
                {
                    let text = rest.join(" ");
                    match crate::parser::parse_expression_text(&text)
                        .and_then(|parsed| self.evaluate(&parsed))
                    {
                        Ok(value) => eprintln!(
                            "{} = {}",
                            value.type_name_owned(),
                            crate::value::value_to_string(&value)
                        ),
                        Err(error) => eprintln!("error: {}", error.message),
                    }
                }
                ["p"] | ["print"] => {
                    if let Some(frame) = selected.and_then(|i| self.frames.get(i)) {
                        let mut names: Vec<_> = frame.keys().cloned().collect();
                        names.sort();
                        for name in names {
                            if let Some(var) = frame.get(&name) {
                                eprintln!(
                                    "  {}: {} = {}",
                                    name,
                                    var.type_name,
                                    crate::value::value_to_string(&var.value)
                                );
                            }
                        }
                    }
                }
                ["break", _] => {
                    if let Ok(n) = parts[1].parse::<i32>() {
                        self.debug_breakpoints.insert(n);
                        eprintln!("breakpoint set at {n}");
                    } else {
                        eprintln!("usage: break <line>");
                    }
                }
                ["break"] => {
                    eprintln!("usage: break <line>");
                }
                ["delete"] | ["clear"] => {
                    self.debug_breakpoints.clear();
                    eprintln!("all breakpoints cleared");
                }
                ["delete", n] | ["clear", n] => {
                    if let Ok(n) = n.parse::<i32>() {
                        self.debug_breakpoints.remove(&n);
                        eprintln!("breakpoint removed at {n}");
                    }
                }
                ["breaks"] | ["info", "breakpoints"] => {
                    if self.debug_breakpoints.is_empty() {
                        eprintln!("(no breakpoints)");
                    }
                    for b in &self.debug_breakpoints {
                        eprintln!("  {b}");
                    }
                }
                ["watch", rest @ ..] if !rest.is_empty() => {
                    let text = rest.join(" ");
                    self.debug_watches.insert(text.clone());
                    eprintln!("watch added: {text}");
                }
                ["unwatch", rest @ ..] if !rest.is_empty() => {
                    let text = rest.join(" ");
                    if self.debug_watches.remove(&text) {
                        eprintln!("watch removed: {text}");
                    } else {
                        eprintln!("no watch named '{text}'");
                    }
                }
                ["watches"] => {
                    if self.debug_watches.is_empty() {
                        eprintln!("(no watches)");
                    }
                    for name in &self.debug_watches {
                        eprintln!("  {name}");
                    }
                }
                ["q"] | ["quit"] | ["detach"] => {
                    self.debug_mode = false;
                    eprintln!("debugger detached; program continues");
                    return;
                }
                ["help"] | ["?"] => {
                    eprintln!("commands:");
                    eprintln!("  c/continue         continue execution");
                    eprintln!("  s/step             step to next statement");
                    eprintln!("  n/next             step over calls");
                    eprintln!("  out/finish         run until current frame returns");
                    eprintln!("  bt/backtrace/where show frames");
                    eprintln!("  frame <n>          select a stack frame");
                    eprintln!("  locals/vars        show locals in selected frame");
                    eprintln!("  p/print <name>     print a local variable");
                    eprintln!("  l/list             show source around current line");
                    eprintln!("  break <line>       set breakpoint");
                    eprintln!("  delete/clear [n]   remove one or all breakpoints");
                    eprintln!("  breaks             list breakpoints");
                    eprintln!("  watch <expr>       watch an expression");
                    eprintln!("  unwatch <expr>     remove a watch");
                    eprintln!("  watches            list watches");
                    eprintln!("  print/eval <expr>  evaluate an expression");
                    eprintln!("  q/quit/detach      detach and continue");
                }
                [] => {}
                _ => {
                    eprintln!("unknown debug command '{trimmed}'; try 'help'");
                }
            }
        }
    }

    fn execute_statement(&mut self, statement: &Statement) -> Result<Flow, Diagnostic> {
        if crate::was_interrupted() {
            return Err(Diagnostic::new(
                "interrupted",
                statement.line,
                statement.column,
            ));
        }
        if let Some(code) = crate::exit_request_should_unwind() {
            return Err(Diagnostic::new("", statement.line, statement.column).with_exit_code(code));
        }
        if self.debug_mode && statement.line > 0 {
            self.debug_pause(statement.line, statement.column);
        }
        let (line, column) = (statement.line, statement.column);
        match &statement.kind {
            StatementKind::Declare {
                type_name,
                name,
                value,
                constant,
            } => {
                let value = self.evaluate(value)?;
                let value = self.convert_with_type_bindings(value, type_name, line, column)?;
                self.frames.last_mut().expect("frame").insert(
                    name.clone(),
                    Variable {
                        type_name: type_name.clone(),
                        value,
                        constant: *constant,
                        alias_of: None,
                        borrow_mutable: false,
                        borrowers: HashSet::new(),
                        moved: false,
                    },
                );
                Ok(Flow::Normal)
            }
            StatementKind::SharedDeclare {
                type_name,
                name,
                source,
            } => {
                if name == source {
                    return Err(Diagnostic::new(
                        "a variable cannot be shared with itself",
                        line,
                        column,
                    ));
                }
                let canonical = self.canonical_variable_name(source).ok_or_else(|| {
                    Diagnostic::new(format!("unknown variable '{source}'"), line, column)
                })?;
                let value = self.convert_with_type_bindings(
                    self.get(source, line, column)?,
                    type_name,
                    line,
                    column,
                )?;
                self.frames.last_mut().expect("frame").insert(
                    name.clone(),
                    Variable {
                        type_name: type_name.clone(),
                        value,
                        constant: false,
                        alias_of: Some(canonical.clone()),
                        borrow_mutable: true,
                        borrowers: HashSet::new(),
                        moved: false,
                    },
                );
                self.find_variable_mut(&canonical)
                    .expect("shared source remains in scope")
                    .borrowers
                    .insert(name.clone());
                Ok(Flow::Normal)
            }
            StatementKind::Assign { name, value } => {
                let value = self.evaluate(value)?;
                self.assign(name, value, line, column)?;
                Ok(Flow::Normal)
            }
            StatementKind::FieldAssign {
                type_name,
                path,
                operation,
                value,
            } => {
                let Some(root) = path.first() else {
                    return Err(Diagnostic::new("invalid field assignment", line, column));
                };
                let object = self.get(root, line, column)?;
                let mut value = self.evaluate(value)?;
                if operation != "=" {
                    let current = get_vargroup_field(&object, &path[1..], line, column)?;
                    let operator = compound_operator(operation).ok_or_else(|| {
                        Diagnostic::new(
                            format!("unsupported compound assignment operator '{operation}'"),
                            line,
                            column,
                        )
                    })?;
                    value = apply_binary(operator, current, value, line, column)?;
                }
                set_vargroup_field(
                    &object,
                    &path[1..],
                    type_name.as_deref(),
                    value,
                    line,
                    column,
                )?;
                Ok(Flow::Normal)
            }
            StatementKind::Expression(expression) => {
                self.evaluate(expression)?;
                Ok(Flow::Normal)
            }
            StatementKind::CallWithCodeblocks { call, codeblocks } => {
                self.evaluate_call_with_codeblocks(call, codeblocks)?;
                Ok(Flow::Normal)
            }
            StatementKind::CodeblockDeclare { name, body } => {
                self.frames.last_mut().expect("frame").insert(
                    name.clone(),
                    Variable {
                        type_name: "codeblock".to_string(),
                        value: Value::Codeblock(std::rc::Rc::new(body.clone())),
                        constant: false,
                        alias_of: None,
                        borrow_mutable: false,
                        borrowers: HashSet::new(),
                        moved: false,
                    },
                );
                Ok(Flow::Normal)
            }
            StatementKind::Exec {
                arguments,
                block_name,
                body,
            } => {
                let code = if let Some(name) = block_name {
                    match self.get(name, line, column)? {
                        Value::Codeblock(body) => body,
                        value => {
                            return Err(Diagnostic::new(
                                format!("'{name}' is not a codeblock (got {})", value.type_name()),
                                line,
                                column,
                            ))
                        }
                    }
                } else {
                    std::rc::Rc::new(body.clone().unwrap_or_default())
                };
                if arguments.is_empty() {
                    return self.execute_statements(&code);
                }
                // Bind exec arguments to inferred names (C++ behavior for unnamed codeblock params).
                let mut names = Vec::new();
                collect_exec_names(&code, &mut names);
                if names.is_empty() && arguments.len() == 1 {
                    names.push("value".to_string());
                }
                if names.len() != arguments.len() {
                    return Err(Diagnostic::new(
                        format!(
                            "exec() expects {} values, received {}",
                            names.len(),
                            arguments.len()
                        ),
                        line,
                        column,
                    ));
                }
                let mut saved: Vec<(String, Option<Variable>)> = Vec::new();
                for (name, arg_expr) in names.iter().zip(arguments.iter()) {
                    let value = self.evaluate(arg_expr)?;
                    let prev = self.frames.last().and_then(|f| f.get(name).cloned());
                    saved.push((name.clone(), prev));
                    self.frames.last_mut().unwrap().insert(
                        name.clone(),
                        Variable {
                            type_name: "any".to_string(),
                            value,
                            constant: false,
                            alias_of: None,
                            borrow_mutable: false,
                            borrowers: HashSet::new(),
                            moved: false,
                        },
                    );
                }
                let result = self.execute_statements(&code);
                for (name, prev) in saved {
                    if let Some(var) = prev {
                        self.frames.last_mut().unwrap().insert(name, var);
                    } else {
                        self.frames.last_mut().unwrap().remove(&name);
                    }
                }
                result
            }
            StatementKind::If {
                branches,
                else_body,
            } => {
                for (condition, body) in branches {
                    if self.evaluate(condition)?.is_truthy() {
                        return self.execute_statements(body);
                    }
                }
                if let Some(body) = else_body {
                    return self.execute_statements(body);
                }
                Ok(Flow::Normal)
            }
            StatementKind::While { condition, body } => {
                while self.evaluate(condition)?.is_truthy() {
                    match self.execute_statements(body)? {
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                        _ => {}
                    }
                }
                Ok(Flow::Normal)
            }
            StatementKind::DoWhile { condition, body } => {
                loop {
                    match self.execute_statements(body)? {
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                        _ => {}
                    }
                    if let Some(condition) = condition {
                        if !self.evaluate(condition)?.is_truthy() {
                            break;
                        }
                    }
                }
                Ok(Flow::Normal)
            }
            StatementKind::For {
                initializer,
                condition,
                update,
                body,
            } => {
                self.execute_statement(initializer)?;
                while self.evaluate(condition)?.is_truthy() {
                    match self.execute_statements(body)? {
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                        _ => {}
                    }
                    self.execute_statement(update)?;
                }
                Ok(Flow::Normal)
            }
            StatementKind::RangeFor {
                type_name,
                name,
                start,
                end,
                inclusive,
                step,
                body,
            } => {
                let start_value = self.evaluate(start)?;
                let end_value = self.evaluate(end)?;
                let step_value = match step {
                    Some(step) => self.evaluate(step)?,
                    None => Value::Int(1),
                };
                let (start_integer, end_integer, step_integer) =
                    match (&start_value, &end_value, &step_value) {
                        (Value::Int(start), Value::Int(end), Value::Int(step)) => {
                            (*start, *end, *step)
                        }
                        _ => {
                            return Err(Diagnostic::new(
                                "for range bounds and step must be integers",
                                line,
                                column,
                            ));
                        }
                    };
                if step_integer == 0 {
                    return Err(Diagnostic::new(
                        "for range step must not be zero",
                        line,
                        column,
                    ));
                }
                let resolved_type = if type_name.is_empty() {
                    "int"
                } else {
                    type_name.as_str()
                };
                let start_value = self.convert_with_type_bindings(
                    Value::Int(start_integer),
                    resolved_type,
                    line,
                    column,
                )?;
                self.frames.last_mut().expect("frame").insert(
                    name.clone(),
                    Variable {
                        type_name: resolved_type.to_string(),
                        value: start_value,
                        constant: false,
                        alias_of: None,
                        borrow_mutable: false,
                        borrowers: HashSet::new(),
                        moved: false,
                    },
                );
                let ascending = step_integer > 0;
                let mut value = start_integer;
                loop {
                    let in_range = if ascending {
                        if *inclusive {
                            value <= end_integer
                        } else {
                            value < end_integer
                        }
                    } else if *inclusive {
                        value >= end_integer
                    } else {
                        value > end_integer
                    };
                    if !in_range {
                        break;
                    }
                    let converted = self.convert_with_type_bindings(
                        Value::Int(value),
                        resolved_type,
                        line,
                        column,
                    )?;
                    self.assign(name, converted, line, column)?;
                    match self.execute_statements(body)? {
                        Flow::Break => break,
                        Flow::Return(result) => return Ok(Flow::Return(result)),
                        _ => {}
                    }
                    value = value.wrapping_add(step_integer);
                }
                Ok(Flow::Normal)
            }
            StatementKind::Iterate { count, body } => {
                let count_value = self.evaluate(count)?;
                let Value::Int(count_value) = count_value else {
                    return Err(Diagnostic::new(
                        "iterate() count must be an integer",
                        line,
                        column,
                    ));
                };
                let mut index = 0i64;
                while index < count_value {
                    match self.execute_statements(body)? {
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                        _ => {}
                    }
                    index += 1;
                }
                Ok(Flow::Normal)
            }
            StatementKind::Forever { body } => {
                if !self.forever_warning_suppressed
                    && !statements_contain_break(body)
                    && self.warned_forever.insert((line, column))
                {
                    let message = "forever() has no break; it will run until the process is stopped. Add break; or call suppressForeverWarning() in fn setup(){}.";
                    eprintln!(
                        "Warning: line {line}, column {column} [{}]: {message}",
                        display_code("foreverMissingBreak")
                    );
                }
                loop {
                    match self.execute_statements(body)? {
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                        _ => {}
                    }
                }
                Ok(Flow::Normal)
            }
            StatementKind::Switch { value, cases } => {
                let subject = self.evaluate(value)?;
                let mut default_body: Option<&[Statement]> = None;
                for case in cases {
                    let Some(pattern) = &case.pattern else {
                        default_body = Some(&case.body);
                        continue;
                    };
                    let mut bindings = Vec::new();
                    if !self.match_pattern(pattern, &subject, &mut bindings)? {
                        continue;
                    }
                    let saved: Vec<(String, Option<Variable>)> = bindings
                        .iter()
                        .map(|(name, _)| {
                            (
                                name.clone(),
                                self.frames
                                    .last()
                                    .and_then(|frame| frame.get(name))
                                    .cloned(),
                            )
                        })
                        .collect();
                    for (name, binding) in bindings {
                        self.frames.last_mut().expect("frame").insert(
                            name,
                            Variable {
                                type_name: "any".to_string(),
                                value: binding,
                                constant: false,
                                alias_of: None,
                                borrow_mutable: false,
                                borrowers: HashSet::new(),
                                moved: false,
                            },
                        );
                    }
                    let result = self.execute_statements(&case.body);
                    for (name, previous) in saved {
                        match previous {
                            Some(variable) => {
                                self.frames
                                    .last_mut()
                                    .expect("frame")
                                    .insert(name, variable);
                            }
                            None => {
                                self.frames.last_mut().expect("frame").remove(&name);
                            }
                        }
                    }
                    return result;
                }
                if let Some(body) = default_body {
                    return self.execute_statements(body);
                }
                Ok(Flow::Normal)
            }
            StatementKind::Try {
                body,
                catches,
                finally,
            } => {
                let mut pending_flow: Option<Flow> = None;
                let mut pending_error: Option<Diagnostic> = None;
                match self.execute_statements(body) {
                    Ok(flow) => {
                        if !matches!(flow, Flow::Normal) {
                            pending_flow = Some(flow);
                        }
                    }
                    Err(error) => {
                        let handler = catches.iter().find(|clause| match &clause.selector {
                            CatchSelector::All | CatchSelector::Bind(_) => true,
                            CatchSelector::Code(code) => *code == error.code(),
                        });
                        if let Some(clause) = handler {
                            let previous_info = std::mem::take(&mut self.active_exception_info);
                            let previous_code = std::mem::take(&mut self.active_exception_code);
                            self.active_exception_info = format!(
                                "Traceback (most recent call last):\n  File \"<program>\", line {}, column {}\n{}",
                                error.line, error.column, error.message
                            );
                            self.active_exception_code = error.code();
                            let mut outcome = Ok(Flow::Normal);
                            if let CatchSelector::Bind(name) = &clause.selector {
                                if let Err(bind_error) = self.bind_catch_variable(
                                    name,
                                    &error.message,
                                    clause.line,
                                    clause.column,
                                ) {
                                    outcome = Err(bind_error);
                                }
                            }
                            if outcome.is_ok() {
                                outcome = self.execute_statements(&clause.body);
                            }
                            self.active_exception_info = previous_info;
                            self.active_exception_code = previous_code;
                            match outcome {
                                Ok(flow) => {
                                    if !matches!(flow, Flow::Normal) {
                                        pending_flow = Some(flow);
                                    }
                                }
                                Err(new_error) => pending_error = Some(new_error),
                            }
                        } else {
                            pending_error = Some(error);
                        }
                    }
                }
                if let Some(finally_body) = finally {
                    match self.execute_statements(finally_body) {
                        Ok(flow) => {
                            if !matches!(flow, Flow::Normal) {
                                pending_flow = Some(flow);
                                pending_error = None;
                            }
                        }
                        Err(error) => {
                            pending_error = Some(error);
                            pending_flow = None;
                        }
                    }
                }
                if let Some(error) = pending_error {
                    return Err(error);
                }
                Ok(pending_flow.unwrap_or(Flow::Normal))
            }
            StatementKind::NestedFunction(_) => Ok(Flow::Normal),
            StatementKind::SuperConstructor { parent, arguments } => {
                let receiver = self.get("this", line, column)?;
                if !matches!(receiver, Value::Struct(_)) {
                    return Err(Diagnostic::new(
                        "super(...) requires a class instance in 'this'",
                        line,
                        column,
                    ));
                }
                let mut values = Vec::with_capacity(arguments.len());
                for argument in arguments {
                    values.push(self.evaluate(argument)?);
                }
                if let Some(constructor) = self.find_class_method(parent, "init") {
                    self.invoke_method(&constructor, receiver, values, Vec::new(), line, column)?;
                } else if !values.is_empty() {
                    return Err(Diagnostic::new(
                        format!(
                            "parent class '{parent}' has no init() constructor but arguments were given"
                        ),
                        line,
                        column,
                    ));
                }
                Ok(Flow::Normal)
            }
            StatementKind::Import { path, alias, all } => {
                self.import_module(path, alias.as_deref(), *all, line, column)?;
                Ok(Flow::Normal)
            }
            StatementKind::Break => Ok(Flow::Break),
            StatementKind::Continue => Ok(Flow::Continue),
            StatementKind::Return(value) => {
                let value = match value {
                    Some(expression) => self.evaluate(expression)?,
                    None => Value::None,
                };
                Ok(Flow::Return(value))
            }
        }
    }

    fn evaluate(&mut self, expression: &Expression) -> Result<Value, Diagnostic> {
        match expression {
            Expression::None => Ok(Value::None),
            Expression::Await { expression, .. } => {
                let value = self.evaluate(expression)?;
                if let Value::Int(handle) = value {
                    if crate::tasks::is_task(handle, crate::tasks::TaskKind::Async) {
                        let (_, result) = self.execute_task(handle);
                        return Ok(result.unwrap_or(Value::None));
                    }
                }
                Ok(value)
            }
            Expression::Bool(value) => Ok(Value::Bool(*value)),
            Expression::Int(value) => Ok(Value::Int(*value)),
            Expression::UInt64(value) => Ok(Value::UInt64(*value)),
            Expression::Float(value) => Ok(Value::Float(*value)),
            Expression::Str(value) => Ok(Value::Str(value.clone())),
            Expression::Char(value) => Ok(Value::Char(value.clone())),
            Expression::List(elements) => {
                let mut values = Vec::with_capacity(elements.len());
                for element in elements {
                    values.push(self.evaluate(element)?);
                }
                Ok(Value::List(std::rc::Rc::new(values)))
            }
            Expression::Tuple(elements) => {
                let mut values = Vec::with_capacity(elements.len());
                for element in elements {
                    values.push(self.evaluate(element)?);
                }
                Ok(Value::Tuple(std::rc::Rc::new(values)))
            }
            Expression::Vargroup(fields) => {
                let mut values = Vec::with_capacity(fields.len());
                for field in fields {
                    let value = self.evaluate(&field.value)?;
                    let value = self.convert_with_type_bindings(
                        value,
                        &field.type_name,
                        field.line,
                        field.column,
                    )?;
                    values.push((
                        field.name.clone(),
                        crate::value::VargroupFieldValue {
                            type_name: field.type_name.clone(),
                            value,
                            constant: field.constant,
                        },
                    ));
                }
                Ok(Value::Vargroup(std::rc::Rc::new(std::cell::RefCell::new(
                    values,
                ))))
            }
            Expression::EnumVariant {
                enum_name,
                variant_name,
                arguments,
                line,
                column,
            } => {
                let mut values = Vec::with_capacity(arguments.len());
                for argument in arguments {
                    values.push(self.evaluate(argument)?);
                }
                self.construct_enum(enum_name, variant_name, values, *line, *column)
            }
            Expression::New {
                type_name,
                arguments,
                line,
                column,
            } => {
                let mut values = Vec::with_capacity(arguments.len());
                for argument in arguments {
                    values.push(self.evaluate(argument)?);
                }
                self.construct_struct(type_name, values, *line, *column)
            }
            Expression::Interp { parts, .. } => {
                let mut output = String::new();
                for part in parts {
                    match part {
                        crate::ast::InterpPart::Literal(text) => output.push_str(text),
                        crate::ast::InterpPart::Expression(expression) => {
                            output.push_str(&value_to_string(&self.evaluate(expression)?));
                        }
                    }
                }
                Ok(Value::Str(output))
            }
            Expression::Coerce {
                expression,
                type_name,
                line,
                column,
            } => {
                let value = self.evaluate(expression)?;
                self.convert_with_type_bindings(value, type_name, *line, *column)
            }
            Expression::Variable { name, line, column } => match self.get(name, *line, *column) {
                Ok(value) => Ok(value),
                Err(error) => {
                    if let Some(function) = self.resolve_function(name) {
                        Ok(self.make_function_value(function))
                    } else if crate::builtins::is_builtin_name(name) {
                        // A builtin is a call target, not a value: name it
                        // precisely instead of reporting an unknown variable.
                        Err(Diagnostic::new(
                            format!("builtin '{name}' cannot be used as a value"),
                            *line,
                            *column,
                        ))
                    } else {
                        Err(error)
                    }
                }
            },
            Expression::ExistsExpr { target, .. } => {
                match self.evaluate(target) {
                    Ok(_) => Ok(Value::Bool(true)),
                    Err(e) => {
                        let msg = e.message.clone();
                        if msg.contains("has no field") || msg.contains("out of bounds") || msg.contains("unknown variable") || msg.contains("does not exist") || msg.contains("undefined") {
                            Ok(Value::Bool(false))
                        } else {
                            Err(e)
                        }
                    }
                }
            }
            Expression::Exists { type_name, name, line, column } => {
                // Resolve aliases like get() does, but treat moved bindings as existing.
                let mut current = name.as_str();
                let mut seen = std::collections::HashSet::new();
                let mut found = false;
                let mut moved = false;
                loop {
                    if !seen.insert(current.to_string()) {
                        break;
                    }
                    let variable = self.frames.iter().rev().find_map(|frame| frame.get(current));
                    let Some(variable) = variable else {
                        break;
                    };
                    if let Some(source) = &variable.alias_of {
                        current = source.as_str();
                    } else {
                        found = true;
                        moved = variable.moved;
                        break;
                    }
                }
                if !found {
                    return Ok(Value::Bool(false));
                }
                if type_name.is_empty() || type_name == "any" {
                    return Ok(Value::Bool(true));
                }
                if moved {
                    return Err(Diagnostic::new(
                        format!("Cannot read moved variable '{current}'; reinitialize it before using it again"),
                        *line,
                        *column,
                    ));
                }
                let value = self.get(name, *line, *column)?;
                let matches = match type_name.as_str() {
                    "int" | "int8" | "int16" | "int32" | "int64" | "uint8" | "uint16" | "uint32" | "uint64" => matches!(value, Value::Int(_) | Value::UInt64(_)),
                    "float" | "float32" | "float64" => matches!(value, Value::Float(_)),
                    "num" => matches!(value, Value::Int(_) | Value::UInt64(_) | Value::Float(_)),
                    "str" => matches!(value, Value::Str(_)),
                    "bool" | "numBool" | "bit" => matches!(value, Value::Bool(_)),
                    "char" => matches!(value, Value::Char(_)),
                    "byte" => matches!(value, Value::Int(_) | Value::UInt64(_)),
                    "list" => matches!(value, Value::List(_)),
                    "tuple" => matches!(value, Value::Tuple(_)),
                    "function" | "functionAddress" => matches!(value, Value::Function(_)),
                    "codeblock" => matches!(value, Value::Codeblock(_)),
                    "bytes" => matches!(value, Value::Bytes(_)),
                    "none" => matches!(value, Value::None),
                    "object" => matches!(value, Value::Object(_)),
                    "sentinel" => matches!(value, Value::Sentinel(_)),
                    _ => {
                        let tn = value.type_name();
                        tn == type_name.as_str() || value.type_name_owned() == *type_name
                    }
                };
                Ok(Value::Bool(matches))
            },
            Expression::Unary {
                operation,
                operand,
                line,
                column,
            } => {
                self.warn_deprecated_operator(operation, *line, *column);
                let value = self.evaluate(operand)?;
                apply_unary(operation, value, *line, *column)
            }
            Expression::Binary {
                operation,
                left,
                right,
                line,
                column,
            } => {
                let left_value = self.evaluate(left)?;
                if operation == "and" || operation == "&&" {
                    if !left_value.is_truthy() {
                        return Ok(Value::Bool(false));
                    }
                    return Ok(Value::Bool(self.evaluate(right)?.is_truthy()));
                }
                if operation == "or" || operation == "||" {
                    if left_value.is_truthy() {
                        return Ok(Value::Bool(true));
                    }
                    return Ok(Value::Bool(self.evaluate(right)?.is_truthy()));
                }
                let right_value = self.evaluate(right)?;
                self.warn_deprecated_operator(operation, *line, *column);
                apply_binary(operation, left_value, right_value, *line, *column)
            }
            Expression::Call {
                name,
                arguments,
                line,
                column,
            } => {
                if let Some(value) = self.call_ownership_builtin(name, arguments, *line, *column)? {
                    return Ok(value);
                }
                let mut values = Vec::with_capacity(arguments.len());
                for argument in arguments {
                    values.push(self.evaluate(argument)?);
                }
                self.call(name, values, *line, *column)
            }
            Expression::Dot {
                object,
                field,
                line,
                column,
            } => {
                if let Expression::Variable { name, .. } = object.as_ref() {
                    if self.program.enums.contains_key(name)
                        && !self
                            .frames
                            .iter()
                            .rev()
                            .any(|frame| frame.contains_key(name))
                    {
                        return self.construct_enum(name, field, Vec::new(), *line, *column);
                    }
                }
                let value = self.evaluate(object)?;
                if let Value::Module(namespace) = &value {
                    let namespace_name = namespace.as_ref();
                    if namespace_name == "global" {
                        // `global.name` resolves module namespaces, then globals.
                        if self.modules.contains_key(field) {
                            return Ok(Value::Module(std::rc::Rc::from(field.as_str())));
                        }
                        if let Some(variable) =
                            self.frames.first().and_then(|frame| frame.get(field))
                        {
                            return Ok(variable.value.clone());
                        }
                        return Err(Diagnostic::new(
                            format!("unknown variable '{field}'"),
                            *line,
                            *column,
                        ));
                    }
                    if let Some(module) = self.modules.get(namespace_name) {
                        for frame in module.frames.iter().rev() {
                            if let Some(variable) = frame.get(field) {
                                return Ok(variable.value.clone());
                            }
                        }
                    }
                    // Allow dotted access into a module namespace object exposed as
                    // a field (e.g. global.nativeMath.maxInt where nativeMath is
                    // itself a module namespace).
                    if self.modules.contains_key(field) {
                        return Ok(Value::Module(std::rc::Rc::from(field.as_str())));
                    }
                    return Err(Diagnostic::new(
                        format!("module '{namespace_name}' has no field '{field}'"),
                        *line,
                        *column,
                    ));
                }
                if let Value::Vargroup(fields) = &value {
                    let fields = fields.borrow();
                    if let Some((_, field_value)) = fields.iter().find(|(name, _)| name == field) {
                        return Ok(field_value.value.clone());
                    }
                    return Err(Diagnostic::new(
                        format!("vargroup has no field '{field}'"),
                        *line,
                        *column,
                    ));
                }
                if matches!(value, Value::None) {
                    return Err(Diagnostic::new(
                        "cannot access field of none",
                        *line,
                        *column,
                    ));
                }
                if let Value::Struct(record) = &value {
                    let fields = record.fields.borrow();
                    if let Some((_, field)) = fields.iter().find(|(name, _)| name == field) {
                        return Ok(field.value.clone());
                    }
                    return Err(Diagnostic::new(
                        format!("Struct '{}' has no field '{field}'", record.type_name),
                        *line,
                        *column,
                    ));
                }
                if let Value::Enum(enum_value) = &value {
                    if let Some((_, field_value)) =
                        enum_value.fields.iter().find(|(name, _)| name == field)
                    {
                        return Ok(field_value.clone());
                    }
                    return Err(Diagnostic::new(
                        format!(
                            "Enum variant '{}.{}' has no payload '{field}'",
                            enum_value.enum_name, enum_value.variant_name
                        ),
                        *line,
                        *column,
                    ));
                }
                Err(Diagnostic::new(
                    format!(
                        "value of type '{}' has no field '{}'",
                        value.type_name(),
                        field
                    ),
                    *line,
                    *column,
                ))
            }
        }
    }

    fn get(&self, name: &str, line: i32, column: i32) -> Result<Value, Diagnostic> {
        if name == "global" {
            return Ok(Value::Module(std::rc::Rc::from("global")));
        }
        let mut current = name;
        let mut seen = HashSet::new();
        loop {
            if !seen.insert(current) {
                return Err(Diagnostic::new(
                    format!("cyclic shared variable alias involving '{name}'"),
                    line,
                    column,
                ));
            }
            let variable = self
                .frames
                .iter()
                .rev()
                .find_map(|frame| frame.get(current));
            let Some(variable) = variable else {
                if self.modules.contains_key(current) {
                    return Ok(Value::Module(std::rc::Rc::from(current)));
                }
                return Err(Diagnostic::new(
                    format!("unknown variable '{name}'"),
                    line,
                    column,
                ));
            };
            if let Some(source) = &variable.alias_of {
                current = source;
            } else {
                if variable.moved {
                    return Err(Diagnostic::new(
                        format!(
                            "Cannot read moved variable '{current}'; reinitialize it before using it again"
                        ),
                        line,
                        column,
                    ));
                }
                return Ok(variable.value.clone());
            }
        }
    }

    fn find_variable(&self, name: &str) -> Option<&Variable> {
        self.frames.iter().rev().find_map(|frame| frame.get(name))
    }

    fn find_variable_mut(&mut self, name: &str) -> Option<&mut Variable> {
        self.frames
            .iter_mut()
            .rev()
            .find_map(|frame| frame.get_mut(name))
    }

    fn canonical_variable_name(&self, name: &str) -> Option<String> {
        let mut current = name.to_string();
        let mut seen = HashSet::new();
        loop {
            if !seen.insert(current.clone()) {
                return None;
            }
            let variable = self.find_variable(&current)?;
            if let Some(source) = &variable.alias_of {
                current = source.clone();
            } else {
                return Some(current);
            }
        }
    }

    fn ownership_error(&self, name: &str, operation: &str) -> Option<String> {
        let variable = self.find_variable(name)?;
        if variable.alias_of.is_some() {
            if matches!(operation, "transfer into" | "borrow into") {
                return Some(format!(
                    "Cannot {operation} borrowed variable '{name}'; end its borrow first"
                ));
            }
            if operation == "move" {
                return Some(format!(
                    "Cannot move '{name}' while it is being borrowed; end all active borrows first"
                ));
            }
            if operation == "write to" && !variable.borrow_mutable {
                return Some(format!(
                    "Cannot write to borrowed variable '{name}'; the borrow is read-only"
                ));
            }
            return None;
        }
        if variable.moved && operation != "write to" {
            let action = if operation == "move" {
                "move from"
            } else {
                operation
            };
            return Some(format!(
                "Cannot {action} moved variable '{name}'; reinitialize it before using it again"
            ));
        }
        if matches!(operation, "write to" | "move") && !variable.borrowers.is_empty() {
            let blocked = operation == "move"
                || variable.borrowers.iter().any(|borrower| {
                    self.find_variable(borrower)
                        .is_none_or(|entry| !entry.borrow_mutable)
                });
            if blocked {
                return Some(format!(
                    "Cannot {operation} '{name}' while it is being borrowed; end all active borrows first"
                ));
            }
        }
        None
    }

    fn call_ownership_builtin(
        &mut self,
        name: &str,
        arguments: &[Expression],
        line: i32,
        column: i32,
    ) -> Result<Option<Value>, Diagnostic> {
        let name = name.strip_prefix("global.").unwrap_or(name);
        let known = matches!(
            name,
            "varTransfer"
                | "varTransferMutate"
                | "varBorrow"
                | "varBorrowMutate"
                | "varSwapAll"
                | "varSwapVal"
                | "varEndBorrow"
                | "unshare"
                | "borrowing"
                | "beingBorrowed"
        );
        if !known {
            return Ok(None);
        }
        let unary = matches!(
            name,
            "varEndBorrow" | "unshare" | "borrowing" | "beingBorrowed"
        );
        let expected = if unary { 1 } else { 2 };
        if arguments.len() != expected {
            return Err(Diagnostic::new(
                format!("{name}() expects exactly {expected} variable name(s)"),
                line,
                column,
            ));
        }
        let names = arguments
            .iter()
            .enumerate()
            .map(|(index, argument)| match argument {
                Expression::Variable { name, .. } => Ok(name.as_str()),
                _ => Err(Diagnostic::new(
                    format!("{name}() argument {index} must be a variable name"),
                    line,
                    column,
                )),
            })
            .collect::<Result<Vec<_>, _>>()?;
        if name == "borrowing" {
            return Ok(Some(Value::Bool(
                self.find_variable(names[0])
                    .is_some_and(|variable| variable.alias_of.is_some()),
            )));
        }
        if name == "beingBorrowed" {
            let canonical = self.canonical_variable_name(names[0]);
            return Ok(Some(Value::Bool(
                canonical
                    .as_deref()
                    .and_then(|canonical| self.find_variable(canonical))
                    .is_some_and(|variable| !variable.borrowers.is_empty()),
            )));
        }
        if matches!(name, "unshare" | "varEndBorrow") {
            let borrower = names[0];
            let Some(alias) = self.find_variable(borrower).cloned() else {
                let message = if name == "unshare" {
                    "unshare() expects a defined variable".to_string()
                } else {
                    "varEndBorrow() expects a defined variable".to_string()
                };
                return Err(Diagnostic::new(message, line, column));
            };
            let Some(source_name) = alias.alias_of.as_deref() else {
                return Err(Diagnostic::new(
                    format!("'{borrower}' is not an active borrow; {name}() expects a borrowing variable"),
                    line,
                    column,
                ));
            };
            let Some(canonical) = self.canonical_variable_name(source_name) else {
                return Err(Diagnostic::new(
                    format!("borrowed source '{source_name}' is no longer available"),
                    line,
                    column,
                ));
            };
            let copied = self.get(&canonical, line, column)?;
            if let Some(source) = self.find_variable_mut(&canonical) {
                source.borrowers.remove(borrower);
            }
            let destination = self
                .find_variable_mut(borrower)
                .expect("borrowed variable remains in scope");
            destination.alias_of = None;
            destination.borrow_mutable = false;
            destination.value = copied;
            destination.moved = false;
            return Ok(Some(Value::None));
        }

        let source = names[0];
        let destination = names[1];
        let canonical = self.canonical_variable_name(source);
        if canonical.is_none() {
            let message = match name {
                "varTransfer" | "varBorrow" => "source variable is not defined",
                "varTransferMutate" => "Cannot transfer from an undefined source variable",
                "varBorrowMutate" => "Cannot mutably borrow an undefined source variable",
                _ => "first variable is not defined",
            };
            return Err(Diagnostic::new(message, line, column));
        }
        let canonical = canonical.expect("checked above");
        let Some(mut target) = self.find_variable(destination).cloned() else {
            let message = match name {
                "varTransfer" | "varBorrow" => "destination variable is not defined",
                "varTransferMutate" => "Cannot transfer into an undefined destination variable",
                "varBorrowMutate" => "Cannot mutably borrow into an undefined destination variable",
                _ => "second variable is not defined",
            };
            return Err(Diagnostic::new(message, line, column));
        };
        if matches!(name, "varTransfer" | "varTransferMutate") && canonical == destination {
            return Err(Diagnostic::new(
                "a variable cannot be transferred to itself",
                line,
                column,
            ));
        }
        if matches!(name, "varBorrow" | "varBorrowMutate") && canonical == destination {
            return Err(Diagnostic::new(
                "a variable cannot borrow from itself",
                line,
                column,
            ));
        }
        if matches!(name, "varSwapAll" | "varSwapVal") && source == destination {
            return Err(Diagnostic::new(
                "a variable cannot be swapped with itself",
                line,
                column,
            ));
        }
        let origin_name = if matches!(name, "varSwapAll" | "varSwapVal") {
            source
        } else {
            &canonical
        };
        let Some(mut origin) = self.find_variable(origin_name).cloned() else {
            return Err(Diagnostic::new(
                "source variable is not defined",
                line,
                column,
            ));
        };

        match name {
            "varTransfer" | "varTransferMutate" => {
                if target.alias_of.is_some() && name == "varTransfer" {
                    return Err(Diagnostic::new(
                        format!("Cannot transfer into shared variable '{destination}'; use an independent destination"),
                        line,
                        column,
                    ));
                }
                if let Some(error) = self.ownership_error(source, "move") {
                    return Err(Diagnostic::new(error, line, column));
                }
                if origin.constant {
                    return Err(Diagnostic::new(
                        format!("Cannot transfer constant '{source}'"),
                        line,
                        column,
                    ));
                }
                if target.constant {
                    return Err(Diagnostic::new(
                        format!("Cannot transfer into constant '{destination}'"),
                        line,
                        column,
                    ));
                }
                if name == "varTransferMutate"
                    && !matches!(target.type_name.as_str(), "any" | "num")
                    && self
                        .convert_with_type_bindings(
                            origin.value.clone(),
                            &target.type_name,
                            line,
                            column,
                        )
                        .is_err()
                {
                    return Err(Diagnostic::new(
                        format!(
                            "Type mismatch: '{destination}' is declared as '{}' and cannot mutate to '{}' ",
                            target.type_name,
                            origin.value.type_name()
                        )
                        .trim_end()
                        .to_string(),
                        line,
                        column,
                    ));
                }
                let value = ownership_copy(&origin.value);
                target.value =
                    self.convert_with_type_bindings(value, &target.type_name, line, column)?;
                target.moved = false;
                origin.moved = true;
                self.find_variable_mut(destination)
                    .expect("destination remains in scope")
                    .value = target.value;
                self.find_variable_mut(destination)
                    .expect("destination remains in scope")
                    .moved = false;
                self.find_variable_mut(&canonical)
                    .expect("source remains in scope")
                    .moved = true;
            }
            "varBorrow" | "varBorrowMutate" => {
                if let Some(error) = self.ownership_error(source, "borrow from") {
                    return Err(Diagnostic::new(error, line, column));
                }
                if name == "varBorrow" && target.alias_of.is_some() {
                    return Err(Diagnostic::new(
                        format!("Cannot borrow into shared variable '{destination}'; end or detach that alias first"),
                        line,
                        column,
                    ));
                }
                if name == "varBorrowMutate" && target.alias_of.is_some() {
                    return Err(Diagnostic::new(
                        format!("Variable '{destination}' is already borrowing"),
                        line,
                        column,
                    ));
                }
                if name == "varBorrowMutate" && !origin.borrowers.is_empty() {
                    return Err(Diagnostic::new(
                        format!("Cannot mutably borrow '{source}' while it has active borrows; end all active borrows first"),
                        line,
                        column,
                    ));
                }
                if target.constant {
                    return Err(Diagnostic::new(
                        format!("Cannot borrow into constant '{destination}'"),
                        line,
                        column,
                    ));
                }
                if self
                    .convert_with_type_bindings(
                        origin.value.clone(),
                        &target.type_name,
                        line,
                        column,
                    )
                    .is_err()
                {
                    return Err(Diagnostic::new(
                        format!(
                            "Type mismatch: '{destination}' is declared as '{}' but got a '{}' value",
                            target.type_name,
                            origin.value.type_name()
                        ),
                        line,
                        column,
                    ));
                }
                let target_variable = self
                    .find_variable_mut(destination)
                    .expect("destination remains in scope");
                target_variable.alias_of = Some(canonical.clone());
                target_variable.borrow_mutable = name == "varBorrowMutate";
                target_variable.moved = false;
                self.find_variable_mut(&canonical)
                    .expect("source remains in scope")
                    .borrowers
                    .insert(destination.to_string());
            }
            "varSwapAll" | "varSwapVal" => {
                for (variable_name, variable, label) in
                    [(source, &origin, "first"), (destination, &target, "second")]
                {
                    if variable.alias_of.is_some() {
                        return Err(Diagnostic::new(
                            format!("Cannot swap {label} shared variable '{variable_name}'; use independent variables"),
                            line,
                            column,
                        ));
                    }
                    if variable.constant {
                        return Err(Diagnostic::new(
                            format!("Cannot swap {label} constant '{variable_name}'"),
                            line,
                            column,
                        ));
                    }
                    if variable.moved {
                        return Err(Diagnostic::new(
                            format!("Cannot swap {label} moved variable '{variable_name}'; reinitialize it before swapping"),
                            line,
                            column,
                        ));
                    }
                    if !variable.borrowers.is_empty() {
                        return Err(Diagnostic::new(
                            format!("Cannot swap {label} variable '{variable_name}' while it is being borrowed; end all active borrows first"),
                            line,
                            column,
                        ));
                    }
                }
                if name == "varSwapVal" {
                    let new_origin = self.convert_with_type_bindings(
                        target.value.clone(),
                        &origin.type_name,
                        line,
                        column,
                    )?;
                    let new_target = self.convert_with_type_bindings(
                        origin.value.clone(),
                        &target.type_name,
                        line,
                        column,
                    )?;
                    self.find_variable_mut(source)
                        .expect("first variable remains in scope")
                        .value = new_origin;
                    self.find_variable_mut(destination)
                        .expect("second variable remains in scope")
                        .value = new_target;
                } else {
                    let first = self
                        .find_variable_mut(source)
                        .expect("first variable remains in scope");
                    first.value = target.value.clone();
                    first.type_name = target.type_name.clone();
                    let second = self
                        .find_variable_mut(destination)
                        .expect("second variable remains in scope");
                    second.value = origin.value;
                    second.type_name = origin.type_name;
                }
            }
            _ => {}
        }
        Ok(Some(Value::None))
    }

    fn evaluate_call_with_codeblocks(
        &mut self,
        call: &Expression,
        codeblocks: &[CodeblockArgument],
    ) -> Result<Value, Diagnostic> {
        let Expression::Call {
            name,
            arguments,
            line,
            column,
        } = call
        else {
            return Err(Diagnostic::new("expected a function call", 0, 0));
        };
        let mut values = Vec::with_capacity(arguments.len());
        for argument in arguments {
            values.push(self.evaluate(argument)?);
        }
        let mut blocks = Vec::with_capacity(codeblocks.len());
        for codeblock in codeblocks {
            if let Some(name) = &codeblock.name {
                match self.get(name, *line, *column)? {
                    value @ Value::Codeblock(_) => blocks.push(value),
                    value => {
                        return Err(Diagnostic::new(
                            format!("'{name}' is not a codeblock (got {})", value.type_name()),
                            *line,
                            *column,
                        ))
                    }
                }
            } else {
                blocks.push(Value::Codeblock(std::rc::Rc::new(codeblock.body.clone())));
            }
        }
        self.call_with_codeblocks(name, values, blocks, *line, *column)
    }

    fn warn_deprecated_operator(&mut self, operation: &str, line: i32, column: i32) {
        if self.deprecation_warning_suppressed || !self.warned_operators.insert((line, column)) {
            return;
        }
        let replacement = match operation {
            "==" => "is",
            "!=" | "not is" => "isnt",
            "&&" => "and",
            "||" => "or",
            "!&&" => "nand",
            "!||" => "nor",
            "&" => "bitand",
            "|" => "bitor",
            "^" => "bitxor",
            "!&" => "bitnand",
            "!|" => "bitnor",
            "!^" => "bitxnor",
            "<<" => "bitleft",
            ">>" => "bitright",
            "!!" => "not",
            "~" => "bitnot",
            _ => return,
        };
        let message = format!("operator '{operation}' is deprecated; use '{replacement}' instead.");
        eprintln!(
            "Warning: line {line}, column {column} [{}]: {message}",
            display_code("deprecatedOperator")
        );
    }

    fn assign(
        &mut self,
        name: &str,
        value: Value,
        line: i32,
        column: i32,
    ) -> Result<(), Diagnostic> {
        let mut current = name.to_string();
        let mut seen = HashSet::new();
        loop {
            if !seen.insert(current.clone()) {
                return Err(Diagnostic::new(
                    format!("cyclic shared variable alias involving '{name}'"),
                    line,
                    column,
                ));
            }
            if let Some(error) = self.ownership_error(&current, "write to") {
                return Err(Diagnostic::new(error, line, column));
            }
            let Some((alias, type_name, constant)) = self.find_variable(&current).map(|variable| {
                (
                    variable.alias_of.clone(),
                    variable.type_name.clone(),
                    variable.constant,
                )
            }) else {
                return Err(Diagnostic::new(
                    format!("unknown variable '{name}'"),
                    line,
                    column,
                ));
            };
            if let Some(source) = alias {
                current = source;
                continue;
            }
            if constant {
                return Err(Diagnostic::new(
                    format!("variable '{name}' is constant and cannot be reassigned"),
                    line,
                    column,
                ));
            }
            let converted = self.convert_with_type_bindings(value, &type_name, line, column)?;
            let variable = self
                .find_variable_mut(&current)
                .expect("located variable remains in scope");
            variable.value = converted;
            variable.moved = false;
            return Ok(());
        }
    }

    fn call(
        &mut self,
        name: &str,
        arguments: Vec<Value>,
        line: i32,
        column: i32,
    ) -> Result<Value, Diagnostic> {
        self.call_with_codeblocks(name, arguments, Vec::new(), line, column)
    }

    fn call_with_codeblocks(
        &mut self,
        name: &str,
        arguments: Vec<Value>,
        codeblocks: Vec<Value>,
        line: i32,
        column: i32,
    ) -> Result<Value, Diagnostic> {
        if let Some((enum_name, variant_name)) = name.split_once('.') {
            if !variant_name.contains('.') && self.program.enums.contains_key(enum_name) {
                return self.construct_enum(enum_name, variant_name, arguments, line, column);
            }
            if !variant_name.contains('.') && !name.starts_with("global.") {
                let receiver = self
                    .frames
                    .iter()
                    .rev()
                    .find_map(|frame| frame.get(enum_name))
                    .map(|variable| variable.value.clone());
                if let Some(Value::Struct(receiver)) = receiver {
                    let method = self
                        .find_template_method(&receiver.type_name, variant_name)
                        .or_else(|| self.find_class_method(&receiver.type_name, variant_name))
                        .or_else(|| self.find_struct_method(&receiver.type_name, variant_name));
                    if let Some(method) = method {
                        return self.invoke_method(
                            &method,
                            Value::Struct(receiver),
                            arguments,
                            codeblocks,
                            line,
                            column,
                        );
                    }
                }
            }
        }
        if !name.contains('.') {
            if let Some(Value::Function(function)) = self
                .frames
                .iter()
                .rev()
                .find_map(|frame| frame.get(name))
                .map(|variable| variable.value.clone())
            {
                return self.invoke_function_value(&function, arguments, codeblocks, line, column);
            }
            if let Some(Value::Codeblock(body)) = self
                .frames
                .iter()
                .rev()
                .find_map(|frame| frame.get(name))
                .map(|variable| variable.value.clone())
            {
                if !arguments.is_empty() || !codeblocks.is_empty() {
                    return Err(Diagnostic::new(
                        format!("codeblock '{name}' does not accept arguments or codeblocks"),
                        line,
                        column,
                    ));
                }
                return match self.execute_statements(&body)? {
                    Flow::Return(value) => Ok(value),
                    Flow::Normal | Flow::Break | Flow::Continue => Ok(Value::None),
                };
            }
        }
        let is_global = name.starts_with("global.");
        let is_local = name.starts_with("local.");
        // `async.run()` invokes a nested `async run(){}` declaration.
        let is_async_qualified = name.starts_with("async.");
        let function_name = name
            .strip_prefix("global.")
            .or_else(|| name.strip_prefix("local."))
            .or_else(|| name.strip_prefix("async."))
            .unwrap_or(name);

        // Without `global.`, prefer builtins for bare builtin names so module
        // wrappers can still call the underlying builtin (self-call case).
        if !is_global && crate::builtins::is_builtin_name(function_name) {
            return self.call_builtin(function_name, arguments, line, column);
        }
        // A module's own functions shadow the entry program's functions.
        if !is_global && self.current_module.is_some() {
            if let Some(function) = self.current_module_functions.get(function_name).cloned() {
                return self.invoke_with_codeblocks(&function, arguments, codeblocks, line, column);
            }
        }
        if !is_global || is_local || is_async_qualified {
            if let Some(parent) = self.current_function.clone() {
                let qualified = format!("{parent}.{function_name}");
                if let Some(function) = self.program.functions.get(&qualified).cloned() {
                    return self
                        .invoke_with_codeblocks(&function, arguments, codeblocks, line, column);
                }
            }
            if let Some(function) = self.program.functions.get(function_name).cloned() {
                return self.invoke_with_codeblocks(&function, arguments, codeblocks, line, column);
            }
        }
        let target = self
            .module_functions
            .get(function_name)
            .cloned()
            .or_else(|| self.wildcard_functions.get(function_name).cloned());
        if let Some((namespace, function)) = target {
            return self.invoke_module_function(
                &namespace, &function, arguments, codeblocks, line, column,
            );
        }
        if let Some((address, signature)) = self.native_functions.get(function_name).cloned() {
            return self.call_native_function(address, &signature, arguments, line, column);
        }
        if let Some((address, signature)) = self.native_functions.get(name).cloned() {
            return self.call_native_function(address, &signature, arguments, line, column);
        }
        let last = function_name.rsplit('.').next().unwrap_or(function_name);
        if let Some(function) = self.program.functions.get(last).cloned() {
            return self.invoke_with_codeblocks(&function, arguments, codeblocks, line, column);
        }
        // Distinguish a missing method on a value (`x.foo()`), a missing
        // function on a known module/function namespace (`math.foo()`), and a
        // completely unknown receiver (`foo.bar()`), matching C++.
        if !is_global && !is_local && !is_async_qualified {
            if let Some((receiver, method)) = name.rsplit_once('.') {
                if !receiver.is_empty() && !receiver.contains('.') {
                    if let Some(variable) = self
                        .frames
                        .iter()
                        .rev()
                        .find_map(|frame| frame.get(receiver))
                    {
                        let value = &variable.value;
                        return match value {
                            Value::None => {
                                Err(Diagnostic::new("cannot access field of none", line, column))
                            }
                            Value::Vargroup(_) => Err(Diagnostic::new(
                                format!("vargroup has no field '{method}'"),
                                line,
                                column,
                            )),
                            Value::Struct(record) => Err(Diagnostic::new(
                                format!("Struct '{}' has no field '{method}'", record.type_name),
                                line,
                                column,
                            )),
                            other => Err(Diagnostic::new(
                                format!(
                                    "value of type '{}' has no method '{method}'",
                                    other.type_name()
                                ),
                                line,
                                column,
                            )),
                        };
                    }
                    let known_namespace = self.modules.contains_key(receiver)
                        || self.program.functions.contains_key(receiver)
                        || self.native_functions.contains_key(receiver);
                    if !known_namespace {
                        return Err(Diagnostic::new(
                            format!("unknown variable '{receiver}'"),
                            line,
                            column,
                        ));
                    }
                }
            }
        }
        if !codeblocks.is_empty() {
            return Err(Diagnostic::new(
                format!("'{name}' does not accept codeblocks"),
                line,
                column,
            ));
        }
        self.call_builtin(function_name, arguments, line, column)
    }

    fn construct_enum(
        &self,
        enum_name: &str,
        variant_name: &str,
        arguments: Vec<Value>,
        line: i32,
        column: i32,
    ) -> Result<Value, Diagnostic> {
        let definition =
            self.program.enums.get(enum_name).ok_or_else(|| {
                Diagnostic::new(format!("unknown enum '{enum_name}'"), line, column)
            })?;
        let variant = definition
            .variants
            .iter()
            .find(|variant| variant.name == variant_name)
            .ok_or_else(|| {
                Diagnostic::new(
                    format!("enum '{enum_name}' has no variant '{variant_name}'"),
                    line,
                    column,
                )
            })?;
        if arguments.len() != variant.fields.len() {
            return Err(Diagnostic::new(
                format!(
                    "enum variant '{}.{}' expects {} argument(s), received {}",
                    enum_name,
                    variant_name,
                    variant.fields.len(),
                    arguments.len()
                ),
                line,
                column,
            ));
        }

        let mut fields = Vec::with_capacity(arguments.len());
        for (field, value) in variant.fields.iter().zip(arguments) {
            fields.push((
                field.name.clone(),
                self.convert_with_type_bindings(value, &field.type_name, line, column)?,
            ));
        }
        Ok(Value::Enum(std::rc::Rc::new(crate::value::EnumValue {
            enum_name: enum_name.to_string(),
            variant_name: variant_name.to_string(),
            fields,
        })))
    }

    fn construct_struct(
        &mut self,
        type_name: &str,
        arguments: Vec<Value>,
        line: i32,
        column: i32,
    ) -> Result<Value, Diagnostic> {
        if self.program.templates.contains_key(type_name) {
            let mut lineage = Vec::new();
            let mut current = Some(type_name);
            while let Some(template_name) = current {
                let template = self.program.templates.get(template_name).ok_or_else(|| {
                    Diagnostic::new(format!("unknown template '{template_name}'"), line, column)
                })?;
                lineage.push(template.clone());
                current = template.parent.as_deref();
            }
            lineage.reverse();
            let definition = lineage.last().expect("template lineage is nonempty");
            if arguments.len() != definition.parameters.len() {
                return Err(Diagnostic::new(
                    format!(
                        "template '{type_name}' expects {} arguments, received {}",
                        definition.parameters.len(),
                        arguments.len()
                    ),
                    line,
                    column,
                ));
            }
            let mut fields = Vec::new();
            for template in &lineage {
                for parameter in &template.parameters {
                    add_template_field(
                        &mut fields,
                        &parameter.name,
                        &parameter.type_name,
                        Value::None,
                        false,
                    );
                }
                for field in &template.fields {
                    let value = match &field.initializer {
                        Some(initializer) => {
                            let value = self.evaluate(initializer)?;
                            self.convert_with_type_bindings(value, &field.type_name, line, column)?
                        }
                        None => Value::None,
                    };
                    add_template_field(
                        &mut fields,
                        &field.name,
                        &field.type_name,
                        value,
                        field.constant,
                    );
                }
            }
            for (parameter, value) in definition.parameters.iter().zip(arguments) {
                let field = fields
                    .iter_mut()
                    .rev()
                    .find(|(name, _)| name == &parameter.name)
                    .ok_or_else(|| {
                        Diagnostic::new(
                            format!(
                                "template '{type_name}' has no field for parameter '{}'",
                                parameter.name
                            ),
                            line,
                            column,
                        )
                    })?;
                field.1.value =
                    self.convert_with_type_bindings(value, &parameter.type_name, line, column)?;
            }
            return Ok(Value::Struct(std::rc::Rc::new(crate::value::StructValue {
                type_name: type_name.to_string(),
                fields: std::rc::Rc::new(std::cell::RefCell::new(fields)),
            })));
        }
        if self.program.classes.contains_key(type_name) {
            let mut lineage = Vec::new();
            let mut current = Some(type_name);
            while let Some(class_name) = current {
                let class = self.program.classes.get(class_name).ok_or_else(|| {
                    Diagnostic::new(format!("unknown class '{class_name}'"), line, column)
                })?;
                lineage.push(class.clone());
                current = class.parent.as_deref();
            }
            lineage.reverse();
            let field_count = lineage.iter().map(|class| class.fields.len()).sum();
            let mut fields = Vec::with_capacity(field_count);
            for class in &lineage {
                for field in &class.fields {
                    let value = match &field.initializer {
                        Some(initializer) => {
                            let value = self.evaluate(initializer)?;
                            self.convert_with_type_bindings(value, &field.type_name, line, column)?
                        }
                        None => Value::None,
                    };
                    add_template_field(
                        &mut fields,
                        &field.name,
                        &field.type_name,
                        value,
                        field.constant,
                    );
                }
            }
            let receiver = Value::Struct(std::rc::Rc::new(crate::value::StructValue {
                type_name: type_name.to_string(),
                fields: std::rc::Rc::new(std::cell::RefCell::new(fields)),
            }));
            let constructor = self.find_class_method(type_name, "init");
            if let Some(constructor) = constructor {
                self.invoke_method(
                    &constructor,
                    receiver.clone(),
                    arguments,
                    Vec::new(),
                    line,
                    column,
                )?;
            } else if !arguments.is_empty() {
                return Err(Diagnostic::new(
                    format!(
                        "class '{type_name}' has no init() constructor but arguments were given"
                    ),
                    line,
                    column,
                ));
            }
            return Ok(receiver);
        }
        let definition = if let Some(def) = self.program.structs.get(type_name) {
            def.clone()
        } else if let Some(def) = {
            let suffix = format!(".{type_name}");
            self.program
                .structs
                .iter()
                .find(|(name, _)| name.ends_with(&suffix) || name.as_str() == type_name)
                .map(|(_, def)| def.clone())
        } {
            def
        } else if let Some(def) = self.imported_structs.get(type_name).cloned() {
            def
        } else if let Some(def) = self.modules.values().find_map(|m| m.structs.get(type_name).cloned()) {
            def
        } else if let Some(def) = self.current_module.as_ref().and_then(|name| self.modules.get(name)).and_then(|m| m.structs.get(type_name).cloned()) {
            def
        } else {
            return Err(Diagnostic::new(format!("unknown struct '{type_name}'"), line, column));
        };
        let init_method = definition.methods.iter().find(|m| m.name == "init").cloned();
        if let Some(init_method) = init_method {
            let mut fields = Vec::with_capacity(definition.fields.len());
            for field in &definition.fields {
                fields.push((
                    field.name.clone(),
                    crate::value::VargroupFieldValue {
                        type_name: field.type_name.clone(),
                        value: Value::None,
                        constant: false,
                    },
                ));
            }
            let receiver = Value::Struct(std::rc::Rc::new(crate::value::StructValue {
                type_name: type_name.to_string(),
                fields: std::rc::Rc::new(std::cell::RefCell::new(fields)),
            }));
            self.invoke_method(&init_method, receiver.clone(), arguments, Vec::new(), line, column)?;
            return Ok(receiver);
        }
        if arguments.len() != definition.fields.len() {
            return Err(Diagnostic::new(
                format!(
                    "struct '{type_name}' expects {} arguments, received {}",
                    definition.fields.len(),
                    arguments.len()
                ),
                line,
                column,
            ));
        }
        let mut generic_bindings: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        let infer_type_name = |v: &Value| -> String {
            match v {
                Value::Int(_) => "int".to_string(),
                Value::Float(_) => "double".to_string(),
                Value::Bool(_) => "bool".to_string(),
                Value::Str(_) => "str".to_string(),
                Value::List(_) => "list".to_string(),
                Value::Struct(s) => s.type_name.clone(),
                Value::Enum(e) => e.enum_name.clone(),
                _ => "any".to_string(),
            }
        };
        for gp in &definition.generic_params {
            for (i, f) in definition.fields.iter().enumerate() {
                if f.name == gp.binds_field {
                    if let Some(arg) = arguments.get(i) {
                        generic_bindings.insert(gp.type_name.clone(), infer_type_name(arg));
                    }
                    break;
                }
            }
        }
        let mut fields = Vec::with_capacity(arguments.len());
        for (field, value) in definition.fields.iter().zip(arguments) {
            let mut field_type = field.type_name.clone();
            if let Some(bound) = generic_bindings.get(&field_type) { field_type = bound.clone(); }
            fields.push((
                field.name.clone(),
                crate::value::VargroupFieldValue {
                    type_name: field_type.clone(),
                    value: self.convert_with_type_bindings(
                        value,
                        &field_type,
                        line,
                        column,
                    )?,
                    constant: false,
                },
            ));
        }
        Ok(Value::Struct(std::rc::Rc::new(crate::value::StructValue {
            type_name: type_name.to_string(),
            fields: std::rc::Rc::new(std::cell::RefCell::new(fields)),
        })))
    }

    fn invoke_method(
        &mut self,
        method: &Function,
        receiver: Value,
        arguments: Vec<Value>,
        codeblocks: Vec<Value>,
        line: i32,
        column: i32,
    ) -> Result<Value, Diagnostic> {
        let Value::Struct(record) = &receiver else {
            return Err(Diagnostic::new(
                "method receiver must be a struct",
                line,
                column,
            ));
        };
        let type_name = record.type_name.clone();
        let mut method = method.clone();
        method.name = format!("{type_name}.{}", method.name);
        method.parameters.insert(
            0,
            crate::ast::Parameter {
                type_name: type_name.clone(),
                name: "this".to_string(),
                default: None,
                infers_generic_type: false,
            },
        );
        let mut method_arguments = vec![receiver];
        method_arguments.extend(arguments);
        let module_name = self.imported_struct_modules.get(&type_name).cloned();
        if let Some(namespace) = module_name {
            let module_functions = self.modules.get(&namespace).map(|m| m.functions.clone()).unwrap_or_default();
            let saved_module = self.current_module.replace(namespace);
            let saved_module_functions = std::mem::replace(&mut self.current_module_functions, module_functions);
            let result = self.invoke_with_codeblocks(&method, method_arguments, codeblocks, line, column);
            self.current_module = saved_module;
            self.current_module_functions = saved_module_functions;
            return result;
        }
        self.invoke_with_codeblocks(&method, method_arguments, codeblocks, line, column)
    }

    fn find_class_method(&self, class_name: &str, method_name: &str) -> Option<Function> {
        let mut current = Some(class_name);
        while let Some(name) = current {
            let definition = self.program.classes.get(name)?;
            if let Some(method) = definition
                .methods
                .iter()
                .find(|method| method.name == method_name)
            {
                return Some(method.clone());
            }
            current = definition.parent.as_deref();
        }
        None
    }

    fn find_template_method(&self, template_name: &str, method_name: &str) -> Option<Function> {
        let mut current = Some(template_name);
        while let Some(name) = current {
            let definition = self.program.templates.get(name)?;
            if let Some(method) = definition
                .methods
                .iter()
                .find(|method| method.name == method_name)
            {
                return Some(method.clone());
            }
            current = definition.parent.as_deref();
        }
        None
    }

    fn find_struct_method(&self, struct_name: &str, method_name: &str) -> Option<Function> {
        let definition = self
            .program
            .structs
            .get(struct_name)
            .cloned()
            .or_else(|| {
                let suffix = format!(".{struct_name}");
                self.program
                    .structs
                    .iter()
                    .find(|(name, _)| name.ends_with(&suffix) || name.as_str() == struct_name)
                    .map(|(_, def)| def.clone())
            })
            .or_else(|| self.imported_structs.get(struct_name).cloned())
            .or_else(|| self.modules.values().find_map(|m| m.structs.get(struct_name).cloned()))
            .or_else(|| {
                self.current_module
                    .as_ref()
                    .and_then(|name| self.modules.get(name))
                    .and_then(|m| m.structs.get(struct_name).cloned())
            })?;
        definition
            .methods
            .iter()
            .find(|method| method.name == method_name)
            .cloned()
    }

    fn resolve_function(&self, name: &str) -> Option<Function> {
        if let Some(function) = self.program.functions.get(name).cloned() {
            return Some(function);
        }
        if let Some(parent) = &self.current_function {
            if let Some(function) = self
                .program
                .functions
                .get(&format!("{parent}.{name}"))
                .cloned()
            {
                return Some(function);
            }
        }
        if self.current_module.is_some() {
            if let Some(function) = self.current_module_functions.get(name).cloned() {
                return Some(function);
            }
        }
        if let Some((namespace, function_name)) = self.wildcard_functions.get(name).cloned() {
            if let Some(module) = self.modules.get(&namespace) {
                return module.functions.get(&function_name).cloned();
            }
        }
        None
    }

    fn make_function_value(&self, function: Function) -> Value {
        let mut captured = HashMap::new();
        for frame in self.frames.iter().rev() {
            for (name, variable) in frame {
                captured
                    .entry(name.clone())
                    .or_insert_with(|| CapturedVariable {
                        type_name: variable.type_name.clone(),
                        value: variable.value.clone(),
                        constant: variable.constant,
                        alias_of: variable.alias_of.clone(),
                        borrow_mutable: variable.borrow_mutable,
                        borrowers: variable.borrowers.clone(),
                        moved: variable.moved,
                    });
            }
        }
        Value::Function(std::rc::Rc::new(FunctionValue {
            function,
            captured: std::rc::Rc::new(std::cell::RefCell::new(captured)),
        }))
    }

    fn invoke_function_value(
        &mut self,
        function: &FunctionValue,
        arguments: Vec<Value>,
        codeblocks: Vec<Value>,
        line: i32,
        column: i32,
    ) -> Result<Value, Diagnostic> {
        let capture_frame = function
            .captured
            .borrow()
            .iter()
            .map(|(name, variable)| {
                (
                    name.clone(),
                    Variable {
                        type_name: variable.type_name.clone(),
                        value: variable.value.clone(),
                        constant: variable.constant,
                        alias_of: variable.alias_of.clone(),
                        borrow_mutable: variable.borrow_mutable,
                        borrowers: variable.borrowers.clone(),
                        moved: variable.moved,
                    },
                )
            })
            .collect();
        self.frames.push(capture_frame);
        let result =
            self.invoke_with_codeblocks(&function.function, arguments, codeblocks, line, column);
        let updated = self.frames.pop().expect("closure capture frame");
        *function.captured.borrow_mut() = updated
            .into_iter()
            .map(|(name, variable)| {
                (
                    name,
                    CapturedVariable {
                        type_name: variable.type_name,
                        value: variable.value,
                        constant: variable.constant,
                        alias_of: variable.alias_of,
                        borrow_mutable: variable.borrow_mutable,
                        borrowers: variable.borrowers,
                        moved: variable.moved,
                    },
                )
            })
            .collect();
        result
    }

    /// Run a deferred task on the interpreter's single logical thread, matching
    /// the C++ interpreter lock: a callback runs only at a join or `await`.
    fn execute_task(&mut self, handle: i64) -> (String, Option<Value>) {
        if let Some(outcome) = crate::tasks::task_outcome(handle) {
            return outcome;
        }
        let Some((function, arguments, _)) = crate::tasks::task_parts(handle) else {
            return (
                "unknown or already released native thread".to_string(),
                None,
            );
        };
        let Value::Function(callable) = function else {
            return ("native thread callback failed".to_string(), None);
        };
        crate::enter_native_thread_callback();
        let outcome = self.invoke_function_value(&callable, arguments, Vec::new(), 0, 0);
        crate::leave_native_thread_callback();
        match outcome {
            Ok(value) => {
                let status = "completed".to_string();
                crate::tasks::finish_task(handle, Some(value.clone()), None);
                (status, Some(value))
            }
            Err(error) => {
                let status = error.message.clone();
                crate::tasks::finish_task(handle, None, Some(status.clone()));
                (status, None)
            }
        }
    }

    fn call_builtin(
        &mut self,
        name: &str,
        arguments: Vec<Value>,
        line: i32,
        column: i32,
    ) -> Result<Value, Diagnostic> {
        #[cfg(windows)]
        if let Some(kind) = crate::builtins::windows_call_gate(name) {
            return Err(match kind {
                "unsupported" => Diagnostic::new(
                    format!("{name}() is not supported in Lynxer yet"),
                    line,
                    column,
                ),
                _ => Diagnostic::new(format!("unknown function '{name}'"), line, column),
            });
        }
        fn make_simd(type_name:&str, lanes:Vec<Value>) -> Value {
            Value::Struct(std::rc::Rc::new(crate::value::StructValue { type_name: type_name.to_string(), fields: std::rc::Rc::new(std::cell::RefCell::new(vec![
                ("__lanes__".to_string(), crate::value::VargroupFieldValue { type_name: "list".to_string(), value: Value::List(std::rc::Rc::new(lanes)), constant: false })
            ])) }))
        }
        fn simd_lanes(v:&Value) -> Option<(String, Vec<Value>)> {
            if let Value::Struct(s) = v {
                for (n, f) in s.fields.borrow().iter() {
                    if n == "__lanes__" { if let Value::List(items) = &f.value { return Some((s.type_name.clone(), items.as_ref().clone())); } }
                }
            }
            None
        }
        match name {
            "int32x4" | "int64x2" | "float32x4" | "float64x2" => {
                let (lanes, is_float) = match name { "int32x4"=> (4usize,false), "int64x2"=> (2,false), "float32x4"=> (4,true), "float64x2"=> (2,true), _ => (0,false) };
                if arguments.len()!=lanes { return Err(Diagnostic::new(format!("{name} constructor expects {lanes} lane(s)"), line, column)); }
                let mut out=Vec::new();
                for a in &arguments { let n=a.as_number(line, column)?; out.push(if is_float { Value::Float(n) } else { Value::Int(n as i64) }); }
                return Ok(make_simd(name, out));
            }
            "simdLanes" => {
                let Some((_, ls)) = simd_lanes(arguments.get(0).unwrap_or(&Value::None)) else { return Err(Diagnostic::new("simdLanes(v) expects a SIMD vector".to_string(), line, column)); };
                return Ok(Value::Int(ls.len() as i64));
            }
            "simdGet" => {
                let Some((_, ls)) = simd_lanes(arguments.get(0).unwrap_or(&Value::None)) else { return Err(Diagnostic::new("simdGet(v,i) expects a SIMD vector".to_string(), line, column)); };
                let i = arguments.get(1).unwrap_or(&Value::None).as_number(line, column)? as i64;
                if i < 0 || (i as usize) >= ls.len() { return Err(Diagnostic::new("simdGet() lane index out of range".to_string(), line, column)); }
                return Ok(ls[i as usize].clone());
            }
            "simdSet" => {
                let Some((ty, ls)) = simd_lanes(arguments.get(0).unwrap_or(&Value::None)) else { return Err(Diagnostic::new("simdSet(v,i,x) expects a SIMD vector".to_string(), line, column)); };
                let i = arguments.get(1).unwrap_or(&Value::None).as_number(line, column)? as i64;
                if i < 0 || (i as usize) >= ls.len() { return Err(Diagnostic::new("simdSet() lane index out of range".to_string(), line, column)); }
                let mut outv=ls.clone(); let n=arguments.get(2).unwrap_or(&Value::None).as_number(line, column)?; let is_float = ty.starts_with("float");
                outv[i as usize] = if is_float { Value::Float(n) } else { Value::Int(n as i64) };
                return Ok(make_simd(&ty, outv));
            }
            "simdSplatInt32" => { let n=arguments.get(0).unwrap_or(&Value::None).as_number(line, column)?; return Ok(make_simd("int32x4", vec![Value::Int(n as i64);4])); }
            "simdSplatInt64" => { let n=arguments.get(0).unwrap_or(&Value::None).as_number(line, column)?; return Ok(make_simd("int64x2", vec![Value::Int(n as i64);2])); }
            "simdSplatFloat32" => { let n=arguments.get(0).unwrap_or(&Value::None).as_number(line, column)?; return Ok(make_simd("float32x4", vec![Value::Float(n);4])); }
            "simdSplatFloat64" => { let n=arguments.get(0).unwrap_or(&Value::None).as_number(line, column)?; return Ok(make_simd("float64x2", vec![Value::Float(n);2])); }
            "simdLoadInt32x4" | "simdLoadInt64x2" | "simdLoadFloat32x4" | "simdLoadFloat64x2" => {
                if arguments.len()!=2 { return Err(Diagnostic::new(format!("{name}(addr,offset) expects 2 arguments"), line, column)); }
                let addr = arguments[0].as_number(line,column)? as i64 as u64;
                let off = arguments[1].as_number(line,column)? as i64 as u64;
                let (type_name, lanes, is_float, lane_bytes) = match name {
                    "simdLoadInt32x4" => ("int32x4",4,false,4usize),
                    "simdLoadInt64x2" => ("int64x2",2,false,8usize),
                    "simdLoadFloat32x4" => ("float32x4",4,true,4usize),
                    _ => ("float64x2",2,true,8usize),
                };
                let mut outv = Vec::new();
                for i in 0..lanes {
                    let p = (addr + off + (i*lane_bytes) as u64) as *const u8;
                    unsafe {
                        if is_float {
                            if lane_bytes==4 { let mut v:f32=0.0; std::ptr::copy_nonoverlapping(p, &mut v as *mut f32 as *mut u8, 4); outv.push(Value::Float(v as f64)); }
                            else { let mut v:f64=0.0; std::ptr::copy_nonoverlapping(p, &mut v as *mut f64 as *mut u8, 8); outv.push(Value::Float(v)); }
                        } else {
                            if lane_bytes==4 { let mut v:i32=0; std::ptr::copy_nonoverlapping(p, &mut v as *mut i32 as *mut u8, 4); outv.push(Value::Int(v as i64)); }
                            else { let mut v:i64=0; std::ptr::copy_nonoverlapping(p, &mut v as *mut i64 as *mut u8, 8); outv.push(Value::Int(v)); }
                        }
                    }
                }
                return Ok(make_simd(type_name, outv));
            }
            "simdStoreInt32x4" | "simdStoreInt64x2" | "simdStoreFloat32x4" | "simdStoreFloat64x2" => {
                if arguments.len()!=3 { return Err(Diagnostic::new(format!("{name}(addr,offset,v) expects 3 arguments"), line, column)); }
                let addr = arguments[0].as_number(line,column)? as i64 as u64;
                let off = arguments[1].as_number(line,column)? as i64 as u64;
                let Some((ty, ls)) = simd_lanes(&arguments[2]) else { return Err(Diagnostic::new(format!("{name} expects a SIMD vector"), line, column)); };
                let (type_name, lanes, is_float, lane_bytes) = match name {
                    "simdStoreInt32x4" => ("int32x4",4,false,4usize),
                    "simdStoreInt64x2" => ("int64x2",2,false,8usize),
                    "simdStoreFloat32x4" => ("float32x4",4,true,4usize),
                    _ => ("float64x2",2,true,8usize),
                };
                if ty != type_name { return Err(Diagnostic::new(format!("{name} type mismatch"), line, column)); }
                if ls.len()!=lanes { return Err(Diagnostic::new(format!("{name} lane count mismatch"), line, column)); }
                for i in 0..lanes {
                    let p = (addr + off + (i*lane_bytes) as u64) as *mut u8;
                    unsafe {
                        if is_float {
                            let n = ls[i].as_number(line,column)?;
                            if lane_bytes==4 { let v:f32 = n as f32; std::ptr::copy_nonoverlapping(&v as *const f32 as *const u8, p, 4); }
                            else { let v:f64 = n; std::ptr::copy_nonoverlapping(&v as *const f64 as *const u8, p, 8); }
                        } else {
                            let n = ls[i].as_number(line,column)? as i64;
                            if lane_bytes==4 { let v:i32 = n as i32; std::ptr::copy_nonoverlapping(&v as *const i32 as *const u8, p, 4); }
                            else { let v:i64 = n; std::ptr::copy_nonoverlapping(&v as *const i64 as *const u8, p, 8); }
                        }
                    }
                }
                return Ok(Value::None);
            }
            "print" | "printf" => {
                let mut output = String::new();
                for argument in &arguments {
                    output.push_str(&value_to_string(argument));
                }
                flush_c_stdio();
                print!("{output}");
                let _ = std::io::stdout().flush();
                flush_c_stdio();
                Ok(Value::None)
            }
            "println" | "printlnf" => {
                let mut output = String::new();
                for argument in &arguments {
                    output.push_str(&value_to_string(argument));
                }
                flush_c_stdio();
                println!("{output}");
                let _ = std::io::stdout().flush();
                flush_c_stdio();
                Ok(Value::None)
            }
            "input" => {
                if arguments.len() > 1 {
                    return Err(Diagnostic::new(
                        "input() takes 0 or 1 arguments",
                        line,
                        column,
                    ));
                }
                if let Some(prompt) = arguments.first() {
                    print!("{}", value_to_string(prompt));
                    let _ = std::io::stdout().flush();
                }
                self.read_line(line, column)
            }
            "inputln" => {
                if arguments.len() > 1 {
                    return Err(Diagnostic::new(
                        "inputln() takes 0 or 1 arguments",
                        line,
                        column,
                    ));
                }
                if let Some(prompt) = arguments.first() {
                    println!("{}", value_to_string(prompt));
                    let _ = std::io::stdout().flush();
                }
                self.read_line(line, column)
            }
            "strOf" => {
                require_arity(
                    &arguments,
                    1,
                    "strOf() takes exactly 1 argument",
                    line,
                    column,
                )?;
                Ok(Value::Str(value_to_string(&arguments[0])))
            }
            "intOf" => {
                require_arity(
                    &arguments,
                    1,
                    "intOf() takes exactly 1 argument",
                    line,
                    column,
                )?;
                match &arguments[0] {
                    Value::Int(value) => Ok(Value::Int(*value)),
                    Value::Float(value) => Ok(Value::Int(*value as i64)),
                    Value::Bool(value) => Ok(Value::Int(if *value { 1 } else { 0 })),
                    Value::Str(text) => match parse_loose_double(text) {
                        Some(value) => Ok(Value::Int(value as i64)),
                        None => Err(Diagnostic::new(
                            format!("Cannot convert '{}' to int", value_to_string(&arguments[0])),
                            line,
                            column,
                        )),
                    },
                    other => Err(Diagnostic::new(
                        format!("Cannot convert '{}' to int", value_to_string(other)),
                        line,
                        column,
                    )),
                }
            }
            "floatOf" => {
                require_arity(
                    &arguments,
                    1,
                    "floatOf() takes exactly 1 argument",
                    line,
                    column,
                )?;
                match &arguments[0] {
                    Value::Int(value) => Ok(Value::Float(*value as f64)),
                    Value::Float(value) => Ok(Value::Float(*value)),
                    Value::Bool(value) => Ok(Value::Float(if *value { 1.0 } else { 0.0 })),
                    Value::Str(text) => match parse_loose_double(text) {
                        Some(value) => Ok(Value::Float(value)),
                        None => Err(Diagnostic::new(
                            format!(
                                "Cannot convert '{}' to float",
                                value_to_string(&arguments[0])
                            ),
                            line,
                            column,
                        )),
                    },
                    other => Err(Diagnostic::new(
                        format!("Cannot convert '{}' to float", value_to_string(other)),
                        line,
                        column,
                    )),
                }
            }
            "returnLength" => {
                require_arity(
                    &arguments,
                    1,
                    "returnLength() takes exactly 1 argument",
                    line,
                    column,
                )?;
                match &arguments[0] {
                    Value::Str(text) => Ok(Value::Int(text.chars().count() as i64)),
                    Value::List(items) => Ok(Value::Int(items.len() as i64)),
                    Value::Tuple(items) => Ok(Value::Int(items.len() as i64)),
                    other => Err(Diagnostic::new(
                        format!(
                            "returnLength() does not support values of type '{}'",
                            other.type_name()
                        ),
                        line,
                        column,
                    )),
                }
            }
            "assert" => {
                if arguments.is_empty()
                    || arguments.len() > 2
                    || (!matches!(arguments[0], Value::Bool(_)) && !arguments[0].is_number())
                {
                    return Err(Diagnostic::new(
                        "assert(condition[, message]) expects a boolean or number condition and an optional string message",
                        line,
                        column,
                    ));
                }
                if arguments.len() == 2 && !matches!(arguments[1], Value::Str(_)) {
                    return Err(Diagnostic::new(
                        "assert(condition[, message]) expects message to be a string",
                        line,
                        column,
                    ));
                }
                let condition = match &arguments[0] {
                    Value::Bool(value) => *value,
                    other => other.as_number(line, column)? != 0.0,
                };
                if !condition {
                    let message = if arguments.len() == 2 {
                        value_to_string(&arguments[1])
                    } else {
                        "Assertion failed".to_string()
                    };
                    return Err(Diagnostic::new(message, line, column));
                }
                Ok(Value::None)
            }
            "errorNamespace" => {
                if arguments.len() != 1 || !matches!(arguments[0], Value::Str(_)) {
                    return Err(Diagnostic::new("errorNamespace(name) expects one string", line, column));
                }
                let ns = value_to_string(&arguments[0]);
                if ns.is_empty() { return Err(Diagnostic::new("errorNamespace(name) cannot be empty", line, column)); }
                if ns == "LE" || ns == "LW" { return Err(Diagnostic::new(format!("error namespace '{}' is reserved", ns), line, column)); }
                set_error_namespace(ns);
                Ok(Value::None)
            }
            "warningNamespace" => {
                if arguments.len() != 1 || !matches!(arguments[0], Value::Str(_)) {
                    return Err(Diagnostic::new("warningNamespace(name) expects one string", line, column));
                }
                let ns = value_to_string(&arguments[0]);
                if ns.is_empty() { return Err(Diagnostic::new("warningNamespace(name) cannot be empty", line, column)); }
                if ns == "LE" || ns == "LW" { return Err(Diagnostic::new(format!("warning namespace '{}' is reserved", ns), line, column)); }
                set_warning_namespace(ns);
                Ok(Value::None)
            }
            "raise" => {
                if arguments.len() != 2
                    || !matches!(arguments[0], Value::Str(_))
                    || !matches!(arguments[1], Value::Int(_))
                {
                    return Err(Diagnostic::new(
                        "raise(message, code) expects a string and an integer",
                        line,
                        column,
                    ));
                }
                let code = format_user_code(&error_namespace(), match &arguments[1] { Value::Int(v)=>*v, _=>0 });
                Err(
                    Diagnostic::new(value_to_string(&arguments[0]), line, column)
                        .with_code(&code),
                )
            }
            "warn" => {
                if arguments.len() != 2
                    || !matches!(arguments[0], Value::Str(_))
                    || !matches!(arguments[1], Value::Int(_))
                {
                    return Err(Diagnostic::new(
                        "warn(message, code) expects a string and an integer",
                        line,
                        column,
                    ));
                }
                let code = format_user_code(&warning_namespace(), match &arguments[1] { Value::Int(v)=>*v, _=>0 });
                let message = value_to_string(&arguments[0]);
                eprint!("{}:{}: warning[{}]: {}", line, column, code, message);
                Ok(Value::None)
            }
            "exceptionInfo" => {
                require_arity(
                    &arguments,
                    0,
                    "exceptionInfo() takes no arguments",
                    line,
                    column,
                )?;
                Ok(Value::Str(self.active_exception_info.clone()))
            }
            "exceptionCode" => {
                require_arity(
                    &arguments,
                    0,
                    "exceptionCode() takes no arguments",
                    line,
                    column,
                )?;
                Ok(Value::Str(self.active_exception_code.clone()))
            }
            "overrideMain" => {
                if !self.setup_in_progress {
                    return Err(Diagnostic::new(
                        "overrideMain() may only be called inside fn setup(){}",
                        line,
                        column,
                    ));
                }
                if arguments.len() != 1 || !matches!(arguments[0], Value::Str(_)) {
                    return Err(Diagnostic::new(
                        "overrideMain() expects exactly one string argument — the name of the global function to use as the program entry point",
                        line,
                        column,
                    ));
                }
                if let Value::Str(name) = &arguments[0] {
                    self.main_override = Some(name.clone());
                }
                Ok(Value::None)
            }
            "suppressForeverWarning" | "suppressDeprecationWarning" => {
                let name = if name == "suppressForeverWarning" {
                    "suppressForeverWarning"
                } else {
                    "suppressDeprecationWarning"
                };
                if !self.setup_in_progress {
                    return Err(Diagnostic::new(
                        format!("{name}() may only be called inside global setup(){{}}"),
                        line,
                        column,
                    ));
                }
                if !arguments.is_empty() {
                    return Err(Diagnostic::new(
                        format!("{name}() takes no arguments"),
                        line,
                        column,
                    ));
                }
                if name == "suppressForeverWarning" {
                    self.forever_warning_suppressed = true;
                } else {
                    self.deprecation_warning_suppressed = true;
                }
                Ok(Value::None)
            }
            "nativeSemaphoreWait" => {
                // A worker runs while the starter is blocked; run deferred
                // tasks first so the semaphore is already signalled.
                for handle in crate::tasks::native_handles() {
                    if !crate::tasks::is_detached(handle) {
                        self.execute_task(handle);
                    }
                }
                Ok(
                    crate::builtins::call(name, &arguments, line, column)?.ok_or_else(|| {
                        Diagnostic::new(format!("unknown function '{name}'"), line, column)
                    })?,
                )
            }
            "nativeConditionWait" => {
                let pending = crate::tasks::native_handles();
                if arguments.len() == 2 && !pending.is_empty() {
                    crate::sync::release_mutex_for_task(&arguments[1], line, column)?;
                    for handle in pending {
                        if !crate::tasks::is_detached(handle) {
                            self.execute_task(handle);
                        }
                    }
                    crate::sync::acquire_mutex_for_task(&arguments[1], line, column)?;
                    Ok(Value::Int(0))
                } else {
                    Ok(
                        crate::builtins::call(name, &arguments, line, column)?.ok_or_else(
                            || Diagnostic::new(format!("unknown function '{name}'"), line, column),
                        )?,
                    )
                }
            }
            "nativeThreadStart" => {
                if arguments.len() != 2
                    || !matches!(arguments[0], Value::Function(_))
                    || !matches!(arguments[1], Value::List(_))
                {
                    return Err(Diagnostic::new(
                        "nativeThreadStart(function, arguments) expects a function and list",
                        line,
                        column,
                    ));
                }
                let Value::List(list) = &arguments[1] else {
                    unreachable!("validated thread arguments")
                };
                let handle = crate::tasks::start(
                    crate::tasks::TaskKind::Native,
                    arguments[0].clone(),
                    (**list).clone(),
                    false,
                );
                Ok(Value::Int(handle))
            }
            "nativeThreadJoin" => {
                if arguments.len() != 1 {
                    return Err(Diagnostic::new(
                        "nativeThreadJoin(handle) expects a thread handle",
                        line,
                        column,
                    ));
                }
                let handle = crate::tasks::require_native_handle(&arguments[0], line, column)?;
                if crate::tasks::is_detached(handle) {
                    return Err(Diagnostic::new(
                        "cannot join a detached native thread",
                        line,
                        column,
                    ));
                }
                let (status, _) = self.execute_task(handle);
                crate::tasks::remove_task(handle);
                Ok(Value::Str(status))
            }
            "nativeThreadJoinAll" => {
                if !arguments.is_empty() {
                    return Err(Diagnostic::new(
                        "nativeThreadJoinAll() expects no arguments",
                        line,
                        column,
                    ));
                }
                for handle in crate::tasks::native_handles() {
                    if !crate::tasks::is_detached(handle) {
                        self.execute_task(handle);
                        crate::tasks::remove_task(handle);
                    }
                }
                Ok(Value::Int(0))
            }
            "asyncRun" => {
                if arguments.is_empty() {
                    return Err(Diagnostic::new(
                        "asyncRun(function, arguments?) expects a function",
                        line,
                        column,
                    ));
                }
                if !matches!(arguments[0], Value::Function(_)) {
                    return Err(Diagnostic::new(
                        "asyncRun() expects a function",
                        line,
                        column,
                    ));
                }
                let task_arguments = if arguments.len() == 1 {
                    Vec::new()
                } else if arguments.len() == 2 {
                    let Value::List(list) = &arguments[1] else {
                        return Err(Diagnostic::new(
                            "asyncRun() arguments must be a list",
                            line,
                            column,
                        ));
                    };
                    (**list).clone()
                } else {
                    return Err(Diagnostic::new(
                        "asyncRun(function, arguments?) expects one or two arguments",
                        line,
                        column,
                    ));
                };
                let handle = crate::tasks::start(
                    crate::tasks::TaskKind::Async,
                    arguments[0].clone(),
                    task_arguments,
                    false,
                );
                Ok(Value::Int(handle))
            }
            "asyncGather" => {
                let mut results = Vec::with_capacity(arguments.len());
                for argument in &arguments {
                    if let Value::Int(handle) = argument {
                        if crate::tasks::is_task(*handle, crate::tasks::TaskKind::Async) {
                            let (_, result) = self.execute_task(*handle);
                            results.push(result.unwrap_or(Value::None));
                            continue;
                        }
                    }
                    results.push(argument.clone());
                }
                Ok(Value::List(std::rc::Rc::new(results)))
            }
            #[cfg(not(unix))]
            "asyncPollDispatch" => Err(Diagnostic::new(
                "asyncPollDispatch() is not supported in Lynxer yet",
                line,
                column,
            )),
            #[cfg(unix)]
            "asyncPollDispatch" => {
                if !(2..=4).contains(&arguments.len())
                    || !matches!(arguments[1], Value::Function(_))
                {
                    return Err(Diagnostic::new(
                        "asyncPollDispatch(poll, callback, timeout_ms?, max_events?) expects two to four arguments",
                        line,
                        column,
                    ));
                }
                let Some(poll) = as_task_int(&arguments[0]) else {
                    return Err(Diagnostic::new(
                        "asyncPollDispatch() expects a poll handle",
                        line,
                        column,
                    ));
                };
                let timeout = arguments.get(2).and_then(as_task_int).unwrap_or(-1);
                let maximum = arguments.get(3).and_then(as_task_int).unwrap_or(64);
                let Value::List(events) =
                    crate::tasks::wait_values(poll, timeout, maximum, line, column)?
                else {
                    return Err(Diagnostic::new(
                        "asyncPollDispatch() failed to collect events",
                        line,
                        column,
                    ));
                };
                let Value::Function(callback) = &arguments[1] else {
                    unreachable!("validated callback")
                };
                for event in events.iter() {
                    self.invoke_function_value(
                        callback,
                        vec![event.clone()],
                        Vec::new(),
                        line,
                        column,
                    )?;
                }
                Ok(Value::Int(events.len() as i64))
            }
            "ffiCall" => {
                // An ffiCallback handle is a Lynxer function value rather than
                // a native address; calling it dispatches to that function.
                if arguments.len() == 3 {
                    if let Some(Value::Int(handle)) = arguments.first() {
                        if let Some(Value::Function(function)) = crate::ffi::callback(*handle) {
                            let Value::List(values) = &arguments[2] else {
                                return Err(Diagnostic::new(
                                    "ffiCall() callback expects two arguments",
                                    line,
                                    column,
                                ));
                            };
                            if values.len() != 2 {
                                return Err(Diagnostic::new(
                                    "ffiCall() callback expects two arguments",
                                    line,
                                    column,
                                ));
                            }
                            return self.invoke_function_value(
                                &function,
                                (**values).clone(),
                                Vec::new(),
                                line,
                                column,
                            );
                        }
                    }
                }
                crate::ffi::call(name, &arguments, line, column)?.ok_or_else(|| {
                    Diagnostic::new(format!("unknown function '{name}'"), line, column)
                })
            }
            _ => {
                if let Some(value) = crate::builtins::call(name, &arguments, line, column)? {
                    return Ok(value);
                }
                Err(Diagnostic::new(
                    format!("unknown function '{name}'"),
                    line,
                    column,
                ))
            }
        }
    }

    fn match_pattern(
        &mut self,
        pattern: &Expression,
        value: &Value,
        bindings: &mut Vec<(String, Value)>,
    ) -> Result<bool, Diagnostic> {
        match pattern {
            Expression::Variable { name, .. } => {
                if name == "_" {
                    return Ok(true);
                }
                bindings.push((name.clone(), value.clone()));
                Ok(true)
            }
            Expression::Coerce { expression, .. } => {
                if let Expression::Variable { name, .. } = expression.as_ref() {
                    if name == "_" {
                        return Ok(true);
                    }
                    bindings.push((name.clone(), value.clone()));
                    return Ok(true);
                }
                let pattern_value = self.evaluate(pattern)?;
                Ok(crate::value::values_equal(&pattern_value, value))
            }
            Expression::List(elements) => {
                let Value::List(items) = value else {
                    return Ok(false);
                };
                if items.len() != elements.len() {
                    return Ok(false);
                }
                for (element, item) in elements.iter().zip(items.iter()) {
                    if !self.match_pattern(element, item, bindings)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Expression::Tuple(elements) => {
                let Value::Tuple(items) = value else {
                    return Ok(false);
                };
                if items.len() != elements.len() {
                    return Ok(false);
                }
                for (element, item) in elements.iter().zip(items.iter()) {
                    if !self.match_pattern(element, item, bindings)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Expression::Dot {
                object: enum_name,
                field: variant_name,
                ..
            } => {
                if let Expression::Variable { name, .. } = enum_name.as_ref() {
                    if self.program.enums.contains_key(name) {
                        return Ok(matches!(value, Value::Enum(enum_value)
                            if enum_value.enum_name == *name
                                && enum_value.variant_name == *variant_name));
                    }
                }
                let pattern_value = self.evaluate(pattern)?;
                Ok(crate::value::values_equal(&pattern_value, value))
            }
            Expression::Call {
                name,
                arguments,
                line,
                column,
            } => {
                let Some((enum_name, variant_name)) = name.split_once('.') else {
                    let pattern_value = self.evaluate(pattern)?;
                    return Ok(crate::value::values_equal(&pattern_value, value));
                };
                let Value::Enum(enum_value) = value else {
                    return Ok(false);
                };
                if enum_value.enum_name != enum_name || enum_value.variant_name != variant_name {
                    return Ok(false);
                }
                if enum_value.fields.len() != arguments.len() {
                    return Err(Diagnostic::new(
                        format!(
                            "enum pattern '{}.{}' expects {} field(s), received {}",
                            enum_name,
                            variant_name,
                            enum_value.fields.len(),
                            arguments.len()
                        ),
                        *line,
                        *column,
                    ));
                }
                for (argument, (_, field_value)) in arguments.iter().zip(&enum_value.fields) {
                    if !self.match_pattern(argument, field_value, bindings)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            _ => {
                let pattern_value = self.evaluate(pattern)?;
                Ok(crate::value::values_equal(&pattern_value, value))
            }
        }
    }

    fn bind_catch_variable(
        &mut self,
        name: &str,
        message: &str,
        line: i32,
        column: i32,
    ) -> Result<(), Diagnostic> {
        let mut existing: Option<Variable> = None;
        for frame in self.frames.iter().rev() {
            if let Some(variable) = frame.get(name) {
                existing = Some(variable.clone());
                break;
            }
        }
        if let Some(variable) = existing {
            if variable.constant {
                return Err(Diagnostic::new(
                    format!("Cannot bind catch variable '{name}': it is declared as const"),
                    line,
                    column,
                ));
            }
            if variable.type_name != "str" && variable.type_name != "any" {
                return Err(Diagnostic::new(
                    format!(
                        "Cannot bind catch variable '{name}' as 'str': '{name}' is already declared as '{}'",
                        variable.type_name
                    ),
                    line,
                    column,
                ));
            }
            self.assign(name, Value::Str(message.to_string()), line, column)
        } else {
            self.frames.last_mut().expect("frame").insert(
                name.to_string(),
                Variable {
                    type_name: "str".to_string(),
                    value: Value::Str(message.to_string()),
                    constant: false,
                    alias_of: None,
                    borrow_mutable: false,
                    borrowers: HashSet::new(),
                    moved: false,
                },
            );
            Ok(())
        }
    }

    fn invoke_module_function(
        &mut self,
        namespace: &str,
        function_name: &str,
        arguments: Vec<Value>,
        codeblocks: Vec<Value>,
        line: i32,
        column: i32,
    ) -> Result<Value, Diagnostic> {
        let Some(mut module) = self.modules.remove(namespace) else {
            return Err(Diagnostic::new(
                format!("module '{namespace}' was not found"),
                line,
                column,
            ));
        };
        let Some(function) = module.functions.get(function_name).cloned() else {
            self.modules.insert(namespace.to_string(), module);
            return Err(Diagnostic::new(
                format!("module '{namespace}' has no function '{function_name}'"),
                line,
                column,
            ));
        };
        let module_for_suspend = module.clone();
        let saved_frames = std::mem::replace(&mut self.frames, module.frames);
        let saved_module = self.current_module.replace(namespace.to_string());
        let saved_module_functions =
            std::mem::replace(&mut self.current_module_functions, module.functions.clone());
        let was_top = self.in_module_call == 0;
        let mut saved_non_top = None;
        if was_top {
            self.program_frames = saved_frames;
        } else {
            saved_non_top = Some(saved_frames);
        }
        self.in_module_call += 1;
        // Keep module available for re-entrant host callbacks.
        self.suspended_modules
            .push((namespace.to_string(), module_for_suspend));
        let result = self.invoke_with_codeblocks(&function, arguments, codeblocks, line, column);
        self.suspended_modules.pop();
        self.in_module_call -= 1;
        let restore_frames = if was_top {
            std::mem::take(&mut self.program_frames)
        } else {
            saved_non_top.unwrap_or_default()
        };
        module.frames = std::mem::replace(&mut self.frames, restore_frames);
        self.current_module = saved_module;
        self.current_module_functions = saved_module_functions;
        let source_display = module.display.clone();
        let source_text = module.source.clone();
        self.modules.insert(namespace.to_string(), module);
        result.map_err(|mut error| {
            if error.source_name.is_none() {
                error = error.with_source(source_display, source_text);
            }
            error
        })
    }

    fn import_module(
        &mut self,
        path: &str,
        alias: Option<&str>,
        all: bool,
        line: i32,
        column: i32,
    ) -> Result<(), Diagnostic> {
        let name = crate::module::module_name(path);
        if name.is_empty() {
            return Err(Diagnostic::new("module path has no name", line, column));
        }
        let native = crate::module::is_native_library(path);
        let key = if native {
            path.to_string()
        } else {
            name.clone()
        };
        let namespace = alias.unwrap_or(&name).to_string();

        if let Some(existing) = self.imported.get(&key).cloned() {
            if existing != namespace {
                let aliases: Vec<(String, (String, String))> = self
                    .module_functions
                    .iter()
                    .filter(|(qualified, _)| qualified.starts_with(&format!("{existing}.")))
                    .map(|(qualified, target)| {
                        (
                            format!("{namespace}{}", &qualified[existing.len()..]),
                            target.clone(),
                        )
                    })
                    .collect();
                for (qualified, target) in aliases {
                    self.module_functions.insert(qualified, target);
                }
                let fields: Vec<(String, Value)> = self
                    .modules
                    .get(&existing)
                    .map(|module| {
                        module
                            .frames
                            .iter()
                            .rev()
                            .flat_map(|frame| frame.iter())
                            .map(|(name, variable)| (name.clone(), variable.value.clone()))
                            .collect()
                    })
                    .unwrap_or_default();
                if let Some(module) = self.modules.get_mut(&namespace) {
                    for (field, value) in fields {
                        module.frames[0].entry(field).or_insert(Variable {
                            type_name: "any".to_string(),
                            value,
                            constant: true,
                            alias_of: None,
                            borrow_mutable: false,
                            borrowers: HashSet::new(),
                            moved: false,
                        });
                    }
                }
            }
            if all {
                self.import_all_module_functions(&namespace, line, column)?;
            }
            return Ok(());
        }

        if native {
            self.load_native_module(path, &namespace, line, column)?;
        } else {
            let resolved = crate::module::resolve_module_path(&self.source_directory, path)
                .ok_or_else(|| {
                    Diagnostic::new(format!("module '{path}' was not found"), line, column)
                })?;
            let resolved = crate::module::canonical_path(&resolved);
            if self.module_loading.contains(&resolved) {
                return Err(Diagnostic::new(
                    format!("import cycle detected: '{}'", resolved.display()),
                    line,
                    column,
                ));
            }
            self.module_loading.insert(resolved.clone());
            let saved_source_directory = std::mem::replace(
                &mut self.source_directory,
                resolved
                    .parent()
                    .unwrap_or(std::path::Path::new("."))
                    .to_path_buf(),
            );
            let source = crate::module::read_source(&resolved).map_err(|error| {
                self.module_loading.remove(&resolved);
                self.source_directory = saved_source_directory.clone();
                Diagnostic::new(
                    format!("could not read module '{path}': {error}"),
                    line,
                    column,
                )
            })?;
            // C++ resolves modules to generic (forward-slash) paths and uses
            // that string as the diagnostic source name. Windows path display
            // uses backslashes, so normalise the parse path on Windows.
            #[cfg(windows)]
            let parse_path = std::path::PathBuf::from(crate::module::display_path(&resolved));
            #[cfg(not(windows))]
            let parse_path = resolved.clone();
            let report = crate::parse_library_from(&source, &parse_path).map_err(|error| {
                self.module_loading.remove(&resolved);
                self.source_directory = saved_source_directory.clone();
                let mut diagnostic = Diagnostic::new(
                    format!(
                        "{}:{}:{}: {}",
                        crate::module::display_path(&resolved),
                        error.line,
                        error.column,
                        error.message
                    ),
                    line,
                    column,
                );
                if let Some(code) = error.code.clone() {
                    diagnostic = diagnostic.with_code(code);
                }
                diagnostic
            })?;
            let display = std::env::current_dir()
                .ok()
                .and_then(|cwd| {
                    resolved
                        .strip_prefix(&cwd)
                        .ok()
                        .map(crate::module::display_path)
                })
                .unwrap_or_else(|| crate::module::display_path(&resolved));
            let mut module = Module {
                display,
                source: source.clone(),
                frames: vec![HashMap::new()],
                functions: report.program.functions.clone(),
                structs: report.program.structs.clone(),
            };
            if let Some(setup) = report.program.functions.get("setup").cloned() {
                for parameter in &setup.parameters {
                    let Some(default) = &parameter.default else {
                        return Err(Diagnostic::new(
                            "setup() parameters must have defaults",
                            line,
                            column,
                        ));
                    };
                    let value = self.evaluate(default)?;
                    let value =
                        self.convert_with_type_bindings(value, &parameter.type_name, line, column)?;
                    module.frames[0].insert(
                        parameter.name.clone(),
                        Variable {
                            type_name: parameter.type_name.clone(),
                            value,
                            constant: false,
                            alias_of: None,
                            borrow_mutable: false,
                            borrowers: HashSet::new(),
                            moved: false,
                        },
                    );
                }
                self.modules.insert(namespace.clone(), module);
                let setup_result = self.run_module_setup(&namespace, &setup, line, column);
                self.source_directory = saved_source_directory.clone();
                self.module_loading.remove(&resolved);
                setup_result?;
                module = self
                    .modules
                    .remove(&namespace)
                    .expect("module still loaded");
                self.modules.insert(namespace.clone(), module);
            } else {
                self.modules.insert(namespace.clone(), module);
            }
            self.source_directory = saved_source_directory;
            self.module_loading.remove(&resolved);
            for function_name in report.program.functions.keys() {
                if function_name == "setup" || function_name == "main" {
                    continue;
                }
                self.module_functions.insert(
                    format!("{namespace}.{function_name}"),
                    (namespace.clone(), function_name.clone()),
                );
            }
            for (name, def) in report.program.structs.clone() {
                self.imported_struct_modules.entry(name.clone()).or_insert(namespace.clone());
                self.imported_structs.entry(name).or_insert(def);
            }
        }
        self.imported.insert(key, namespace.clone());
        if all {
            self.import_all_module_functions(&namespace, line, column)?;
        }
        Ok(())
    }

    fn run_module_setup(
        &mut self,
        namespace: &str,
        setup: &Function,
        _line: i32,
        _column: i32,
    ) -> Result<(), Diagnostic> {
        let Some(mut module) = self.modules.remove(namespace) else {
            return Ok(());
        };
        let saved_frames = std::mem::replace(&mut self.frames, module.frames);
        let saved_module = self.current_module.replace(namespace.to_string());
        let saved_module_functions =
            std::mem::replace(&mut self.current_module_functions, module.functions.clone());
        let result = self.execute_statements(&setup.statements);
        module.frames = std::mem::replace(&mut self.frames, saved_frames);
        self.current_module = saved_module;
        self.current_module_functions = saved_module_functions;
        let source_display = module.display.clone();
        let source_text = module.source.clone();
        self.modules.insert(namespace.to_string(), module);
        result.map(|_| ()).map_err(|mut error| {
            if error.source_name.is_none() {
                error = error.with_source(source_display, source_text);
            }
            error
        })
    }

    fn import_all_module_functions(
        &mut self,
        namespace: &str,
        line: i32,
        column: i32,
    ) -> Result<(), Diagnostic> {
        let prefix = format!("{namespace}.");
        let imports: Vec<(String, (String, String))> = self
            .module_functions
            .iter()
            .filter(|(qualified, _)| qualified.starts_with(&prefix))
            .filter_map(|(qualified, target)| {
                let name = &qualified[prefix.len()..];
                if name.is_empty() || name.contains('.') {
                    None
                } else {
                    Some((name.to_string(), target.clone()))
                }
            })
            .collect();
        for (name, target) in imports {
            if let Some(source) = self.wildcard_functions.get(&name) {
                if source.0 != target.0 {
                    return Err(Diagnostic::new(
                        format!(
                            "importAll() name conflict for '{name}' between modules '{}' and '{}'",
                            source.0, target.0
                        ),
                        line,
                        column,
                    ));
                }
                continue;
            }
            if self.program.functions.contains_key(&name) {
                return Err(Diagnostic::new(
                    format!("importAll() name conflict for '{name}' with an existing function"),
                    line,
                    column,
                ));
            }
            self.wildcard_functions.insert(name, target);
        }
        Ok(())
    }

    fn load_native_module(
        &mut self,
        path: &str,
        namespace: &str,
        line: i32,
        column: i32,
    ) -> Result<(), Diagnostic> {
        let resolved = crate::module::resolve_native_path(&self.source_directory, path)
            .unwrap_or_else(|| PathBuf::from(path));
        let resolved = crate::module::canonical_path(&resolved);
        let display = crate::module::display_path(&resolved);
        let host = crate::native::LynxerHostApi {
            version: 1,
            context: self as *mut Self as *mut c_void,
            invoke: Some(host_invoke),
            interrupted: Some(host_interrupted),
            program_args: Some(host_program_args),
            blocking: Some(host_blocking),
            request_exit: Some(host_request_exit),
        };
        let module = crate::native::load_with_host(&display, Some(&host))
            .map_err(|error| Diagnostic::new(error, line, column))?;
        let mut module = module;

        // Constants and registered types become namespace fields.
        let mut module_frame = HashMap::new();
        for (name, value) in &module.constants {
            module_frame.insert(
                name.clone(),
                Variable {
                    type_name: "int".to_string(),
                    value: Value::Int(*value),
                    constant: true,
                    alias_of: None,
                    borrow_mutable: false,
                    borrowers: HashSet::new(),
                    moved: false,
                },
            );
        }
        for (name, layout) in &module.types {
            module_frame.insert(
                name.clone(),
                Variable {
                    type_name: "str".to_string(),
                    value: Value::Str(layout.clone()),
                    constant: true,
                    alias_of: None,
                    borrow_mutable: false,
                    borrowers: HashSet::new(),
                    moved: false,
                },
            );
        }
        self.modules.insert(
            namespace.to_string(),
            Module {
                display,
                source: String::new(),
                frames: vec![module_frame],
                functions: HashMap::new(),
                structs: HashMap::new(),
            },
        );
        std::mem::swap(&mut self.native_constants, &mut module.constants);
        std::mem::swap(&mut self.native_types, &mut module.types);
        for (name, (address, signature)) in module.functions {
            self.native_functions
                .insert(format!("{namespace}.{name}"), (address, signature));
        }
        self.libraries.push(module.library);
        Ok(())
    }

    fn call_native_function(
        &mut self,
        address: usize,
        signature: &str,
        arguments: Vec<Value>,
        line: i32,
        column: i32,
    ) -> Result<Value, Diagnostic> {
        let result = crate::ffi::call_native(address, signature, &arguments, line, column)?;
        if let Some(code) = crate::exit_request_should_unwind() {
            return Err(Diagnostic::new("", line, column).with_exit_code(code));
        }
        Ok(result)
    }

    fn read_line(&self, line: i32, column: i32) -> Result<Value, Diagnostic> {
        let mut text = String::new();
        match std::io::stdin().lock().read_line(&mut text) {
            Ok(0) => Err(Diagnostic::new(
                "input(): end of input while reading stdin",
                line,
                column,
            )),
            Ok(_) => {
                if text.ends_with('\n') {
                    text.pop();
                    if text.ends_with('\r') {
                        text.pop();
                    }
                }
                Ok(Value::Str(text))
            }
            Err(_) => Err(Diagnostic::new(
                "input(): unable to read from stdin",
                line,
                column,
            )),
        }
    }
}

fn flush_c_stdio() {
    unsafe extern "C" {
        fn fflush(stream: *mut std::ffi::c_void) -> i32;
    }
    unsafe {
        // Flush all C stdio streams so mixed Rust/C output stays ordered.
        fflush(std::ptr::null_mut());
    }
}

fn statements_contain_break(statements: &[Statement]) -> bool {
    statements.iter().any(|statement| match &statement.kind {
        StatementKind::Break => true,
        StatementKind::If {
            branches,
            else_body,
        } => {
            branches
                .iter()
                .any(|(_, body)| statements_contain_break(body))
                || else_body
                    .as_ref()
                    .is_some_and(|body| statements_contain_break(body))
        }
        StatementKind::While { body, .. }
        | StatementKind::DoWhile { body, .. }
        | StatementKind::Iterate { body, .. }
        | StatementKind::Forever { body }
        | StatementKind::RangeFor { body, .. }
        | StatementKind::For { body, .. } => statements_contain_break(body),
        StatementKind::Switch { cases, .. } => cases
            .iter()
            .any(|case| statements_contain_break(&case.body)),
        StatementKind::Try {
            body,
            catches,
            finally,
        } => {
            statements_contain_break(body)
                || catches
                    .iter()
                    .any(|catch| statements_contain_break(&catch.body))
                || finally
                    .as_ref()
                    .is_some_and(|body| statements_contain_break(body))
        }
        _ => false,
    })
}

fn get_vargroup_field(
    object: &Value,
    path: &[String],
    line: i32,
    column: i32,
) -> Result<Value, Diagnostic> {
    let Some((field_name, remaining)) = path.split_first() else {
        return Ok(object.clone());
    };
    let fields = match object {
        Value::Vargroup(fields) => fields.clone(),
        Value::Struct(record) => record.fields.clone(),
        _ => {
            return Err(Diagnostic::new(
                format!(
                    "value of type '{}' has no field '{field_name}'",
                    object.type_name()
                ),
                line,
                column,
            ));
        }
    };
    let field = fields
        .borrow()
        .iter()
        .find(|(name, _)| name == field_name)
        .map(|(_, field)| field.value.clone())
        .ok_or_else(|| {
            Diagnostic::new(
                format!("vargroup has no field '{field_name}'"),
                line,
                column,
            )
        })?;
    get_vargroup_field(&field, remaining, line, column)
}

fn set_vargroup_field(
    object: &Value,
    path: &[String],
    assigned_type: Option<&str>,
    value: Value,
    line: i32,
    column: i32,
) -> Result<(), Diagnostic> {
    let Some((field_name, remaining)) = path.split_first() else {
        return Err(Diagnostic::new("invalid field assignment", line, column));
    };
    let fields = match object {
        Value::Vargroup(fields) => {
            if assigned_type.is_none() {
                return Err(Diagnostic::new(
                    "Vargroup and legacy class-field assignment requires an explicit type",
                    line,
                    column,
                ));
            }
            fields.clone()
        }
        Value::Struct(record) => record.fields.clone(),
        _ => {
            return Err(Diagnostic::new(
                format!(
                    "value of type '{}' has no field '{field_name}'",
                    object.type_name()
                ),
                line,
                column,
            ));
        }
    };
    if remaining.is_empty() {
        let mut fields = fields.borrow_mut();
        let (_, field) = fields
            .iter_mut()
            .find(|(name, _)| name == field_name)
            .ok_or_else(|| {
                Diagnostic::new(
                    format!("vargroup has no field '{field_name}'"),
                    line,
                    column,
                )
            })?;
        if field.constant {
            return Err(Diagnostic::new(
                format!("Field '{field_name}' of instance '' is const and cannot be changed"),
                line,
                column,
            ));
        }
        if assigned_type.is_some_and(|assigned_type| field.type_name != assigned_type) {
            return Err(Diagnostic::new(
                format!(
                    "Field '{field_name}' of instance '' is declared as '{}' but received a '{}' value",
                    field.type_name,
                    value.type_name()
                ),
                line,
                column,
            ));
        }
        field.value = convert(value, &field.type_name, line, column)?;
        return Ok(());
    }
    let nested = get_vargroup_field(object, std::slice::from_ref(field_name), line, column)?;
    set_vargroup_field(&nested, remaining, assigned_type, value, line, column)
}

fn compound_operator(operator: &str) -> Option<&'static str> {
    match operator {
        "+=" => Some("+"),
        "-=" => Some("-"),
        "*=" => Some("*"),
        "/=" => Some("/"),
        "%=" => Some("%"),
        "**=" => Some("**"),
        "/%=" => Some("/%"),
        _ => None,
    }
}

#[cfg(unix)]
fn as_task_int(value: &Value) -> Option<i64> {
    match value {
        Value::Int(number) => Some(*number),
        Value::UInt64(number) => Some(*number as i64),
        _ => None,
    }
}

fn require_arity(
    arguments: &[Value],
    expected: usize,
    message: &str,
    line: i32,
    column: i32,
) -> Result<(), Diagnostic> {
    if arguments.len() != expected {
        return Err(Diagnostic::new(message, line, column));
    }
    Ok(())
}

/// `strtod`-style prefix parsing used by `intOf`/`floatOf`.
fn parse_loose_double(text: &str) -> Option<f64> {
    let trimmed = text.trim_start();
    let bytes = trimmed.as_bytes();
    if bytes.is_empty() {
        return None;
    }

    let mut index = usize::from(matches!(bytes[0], b'+' | b'-'));
    let negative = bytes.first() == Some(&b'-');
    let rest = &trimmed[index..];
    let lowercase = rest.to_ascii_lowercase();
    if lowercase.starts_with("infinity") || lowercase.starts_with("inf") {
        return Some(if negative {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        });
    }
    if lowercase.starts_with("nan") {
        return Some(f64::NAN);
    }

    if bytes
        .get(index..index + 2)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"0x"))
    {
        index += 2;
        let mut value = 0.0_f64;
        let mut digits = 0;
        while let Some(digit) = bytes.get(index).and_then(|byte| hex_value(*byte)) {
            value = value * 16.0 + f64::from(digit);
            digits += 1;
            index += 1;
        }
        if bytes.get(index) == Some(&b'.') {
            index += 1;
            let mut place = 1.0 / 16.0;
            while let Some(digit) = bytes.get(index).and_then(|byte| hex_value(*byte)) {
                value += f64::from(digit) * place;
                place /= 16.0;
                digits += 1;
                index += 1;
            }
        }
        if digits == 0 {
            return None;
        }
        let mut exponent = 0_i32;
        if matches!(bytes.get(index), Some(b'p' | b'P')) {
            index += 1;
            let exponent_negative = bytes.get(index) == Some(&b'-');
            if matches!(bytes.get(index), Some(b'+' | b'-')) {
                index += 1;
            }
            let exponent_start = index;
            while bytes.get(index).is_some_and(u8::is_ascii_digit) {
                index += 1;
            }
            if exponent_start != index {
                let parsed = trimmed[exponent_start..index]
                    .parse::<i32>()
                    .unwrap_or(i32::MAX);
                exponent = if exponent_negative {
                    parsed.saturating_neg()
                } else {
                    parsed
                };
            }
        }
        let exponent = exponent.clamp(-16_384, 16_384);
        let result = value * 2.0_f64.powi(exponent);
        return Some(if negative { -result } else { result });
    }

    let mut cursor = index;
    let integer_start = cursor;
    while bytes.get(cursor).is_some_and(u8::is_ascii_digit) {
        cursor += 1;
    }
    let mut has_digits = cursor != integer_start;
    if bytes.get(cursor) == Some(&b'.') {
        cursor += 1;
        let fraction_start = cursor;
        while bytes.get(cursor).is_some_and(u8::is_ascii_digit) {
            cursor += 1;
        }
        has_digits |= cursor != fraction_start;
    }
    if !has_digits {
        return None;
    }
    if matches!(bytes.get(cursor), Some(b'e' | b'E')) {
        let exponent_marker = cursor;
        cursor += 1;
        if matches!(bytes.get(cursor), Some(b'+' | b'-')) {
            cursor += 1;
        }
        let exponent_start = cursor;
        while bytes.get(cursor).is_some_and(u8::is_ascii_digit) {
            cursor += 1;
        }
        if exponent_start == cursor {
            cursor = exponent_marker;
        }
    }
    trimmed[..cursor].parse::<f64>().ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
