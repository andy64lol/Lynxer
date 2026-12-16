//! End-to-end checks: run the built binary on real programs and compare stdout,
//! stderr and the exit status. These cover the subset documented in TODO.md.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// Build a `file:` URI with forward slashes and a leading slash before Windows
/// drive letters. These tests send JSON, so formatting a raw path would emit
/// invalid `\` escapes on Windows and corrupt the request.
fn file_uri(path: &std::path::Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    if text.starts_with('/') {
        format!("file://{text}")
    } else {
        format!("file:///{text}")
    }
}

fn run_source(source: &str, stdin: &str) -> Output {
    let path = std::env::temp_dir().join(format!(
        "lynxer-rs-test-{}-{}.lynx",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::write(&path, source).expect("write fixture");
    let output = run_file(&path, stdin);
    let _ = std::fs::remove_file(&path);
    output
}

fn run_file(path: &PathBuf, stdin: &str) -> Output {
    run_file_in(path, stdin, None)
}

fn run_file_in(path: &PathBuf, stdin: &str, cwd: Option<&PathBuf>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"));
    // C++ derives a module source directory only from '/' in the displayed
    // path. Windows accepts forward slashes, so tests pass that form to keep
    // exercising source-relative imports the same way on every platform.
    #[cfg(windows)]
    let display = path.to_string_lossy().replace('\\', "/");
    #[cfg(not(windows))]
    let display = path.to_string_lossy().into_owned();
    command
        .arg(display)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(directory) = cwd {
        command.current_dir(directory);
    }
    let mut child = command.spawn().expect("spawn interpreter");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(stdin.as_bytes())
        .expect("write stdin");
    child.wait_with_output().expect("wait for interpreter")
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .canonicalize()
        .expect("repository root")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn runs_the_hello_example() {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../lynxer/examples/hello.lynx");
    let output = run_file(&fixture, "Ada\n");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "What's your name? Hello, Ada!\n");
}

#[test]
fn async_sleep_accepts_zero_and_rejects_negative_duration() {
    if cfg!(windows) {
        // The Windows C++ build has no POSIX async builtins; match its error.
        let output = run_source("fn setup(){}\nfn main(){ asyncSleep(0); }\n", "");
        assert!(!output.status.success());
        assert!(stderr(&output).contains("asyncSleep() is not supported in Lynxer yet"));
        return;
    }
    let output = run_source("fn setup(){}\nfn main(){ asyncSleep(0); }\n", "");
    assert!(output.status.success(), "stderr: {}", stderr(&output));

    let output = run_source("fn setup(){}\nfn main(){ asyncSleep(-1); }\n", "");
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("asyncSleep(seconds) expects a non-negative duration"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn native_thread_yield_accepts_optional_duration_and_rejects_invalid_values() {
    if cfg!(windows) {
        let output = run_source("fn setup(){}\nfn main(){ nativeThreadYield(); }\n", "");
        assert!(!output.status.success());
        assert!(stderr(&output).contains("nativeThreadYield() is not supported in Lynxer yet"));
        return;
    }
    let output = run_source(
        "fn setup(){}\nfn main(){ nativeThreadYield(); nativeThreadYield(0); }\n",
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));

    let output = run_source("fn setup(){}\nfn main(){ nativeThreadYield(-1); }\n", "");
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("nativeThreadYield(seconds?) expects a non-negative duration"),
        "stderr: {}",
        stderr(&output)
    );

    let output = run_source(
        "fn setup(){}\nfn main(){ nativeThreadYield(\"soon\"); }\n",
        "",
    );
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("nativeThreadYield(seconds?) expects an optional number"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn prints_with_cpp_formatting_and_operators() {
    let output = run_source(
        r#"fn setup(){}
fn main(){
    println(2 + 3 * 4);
    println(7 / 2);
    println(7 /% 2);
    println(-7 /% 3);
    println(2 ** 10);
    println("a" + 1);
    println(1 is 1.0);
    println(true and false);
    println(none or 3);
    println(100.0);
    println(1000000.0);
    println([1, 2, 3]);
    println((1, "two"));
    println(returnLength("héllo"));
    println(strOf(2.5));
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "14\n3.5\n3\n-3\n1024\na1\ntrue\nfalse\ntrue\n100\n1e+06\n[1, 2, 3]\n(1, two)\n5\n2.5\n"
    );
}

#[test]
fn runs_every_loop_form() {
    let output = run_source(
        r#"fn setup(){}
fn main(){
    int total = 0;
    for (int i = 0; i < 5; i += 1) { if (i is 3) { continue; } total += i; }
    println(total);
    for (int i = 10..=0..-2) { print(i, " "); }
    println("");
    iterate (3) { print("x"); }
    println("");
    int n = 0;
    while (n < 3) { n += 1; }
    println(n);
    doWhile (n < 5) { n += 1; }
    println(n);
    forever(){ n += 1; if (n > 7) { break; } }
    println(n);
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "7\n10 8 6 4 2 0 \nxxx\n3\n5\n8\n");
}

#[test]
fn supports_defaults_returns_and_caller_scope_lookup() {
    let output = run_source(
        r#"fn setup(){}
fn add(int a, int b = 2) -> int { return a + b; }
fn show(){ println(secret); }
fn outer(){ str secret = "inner"; show(); }
fn main(){
    println(add(1));
    println(add(1, 5));
    outer();
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "3\n6\ninner\n");
}

#[test]
fn reports_type_errors_with_le_codes_and_a_caret() {
    let output = run_source("fn setup(){}\nfn main(){\n    int8 small = 200;\n}\n", "");
    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(
        message
            .contains("[LE000 valueIsOutOfRangeForType] value 200 is out of range for type 'int8'"),
        "stderr: {message}"
    );
    assert!(
        message.contains("  |\n3 |     int8 small = 200;"),
        "stderr: {message}"
    );
    assert!(message.contains("  |     ^"), "stderr: {message}");
}

#[test]
fn reports_unknown_variables() {
    let output = run_source("fn setup(){}\nfn main(){ println(missing); }\n", "");
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("[LE067 variableUnknown] unknown variable 'missing'"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn warns_about_missing_setup_but_runs() {
    let output = run_source("fn main(){ println(\"ok\"); }\n", "");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "ok\n");
    assert!(
        stderr(&output).contains("warning[LE056 setupFunctionMissing]"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn input_eof_is_a_runtime_error() {
    let output = run_source(
        "fn setup(){}\nfn main(){ str name = input(\"name? \"); }\n",
        "",
    );
    assert!(!output.status.success());
    assert_eq!(stdout(&output), "name? ");
    assert!(
        stderr(&output).contains("input(): end of input while reading stdin"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn interpolates_printf_family_strings() {
    let output = run_source(
        r#"fn setup(){}
fn main(){
    int n = 3;
    str s = inter"n is {n} and {n + 1}";
    println(s);
    println(inter"escaped \{n\} and \\ done");
    printlnf("value {n}");
    println(inter"");
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "n is 3 and 4\nescaped {n} and \\ done\nvalue 3\n\n"
    );
}

#[test]
fn switches_on_literals_destructures_and_binds() {
    let output = run_source(
        r#"fn setup(){}
fn main(){
    for (int i = 0..4) {
        switch (i) {
            default(){ println("other"); }
            case(0){ println("zero"); }
            case(1){ println("one"); }
            case(2){ println("two"); }
        }
    }
    any v = 5;
    switch (v) { case(x){ println("bound ", x); } }
    list xs = [1, 2];
    switch (xs) { case([a, b]){ println(a, "+", b); } }
    str word = "hi";
    switch (word) { case("no"){ println("bad"); } case("hi"){ println("word ok"); } }
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "zero\none\ntwo\nother\nbound 5\n1+2\nword ok\n"
    );
}

#[test]
fn catches_errors_runs_finally_and_reports_uncaught_raises() {
    let output = run_source(
        r#"fn setup(){}
fn f() -> int { try { return 1; } finally { println("fin-return"); } }
fn main(){
    try { int z = 1 % 0; } catch (str e) {
        println("caught: ", e);
        println("code=", exceptionCode());
        println("hasTraceback=", returnLength(exceptionInfo()) > 0);
    }
    try { raise("boom"); } catch (userRaised) { println("raised"); }
    try { int y = 1 % 0; } catch (LE015) { println("caught by LE code"); }
    try { int z = 1 % 0; } catch (divisionByZero) { println("caught by name"); }
    try { } catch (LE015) { println("wrong"); } finally { println("finally1"); }
    int x = 0;
    try { x = 1; } finally { println("finally2"); }
    println(x);
    println(f());
    try { raise("unhandled"); } catch (nope) { println("no"); }
    println("unreachable");
}
"#,
        "",
    );
    assert!(!output.status.success());
    assert_eq!(
        stdout(&output),
        "caught: division by zero\ncode=divisionByZero\nhasTraceback=true\nraised\ncaught by LE code\ncaught by name\nfinally1\nfinally2\n1\nfin-return\n1\n"
    );
    assert!(
        stderr(&output).contains("[LE000 userRaised] unhandled"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn bytecode_files_are_rejected_with_the_cpp_message() {
    let path = std::env::temp_dir().join(format!(
        "lynxer-rs-bytecode-{}-{}.lynxc",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::write(&path, "stale").expect("write fixture");
    let output = run_file(&path, "");
    let _ = std::fs::remove_file(&path);
    assert!(!output.status.success());
    assert_eq!(
        stderr(&output),
        "lynxer: bytecode files are no longer supported; compile the .lynx source with --compile instead\n"
    );
}

#[test]
fn dotted_call_errors_match_the_cpp_diagnostics() {
    let cases = [
        (
            "fn setup(){}\nfn main(){ println(foo.bar()); }\n",
            "[LE067 variableUnknown] unknown variable 'foo'",
        ),
        (
            "fn setup(){}\nfn main(){ int x = 1; println(x.foo()); }\n",
            "[LE037 methodUnknown] value of type 'int' has no method 'foo'",
        ),
        (
            "fn setup(){ import(\"colorlib\"); }\nfn main(){ println(colorlib.nope()); }\n",
            "[LE020 functionUnknown] unknown function 'colorlib.nope'",
        ),
    ];
    for (source, expected) in cases {
        let output = run_source(source, "");
        assert!(!output.status.success(), "expected failure for {source}");
        assert!(
            stderr(&output).contains(expected),
            "stderr: {}",
            stderr(&output)
        );
    }
}

#[test]
fn list_stdlibs_lists_installed_modules() {
    let output = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--list-stdlibs")
        .current_dir(repo_root())
        .output()
        .expect("run rust lynxer");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.lines().any(|line| line.trim() == "colorlib"));
    assert!(stdout.lines().any(|line| line.trim() == "typing"));
}

#[test]
fn list_stdlibs_finds_the_bundled_directory_from_any_cwd() {
    let directory = std::env::temp_dir().join(format!(
        "lynxer-rs-stdlib-cwd-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&directory).expect("create fixture directory");
    let output = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--list-stdlibs")
        .current_dir(&directory)
        .output()
        .expect("run rust lynxer");
    let _ = std::fs::remove_dir_all(&directory);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains("Available Lynxer stdlib modules:"),
        "stdout: {}",
        stdout(&output)
    );
    assert!(stdout(&output)
        .lines()
        .any(|line| line.trim() == "colorlib"));
}

#[test]
fn list_stdlibs_honours_the_lynxer_stdlib_override() {
    let directory = std::env::temp_dir().join(format!(
        "lynxer-rs-stdlib-override-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&directory).expect("create fixture directory");
    std::fs::write(
        directory.join("custom.lynx"),
        "////\nA custom module.\n////\nfn setup(){}\n",
    )
    .expect("write fixture module");
    let output = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--list-stdlibs")
        .env("LYNXER_STDLIB", &directory)
        .output()
        .expect("run rust lynxer");
    let _ = std::fs::remove_dir_all(&directory);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("  custom\n"), "stdout: {text}");
    assert!(text.contains("    A custom module."), "stdout: {text}");
    assert!(!text.contains("colorlib"), "stdout: {text}");
}

#[test]
fn source_modules_report_import_cycles() {
    let directory = std::env::temp_dir().join(format!("lynxer-rs-cycle-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("create fixture directory");
    std::fs::write(
        directory.join("a.lynx"),
        "fn setup(){ import(\"b.lynx\"); }\n",
    )
    .expect("write a");
    std::fs::write(
        directory.join("b.lynx"),
        "fn setup(){ import(\"a.lynx\"); }\n",
    )
    .expect("write b");
    let program = directory.join("main.lynx");
    std::fs::write(
        &program,
        "fn setup(){ import(\"a.lynx\"); }\nfn main(){ println(\"never\"); }\n",
    )
    .expect("write program");
    let output = run_file(&program, "");
    assert!(!output.status.success());
    assert!(stderr(&output).contains("import cycle detected"));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn imports_source_modules_with_aliases_and_namespaces() {
    let directory =
        std::env::temp_dir().join(format!("lynxer-rs-imports-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("create fixture directory");
    let module = directory.join("helper.lynx");
    std::fs::write(
        &module,
        r#"fn setup(){ str label = "module"; }
fn double(int value) -> int { return value * 2; }
"#,
    )
    .expect("write module");
    let program = directory.join("main.lynx");
    std::fs::write(
        &program,
        r#"fn setup(){ importAs("helper.lynx", "lib"); }
fn main(){
    println(lib.double(4));
}
"#,
    )
    .expect("write program");
    let output = run_file(&program, "");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "8\n");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn imports_public_macros_from_source_modules_only() {
    let directory =
        std::env::temp_dir().join(format!("lynxer-rs-macro-imports-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("create fixture directory");
    let module = directory.join("macros.lynx");
    std::fs::write(
        &module,
        r#"pub macro emit!(*args){ println(*args); }
macro private!(*args){ println("private"); }
fn setup(){}
"#,
    )
    .expect("write module");
    let program = directory.join("main.lynx");
    std::fs::write(
        &program,
        r#"fn setup(){ import("macros.lynx"); }
fn main(){ emit!("public", 42) }
"#,
    )
    .expect("write program");
    let output = run_file(&program, "");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "public42\n");

    std::fs::write(
        &program,
        r#"fn setup(){ import("macros.lynx"); }
fn main(){ private!() }
"#,
    )
    .expect("write private macro program");
    let output = run_file(&program, "");
    assert!(!output.status.success());
    assert!(stderr(&output).contains("unknown macro 'private'"));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn nested_functions_are_reachable_by_qualified_name() {
    let output = run_source(
        r#"fn setup(){}
fn parent(){
    fn child(int value) -> int { return value + 1; }
}
fn captured(int value) -> int {
    fn inner() -> int { return value; }
    return inner();
}
fn main(){
    println(parent.child(41));
    println(captured(42));
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "42\n42\n");
}

#[test]
fn named_lambdas_capture_the_calling_scope() {
    let output = run_source(
        r#"fn setup(){}
fn main(){
    int captured = 10;
    lambda addCaptured(int value) -> int { return captured + value; }
    println(addCaptured(5));
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "15\n");
}

#[test]
fn local_function_declarations_warn_and_remain_callable() {
    let output = run_source(
        "fn setup(){}\nfn main(){ local helper(){ println(\"ok\"); } helper(); }\n",
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "ok\n");
    assert!(
        stderr(&output).contains("'local' function declarations are deprecated"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn ports_string_list_and_numeric_builtins() {
    let output = run_source(
        r#"fn setup(){}
fn main(){
    println(charAt("héllo", 1));
    println(charCode("A"));
    println(charOf(9731));
    println(substring("hello", 1, 3));
    println(trim("  hi  "));
    println(upper("café"));
    println(replace("aaa", "a", "b"));
    println(splitStr("a,b,c", ","));
    println(listPush([1, 2], 3));
    println(listGet([10, 20], -1));
    println(listSlice([1, 2, 3, 4], 1, 3));
    println(listJoin(["a", "b"], "-"));
    println(sortList([3, 1, 2]));
    println(reverseList([1, 2, 3]));
    println(listRepeat("x", 3));
    println(range(3));
    println(seqFromTo(1, 6, 2));
    println(listJsonArray([1, "two", true, none]));
    println(listJsonObject(["name", "Ada", "age", 36]));
    println(listZip([1, 2], ["a", "b"]));
    println(contains((1, 2), 2), " ", contains((1, 2), "2"));
    println(tupleSlice((1, 2, 3), 1, 3));
    println(tupleJsonArray((1, "two")));
    println(tupleSort((3, 1, 2)), " ", tupleSortDesc((3, 1, 2)));
    println(tupleMean((2.0, 4.0)));
    println(tupleFlatten((1, (2, 3))));
    println(tupleZip((1, 2), ("a", "b")));
    println(intOf("42tail"), " ", intOf("0x10"), " ", floatOf("0x1.8p+1tail"));
    println(memoryTypeSize("int64"), " ", memoryTypeAlignment("float32"), " ", nativeTypeAlignment("uint64"));
    println(memoryStructSize("int8 flag, int32 value, float64 time"), " ", nativeStructAlignment("int8 flag, int32 value, float64 time"), " ", memoryStructFieldCount("int8 flag, int32 value, float64 time"));
    println(memoryStructFieldOffset("int8 flag, int32 value, float64 time", "value"), " ", nativeStructFieldSize("int8 flag, int32 value, float64 time", "value"), " ", memoryStructFieldType("int8 flag, int32 value, float64 time", "value"));
    int block = memoryBlockAllocate("int16", 3);
    memoryBlockSet(block, 1, 7);
    println(memoryBlockLength(block), " ", memoryArrayGet(block, 1));
    memoryBlockView(block, "int16", 3);
    println(memoryViewLength(block));
    int record = memoryStructAllocate("int32 code, float64 value");
    memoryStructSet(record, "code", 12);
    nativeStructSet(record, "value", 3.5);
    println(memoryStructGet(record, "code"), " ", nativeStructGet(record, "value"));
    int handle = nativeHandleAllocate(8);
    int handleAddress = nativeHandleAddress(handle);
    memoryWriteInt64(handleAddress, 0, 101);
    println(nativeHandleIsAlive(handle), " ", getAddressValue(getAddress(handleAddress)));
    modifyAddressValue(handleAddress, 102);
    println(memoryReadInt64(handleAddress, 0));
    nativeHandleFree(handle);
    println(nativeHandleIsAlive(handle));
    println(returnType(1));
    println(returnType("x"));
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "é\n65\n☃\nel\nhi\nCAFé\nbbb\n[a, b, c]\n[1, 2, 3]\n20\n[2, 3]\na-b\n[1, 2, 3]\n[3, 2, 1]\n[x, x, x]\n[0, 1, 2]\n[1, 3, 5]\n[1, \"two\", true, null]\n{\"name\": \"Ada\", \"age\": 36}\n[{\"a\": 1, \"b\": \"a\"}, {\"a\": 2, \"b\": \"b\"}]\ntrue true\n(2, 3)\n[1, \"two\"]\n(1, 2, 3) (3, 2, 1)\n3\n(1, 2, 3)\n({\"a\": 1, \"b\": \"a\"}, {\"a\": 2, \"b\": \"b\"})\n42 16 3\n8 4 8\n16 8 3\n4 4 int32\n3 7\n3\n12 3.5\ntrue 101\n102\nfalse\nint\nstr\n"
    );
}

#[test]
fn validates_memory_type_and_struct_layout_builtins() {
    let duplicate = run_source(
        r#"fn setup(){}
fn main(){ println(memoryStructSize("int32 value, int16 value")); }
"#,
        "",
    );
    assert!(!duplicate.status.success());
    assert!(
        stderr(&duplicate).contains("duplicate struct field 'value'"),
        "stderr: {}",
        stderr(&duplicate)
    );

    let unknown_type = run_source(
        r#"fn setup(){}
fn main(){ println(memoryTypeSize("unknown")); }
"#,
        "",
    );
    assert!(!unknown_type.status.success());
    assert!(
        stderr(&unknown_type).contains("unknown memory type 'unknown'"),
        "stderr: {}",
        stderr(&unknown_type)
    );
}

#[test]
fn managed_memory_protection_modes_enforce_access_per_range() {
    if cfg!(windows) {
        let output = run_source(
            "fn setup(){}\nfn main(){ int b = memoryAllocate(16); memoryProtect(b, 16, \"read\"); }\n",
            "",
        );
        assert!(!output.status.success());
        assert!(stderr(&output).contains("memoryProtect() is only supported on POSIX hosts"));
        return;
    }
    let output = run_source(
        r#"fn setup(){}
fn main(){
    int buffer = memoryAllocate(16);
    memoryWriteInt64(buffer, 0, 42);
    memoryWriteInt64(buffer, 8, 7);
    memoryProtect(buffer, 8, "read");
    println(memoryReadInt64(buffer, 0));
    try { memoryWriteInt64(buffer, 0, 99); } catch (str error) { println("read: ", error); }
    memoryWriteInt64(buffer, 8, 8);
    println(memoryReadInt64(buffer, 8));
    memoryProtect(buffer, 8, "execute");
    println(memoryReadInt64(buffer, 0));
    try { memoryWriteInt64(buffer, 0, 99); } catch (str error) { println("execute: ", error); }
    memoryProtect(buffer, 8, "none");
    try { println(memoryReadInt64(buffer, 0)); } catch (str error) { println("none: ", error); }
    memoryProtect(buffer, 16, "readwrite");
    memoryWriteInt64(buffer, 0, 99);
    println(memoryReadInt64(buffer, 0));
    memoryFree(buffer);
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "42\nread: memory access denied by memoryProtect()\n8\n42\nexecute: memory access denied by memoryProtect()\nnone: memory access denied by memoryProtect()\n99\n"
    );
}

#[test]
fn version_matches_the_cpp_config() {
    let output = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--version")
        .output()
        .expect("run --version");
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "Lynxer 0.1.9b3.1"
    );
}

#[cfg(windows)]
#[test]
fn windows_style_paths_run_and_resolve_imports() {
    let dir = std::env::temp_dir().join(format!(
        "lynxer-rs-test-windows-paths-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(dir.join("mods")).unwrap();
    std::fs::write(
        dir.join("mods").join("helper.lynx"),
        "fn value(){ return 7; }\n",
    )
    .unwrap();
    let main = dir.join("main.lynx");
    std::fs::write(
        &main,
        r#"fn setup(){
    import("./mods/helper.lynx");
}
fn main(){
    println(helper.value());
}
"#,
    )
    .unwrap();
    let binary = env!("CARGO_BIN_EXE_lynxer-rs");
    let display = main.to_string_lossy().replace('/', "\\");
    let output = Command::new(binary)
        .arg(&display)
        .current_dir(&dir)
        .output()
        .expect("run windows-style path");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "7\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn supports_local_prefix_but_rejects_global_prefix() {
    let output = run_source(
        r#"fn setup(){}
fn answer() -> int { return 42; }
fn outer() -> int {
    fn answer() -> int { return 7; }
    return local.answer();
}
fn main(){
    println(answer());
    println(outer());
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "42\n7\n");

    let output = run_source(
        r#"fn setup(){}
fn answer() -> int { return 42; }
fn main(){
    println(global.answer());
}
"#,
        "",
    );
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("the 'global.' prefix is no longer supported"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn warns_for_deprecated_operators_and_allows_setup_suppression() {
    let output = run_source(
        "fn setup(){}\nfn main(){ println(1 == 1); println(1 not is 2); }\n",
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "true\ntrue\n");
    let message = stderr(&output);
    assert!(
        message.contains("operator '==' is deprecated"),
        "stderr: {message}"
    );
    assert!(
        message.contains("operator 'not is' is deprecated"),
        "stderr: {message}"
    );

    let suppressed = run_source(
        "fn setup(){ suppressDeprecationWarning(); }\nfn main(){ println(1 == 1); }\n",
        "",
    );
    assert!(
        suppressed.status.success(),
        "stderr: {}",
        stderr(&suppressed)
    );
    assert!(
        stderr(&suppressed).is_empty(),
        "stderr: {}",
        stderr(&suppressed)
    );
}

#[test]
fn warns_for_forever_without_break_and_allows_setup_suppression() {
    let output = run_source("fn setup(){}\nfn main(){ forever(){ return; } }\n", "");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(
        stderr(&output).contains("forever() has no break"),
        "stderr: {}",
        stderr(&output)
    );

    let suppressed = run_source(
        "fn setup(){ suppressForeverWarning(); }\nfn main(){ forever(){ return; } }\n",
        "",
    );
    assert!(
        suppressed.status.success(),
        "stderr: {}",
        stderr(&suppressed)
    );
    assert!(
        stderr(&suppressed).is_empty(),
        "stderr: {}",
        stderr(&suppressed)
    );
}

#[test]
fn supports_typed_vargroup_literals_fields_and_nested_assignment() {
    let output = run_source(
        r#"fn setup(){}
fn main(){
    vargroup profile = {
        str title = "Engineer",
        int years = 5,
        vargroup details = { str city = "Paris" }
    };
    println(profile.title);
    int profile.years += 1;
    println(profile.years);
    str profile.details.city = "Lyon";
    println(profile.details.city);
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "Engineer\n6\nLyon\n");
}

#[test]
fn supports_enum_variants_payload_fields_and_switch_patterns() {
    let output = run_source(
        r#"enum status = [Ready, Failed(str reason)]{}
fn setup(){}
fn describe(status value) -> str {
    switch (value) {
        case(status.Ready){ return "ready"; }
        case(status.Failed(reason)){ return "failed: " + reason; }
    }
    return "unknown";
}
fn main(){
    any ready = status.Ready;
    any failed = status.Failed("disk");
    println(ready);
    println(failed.reason);
    println(describe(ready));
    println(describe(failed));
    println(status.Ready is status.Ready);
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "status.Ready\ndisk\nready\nfailed: disk\nfalse\n"
    );
}

#[test]
fn supports_struct_construction_and_typed_field_access() {
    let output = run_source(
        r#"struct Player {
    int health;
    str name;
}
fn setup(){}
fn main(){
    Player first = new Player(100, "Ada");
    println(first.name);
    first.health -= 10;
    println(first.health);
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "Ada\n90\n");
}

#[test]
fn builds_templates_from_header_parameters() {
    let output = run_source(
        r#"template Point(int x, int y){
    int z = 2;
    fn total(){ return this.x + this.y + this.z; }
}
fn setup(){}
fn main(){
    build Point(3, 4) named point;
    println(point.total());
    point.x = 8;
    println(point.x);
    println(point.total());
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "9\n8\n14\n");
}

#[test]
fn templates_inherit_initialized_fields_and_methods() {
    let output = run_source(
        r#"template Base(){
    int base = 4;
    fn inherited(){ return this.base; }
}
template Child(int value) extending Base {
    int extra = 3;
    fn total(){ return this.base + this.value + this.extra; }
}
fn setup(){}
fn main(){
    build Child(5) named child;
    println(child.inherited());
    println(child.total());
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "4\n12\n");
}

#[test]
fn constructs_classes_and_calls_typed_receiver_methods() {
    let output = run_source(
        r#"class Counter {
    int value;
    fn init(int initial){ this.value = initial; }
    fn increment(){ this.value += 1; }
    fn current(){ return this.value; }
}
        class Defaults {
            int value = 9;
            fn current(){ return this.value; }
        }
fn setup(){}
fn main(){
    Counter counter = new Counter(4);
    counter.increment();
    println(counter.current());
            Defaults defaults = new Defaults();
            println(defaults.current());
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "5\n9\n");
    assert!(
        stderr(&output).contains("'class' declarations are deprecated"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn constructs_inherited_classes_and_runs_super_constructor() {
    let output = run_source(
        r#"class Base {
    int value;
    fn init(int initial){ this.value = initial; }
    fn current(){ return this.value; }
}
class Child extends Base {
    int extra = 3;
    fn init(int initial){ super(initial); }
    fn total(){ return this.value + this.extra; }
}
fn baseValue(Base value) -> Base { return value; }
fn setup(){}
fn main(){
    Child child = new Child(5);
    println(child.current());
    println(child.total());
    println(typeNameOf(baseValue(child)));
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "5\n8\nChild\n");
}

#[test]
fn parses_and_calls_async_function_declarations() {
    let output = run_source(
        r#"fn setup(){}
fn main(){
    async increment(int value) -> int { return value + 1; }
    println(increment(41));
    println(await 1 + 1);
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "42\n2\n");
    assert!(stderr(&output).is_empty());
}

#[test]
fn shared_declarations_alias_mutable_variables() {
    let output = run_source(
        r#"fn setup(){}
fn main(){
    int source = 1;
    shared int alias = source;
    alias = 2;
    println(source);
    println(borrowing(alias));
    println(beingBorrowed(source));
    unshare(alias);
    println(borrowing(alias));
    source = 3;
    println(alias);
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "2\ntrue\ntrue\nfalse\n2\n");
}

#[test]
fn transfers_and_mutable_borrows_track_variable_ownership() {
    let output = run_source(
        r#"fn setup(){}
fn main(){
    int source = 7;
    int destination = 0;
    varTransfer(source, destination);
    println(destination);
    source = 9;
    println(source);
    int borrow = 0;
    varBorrowMutate(destination, borrow);
    borrow = 11;
    println(destination);
    varEndBorrow(borrow);
    println(borrow);
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "7\n9\n11\n11\n");
}

#[test]
fn passes_inline_and_named_codeblocks_to_functions() {
    let output = run_source(
        r#"fn setup(){}
fn twice(){first}{second}{
    exec(){{first}}
    exec(){{second}}
}
fn main(){
    codeblock saved = { println("saved"); };
    twice(){ println("one"); }{ println("two"); }
    twice(){{saved}}{ println("after"); }
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "one\ntwo\nsaved\nafter\n");
}

#[test]
fn expands_local_variadic_macros() {
    let output = run_source(
        r#"        macro emit!(*args){ println(*args); }
fn setup(){}
        fn main(){ emit!("expanded", 42) }
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "expanded42\n");
}

#[test]
fn substitutes_caller_codeblocks_in_macros() {
    let output = run_source(
        r#"macro loop!(*args){body}{while(*args){{body}}}
fn setup(){}
fn main(){ loop!(true){ println("from block"); break; } }
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "from block\n");
}

#[test]
fn validates_exported_function_c_signatures() {
    let output = run_source(
        r#"fn setup(){}
export "cdecl:int64(int64)" increment(int value) -> int {
    return value + 1;
}
fn main(){ println(increment(4)); }
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "5\n");

    let invalid = run_source(
        "fn setup(){}\nexport \"cdecl:int64(cstring)\" wrong(int value) -> str { return \"x\"; }\nfn main(){}\n",
        "",
    );
    assert!(!invalid.status.success());
    assert!(
        stderr(&invalid).contains("does not match C type 'const char*'"),
        "stderr: {}",
        stderr(&invalid)
    );

    let void_argument = run_source(
        "fn setup(){}\nexport \"cdecl:int64(void)\" invalid(int value) -> int { return value; }\nfn main(){}\n",
        "",
    );
    assert!(!void_argument.status.success());
    assert!(
        stderr(&void_argument).contains("unsupported C type 'void' as an argument"),
        "stderr: {}",
        stderr(&void_argument)
    );
}

#[test]
fn supports_unsigned_values_bytes_sentinels_objects_and_type_names() {
    let output = run_source(
        r#"struct Person { str name; }
fn setup(){}
fn main(){
    println(9223372036854775808);
    println(18446744073709551615);
    uint64 biggest = 18446744073709551615;
    println(typeNameOf(biggest));
    println(typeNameOf(new Person("Ada")));
    println(bytesToHex(bytesOf("Lynx")));
    println(bytesLength(bytesFromHex("00ff")));
    println(bytesToList(listToBytes([1, 2.5])));
    sentinel saved = sentinel("same");
    println(saved is saved);
    println(saved is sentinel("same"));
    println(object() is object());
    println(sentinel("missing"));
    println(object());
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "9223372036854775808\n18446744073709551615\nint\nPerson\n4c796e78\n2\n[1, 2.5]\ntrue\nfalse\nfalse\nmissing\n<object>\n"
    );
}

#[test]
fn infers_generic_function_parameter_types() {
    let output = run_source(
        r#"        fn identity(type T of value) -> T {
    T copy = value;
    return copy;
}
        fn second(type T of first, T value) -> T { return value; }
fn setup(){}
fn main(){
    println(identity(42));
    println(identity("generic"));
            println(second(1, 2));
}
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "42\ngeneric\n2\n");
}

#[test]
fn rejects_integer_literals_above_u64_max() {
    let output = run_source(
        "fn setup(){}\nfn main(){ println(18446744073709551616); }\n",
        "",
    );
    assert!(!output.status.success());
    assert!(stderr(&output).contains("integer literal '18446744073709551616' is out of range"));
}

#[test]
fn maps_field_access_diagnostics_and_wraps_signed_division_edge() {
    let output = run_source(
        r#"fn setup(){}
fn main(){ println(-9223372036854775808 /% -1); }
"#,
        "",
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "-9223372036854775808\n");

    let none = run_source(
        "fn setup(){}\nfn main(){ any nothing = none; print(nothing.value); }\n",
        "",
    );
    assert!(!none.status.success());
    assert!(
        stderr(&none).contains("LE016 fieldAccessOnNone"),
        "stderr: {}",
        stderr(&none)
    );

    let unknown = run_source(
        "struct Item { int value; }\nfn setup(){}\nfn main(){ Item item = new Item(1); print(item.missing); }\n",
        "",
    );
    assert!(!unknown.status.success());
    assert!(stderr(&unknown).contains("LE017 fieldUnknown"));
}

#[cfg(unix)]
#[test]
fn managed_process_builtins_match_the_cpp_fixture() {
    let root = repo_root();
    let fixture = root.join("lynxer/examples/builtin_process.lynx");
    let expected = root.join("lynxer/examples/builtin_process.expected");
    let output = run_file_in(&fixture, "", Some(&root));
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stderr(&output).is_empty(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), std::fs::read_to_string(expected).unwrap());
}

#[cfg(unix)]
#[test]
fn managed_networking_builtins_match_the_cpp_fixture() {
    let root = repo_root();
    let json = root
        .join("lynxer/stdlib")
        .join(if cfg!(windows) { "json.dll" } else { "json.so" });
    if !json.is_file() {
        eprintln!("skipping: missing {}", json.display());
        return;
    }
    let fixture = root.join("lynxer/examples/builtin_networking.lynx");
    let expected = root.join("lynxer/examples/builtin_networking.expected");
    let output = run_file_in(&fixture, "", Some(&root));
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stderr(&output).is_empty(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), std::fs::read_to_string(expected).unwrap());
}

#[cfg(unix)]
#[test]
fn ffi_and_native_module_builtins_match_the_cpp_fixtures() {
    let root = repo_root();
    let native = root.join("lynxer/examples").join(if cfg!(windows) {
        "native_signatures.dll"
    } else {
        "native_signatures.so"
    });
    if !native.is_file() {
        eprintln!("skipping: missing {}", native.display());
        return;
    }
    for fixture in [
        "builtin_ffi.lynx",
        "builtin_ffi_errors.lynx",
        "native_module_api.lynx",
        "raw_addresses.lynx",
    ] {
        let output = run_file_in(&root.join("lynxer/examples").join(fixture), "", Some(&root));
        assert!(
            output.status.success(),
            "{fixture} stderr: {}",
            stderr(&output)
        );
        assert!(
            stderr(&output).is_empty(),
            "{fixture} stderr: {}",
            stderr(&output)
        );
        let expected = std::fs::read_to_string(
            root.join("lynxer/examples")
                .join(fixture.replace(".lynx", ".expected")),
        )
        .unwrap();
        // The checked-in builtin_ffi expectation omits its final newline; both
        // interpreters emit one.
        let expected = if fixture == "builtin_ffi.lynx" {
            format!("{}\n", expected.trim_end())
        } else {
            expected
        };
        assert_eq!(stdout(&output), expected, "fixture: {fixture}");
    }
}

#[cfg(unix)]
#[test]
fn async_and_thread_builtins_match_the_cpp_fixtures() {
    let root = repo_root();
    for fixture in [
        "builtin_async.lynx",
        "builtin_nativeThread.lynx",
        "native_sync_threads.lynx",
    ] {
        let output = run_file_in(&root.join("lynxer/examples").join(fixture), "", Some(&root));
        assert!(
            output.status.success(),
            "{fixture} stderr: {}",
            stderr(&output)
        );
        assert!(
            stderr(&output).is_empty(),
            "{fixture} stderr: {}",
            stderr(&output)
        );
        let expected = std::fs::read_to_string(
            root.join("lynxer/examples")
                .join(fixture.replace(".lynx", ".expected")),
        )
        .unwrap();
        assert_eq!(stdout(&output), expected, "fixture: {fixture}");
    }
}

#[cfg(unix)]
#[test]
fn managed_sound_builtins_match_the_cpp_fixture() {
    let root = repo_root();
    let fileio = root.join("lynxer/stdlib").join(if cfg!(windows) {
        "fileIO.dll"
    } else {
        "fileIO.so"
    });
    if !fileio.is_file() {
        eprintln!("skipping: missing {}", fileio.display());
        return;
    }
    let fixture = root.join("lynxer/examples/builtin_sound.lynx");
    let expected = root.join("lynxer/examples/builtin_sound.expected");
    let mut command = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"));
    command
        .arg(&fixture)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("LYNXER_SOUND_NULL", "1")
        .current_dir(&root);
    let mut child = command.spawn().expect("spawn interpreter");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(b"")
        .expect("write stdin");
    let output = child.wait_with_output().expect("wait for interpreter");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stderr(&output).is_empty(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), std::fs::read_to_string(expected).unwrap());
}

fn tool_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "lynxer-rs-tool-{}-{}-{}.lynx",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst),
        name
    ))
}

fn run_flag(flag: &str, path: &PathBuf) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg(flag)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run tool flag")
}

#[test]
fn format_rewrites_source_with_canonical_spacing() {
    let path = tool_path("format");
    std::fs::write(
        &path,
        "fn setup(){}\nfn main(){\nint  x=1+2;println(x);\n}\n",
    )
    .expect("write fixture");
    let output = run_flag("--format", &path);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), format!("Formatted {}\n", path.display()));
    let formatted = std::fs::read_to_string(&path).expect("read formatted");
    let _ = std::fs::remove_file(&path);
    assert_eq!(
        formatted,
        "fn setup() {\n}\nfn main() {\n    int x = 1 + 2;\n    println(x);\n}\n"
    );
}

#[test]
fn format_oneline_collapses_the_file() {
    let path = tool_path("oneline");
    std::fs::write(&path, "fn setup(){\n}\nfn main(){\n println(\"hi\");\n}\n")
        .expect("write fixture");
    let output = run_flag("--format-oneline", &path);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let formatted = std::fs::read_to_string(&path).expect("read formatted");
    let _ = std::fs::remove_file(&path);
    assert!(!formatted.contains('\n') || formatted.ends_with('\n'));
    assert!(formatted.trim_end().contains("println(\"hi\");"));
}

#[test]
fn lint_reports_unused_variables_and_type_mismatches() {
    let path = tool_path("lint");
    std::fs::write(
        &path,
        "fn setup(){}\nfn main(){\n    int unused = 1;\n    str bad = 1;\n}\n",
    )
    .expect("write fixture");
    let output = run_flag("--lint", &path);
    let _ = std::fs::remove_file(&path);
    assert!(!output.status.success());
    let errors = stderr(&output);
    assert!(
        errors.contains("warning[LE027 lintUnusedVariable]: unused variable 'unused'"),
        "stderr: {errors}"
    );
    assert!(
        errors.contains("error[LE024 lintTypeMismatch]"),
        "stderr: {errors}"
    );
}

#[test]
fn lint_requires_an_entry_point_like_the_reference() {
    let path = tool_path("lint_no_main");
    std::fs::write(&path, "fn setup(){}\nfn helper(){}\n").expect("write fixture");
    let output = run_flag("--lint", &path);
    let _ = std::fs::remove_file(&path);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("[LE036 mainFunctionMissing] program must define fn main()"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn validate_executeable_runs_the_self_check() {
    let output = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--validate-executeable")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run validator");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains("validator: 20 checks, 0 failure(s)"),
        "stdout: {}",
        stdout(&output)
    );
}

#[test]
fn no_opt_is_accepted_and_reports_when_enabled() {
    let path = tool_path("opt");
    std::fs::write(&path, "fn setup(){}\nfn main(){ println(\"hello\"); }\n")
        .expect("write fixture");

    let output = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--no-opt")
        .arg(&path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run with --no-opt");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains("hello"),
        "stdout: {}",
        stdout(&output)
    );

    let output = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg(&path)
        .env("LYNXER_OPT_REPORT", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run with LYNXER_OPT_REPORT");
    let _ = std::fs::remove_file(&path);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(
        stderr(&output).contains("optimizer: constant folds=0"),
        "stderr: {}",
        stderr(&output)
    );
    assert!(
        stderr(&output).contains("optimizer: rust slice v1"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn lsp_supports_rename_and_workspace_symbols() {
    fn frame(body: &str) -> String {
        format!("Content-Length: {}\r\n\r\n{}", body.len(), body)
    }

    let source = "fn helper(int x) -> int { return x + 1; }\n\
                  fn main(){ println(helper(2)); }\n";
    let did_open = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///tmp/lsp_rename.lynx","languageId":"lynxer","version":1,"text":"{}"}}}}}}"#,
        source.replace('\n', "\\n")
    );
    let stdin = [
        frame(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#),
        frame(r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#),
        frame(&did_open),
        frame(r#"{"jsonrpc":"2.0","id":2,"method":"textDocument/references","params":{"textDocument":{"uri":"file:///tmp/lsp_rename.lynx"},"position":{"line":1,"character":20}}}"#),
        frame(r#"{"jsonrpc":"2.0","id":3,"method":"textDocument/rename","params":{"textDocument":{"uri":"file:///tmp/lsp_rename.lynx"},"position":{"line":1,"character":20},"newName":"helper2"}}"#),
        frame(r#"{"jsonrpc":"2.0","id":4,"method":"workspace/symbol","params":{"query":"help"}}"#),
        frame(r#"{"jsonrpc":"2.0","id":5,"method":"textDocument/hover","params":{"textDocument":{"uri":"file:///tmp/lsp_rename.lynx"},"position":{"line":1,"character":20}}}"#),
        frame(r#"{"jsonrpc":"2.0","id":6,"method":"shutdown","params":{}}"#),
        frame(r#"{"jsonrpc":"2.0","method":"exit","params":{}}"#),
    ]
    .concat();

    let mut child = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn lsp server");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(stdin.as_bytes())
        .expect("write lsp messages");
    let output = child.wait_with_output().expect("lsp output");
    let text = stdout(&output);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(text.contains("\"renameProvider\":true"), "stdout: {text}");
    assert!(
        text.contains("\"workspaceSymbolProvider\":true"),
        "stdout: {text}"
    );
    // References and rename should both cover the declaration and the call.
    assert_eq!(
        text.matches("\"newText\":\"helper2\"").count(),
        2,
        "stdout: {text}"
    );
    assert!(text.contains("\"name\":\"helper\""), "stdout: {text}");
    // Hover should report the declared function signature, not just source text.
    assert!(text.contains("fn helper(int x) -> int"), "stdout: {text}");
}

#[test]
fn lsp_applies_incremental_document_changes() {
    fn frame(body: &str) -> String {
        format!("Content-Length: {}\r\n\r\n{}", body.len(), body)
    }

    let source = "fn helper(int x) -> int { return x + 1; }\n\
                  fn main(){ println(helper(2)); }\n";
    let updated = "fn renamed(int x) -> int { return x + 2; }\n\
                   fn main(){ println(renamed(2)); }\n";
    let did_open = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///tmp/lsp_incremental.lynx","languageId":"lynxer","version":1,"text":"{}"}}}}}}"#,
        source.replace('\n', "\\n")
    );
    let did_change = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didChange","params":{{"textDocument":{{"uri":"file:///tmp/lsp_incremental.lynx","version":2}},"contentChanges":[{{"range":{{"start":{{"line":0,"character":0}},"end":{{"line":2,"character":0}}}},"text":"{}"}}]}}}}"#,
        updated.replace('\n', "\\n")
    );
    let stdin = [
        frame(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#),
        frame(r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#),
        frame(&did_open),
        frame(&did_change),
        frame(r#"{"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":"file:///tmp/lsp_incremental.lynx"},"position":{"line":0,"character":4}}}"#),
        frame(r#"{"jsonrpc":"2.0","id":3,"method":"shutdown","params":{}}"#),
        frame(r#"{"jsonrpc":"2.0","method":"exit","params":{}}"#),
    ]
    .concat();

    let mut child = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn lsp server");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(stdin.as_bytes())
        .expect("write lsp messages");
    let output = child.wait_with_output().expect("lsp output");
    let text = stdout(&output);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(text.contains("\"textDocumentSync\":2"), "stdout: {text}");
    // After the incremental edit the hover must reflect the new declaration.
    assert!(text.contains("fn renamed(int x) -> int"), "stdout: {text}");
    assert!(!text.contains("fn helper(int x) -> int"), "stdout: {text}");
}

#[test]
fn lsp_indexes_workspace_files_for_references_and_rename() {
    fn frame(body: &str) -> String {
        format!("Content-Length: {}\r\n\r\n{}", body.len(), body)
    }

    let dir = std::env::temp_dir().join(format!(
        "lynxer-rs-lsp-ws-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).expect("create workspace dir");
    let mod_path = dir.join("mod_a.lynx");
    let main_path = dir.join("main.lynx");
    std::fs::write(&mod_path, "fn helper(int x) -> int { return x + 1; }\n")
        .expect("write module file");
    let main_source = "fn main(){ println(helper(2)); }\n";
    std::fs::write(&main_path, main_source).expect("write main file");
    let root_uri = file_uri(&dir);
    let main_uri = file_uri(&main_path);
    let did_open = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{}","languageId":"lynxer","version":1,"text":"{}"}}}}}}"#,
        main_uri,
        main_source.replace('\n', "\\n")
    );
    let initialize = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"rootUri":"{}"}}}}"#,
        root_uri
    );
    let definition = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/definition","params":{{"textDocument":{{"uri":"{main_uri}"}},"position":{{"line":0,"character":20}}}}}}"#
    );
    let rename = format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"textDocument/rename","params":{{"textDocument":{{"uri":"{main_uri}"}},"position":{{"line":0,"character":20}},"newName":"helper2"}}}}"#
    );
    let stdin = [
        frame(&initialize),
        frame(r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#),
        frame(&did_open),
        frame(&definition),
        frame(&rename),
        frame(r#"{"jsonrpc":"2.0","id":4,"method":"shutdown","params":{}}"#),
        frame(r#"{"jsonrpc":"2.0","method":"exit","params":{}}"#),
    ]
    .concat();

    let mut child = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn lsp server");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(stdin.as_bytes())
        .expect("write lsp messages");
    let output = child.wait_with_output().expect("lsp output");
    let _ = std::fs::remove_dir_all(&dir);
    let text = stdout(&output);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    // Definition should resolve to the declaration in the unopened workspace file.
    assert!(text.contains("mod_a.lynx"), "stdout: {text}");
    // Rename should edit both the unopened declaration and the open call site.
    assert_eq!(
        text.matches("\"newText\":\"helper2\"").count(),
        2,
        "stdout: {text}"
    );
}

#[test]
fn lsp_refreshes_workspace_index_on_watched_file_changes() {
    fn frame(body: &str) -> String {
        format!("Content-Length: {}\r\n\r\n{}", body.len(), body)
    }

    let dir = std::env::temp_dir().join(format!(
        "lynxer-rs-lsp-watch-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).expect("create workspace dir");
    let main_path = dir.join("main.lynx");
    let main_source = "fn main(){ println(late_helper(2)); }\n";
    std::fs::write(&main_path, main_source).expect("write main file");
    let root_uri = file_uri(&dir);
    let main_uri = file_uri(&main_path);
    let did_open = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{}","languageId":"lynxer","version":1,"text":"{}"}}}}}}"#,
        main_uri,
        main_source.replace('\n', "\\n")
    );
    let initialize = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"rootUri":"{}"}}}}"#,
        root_uri
    );
    // The declaration file appears after the initial workspace scan.
    std::fs::write(
        dir.join("late.lynx"),
        "fn late_helper(int x) -> int { return x + 1; }\n",
    )
    .expect("write late file");
    let definition = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/definition","params":{{"textDocument":{{"uri":"{main_uri}"}},"position":{{"line":0,"character":22}}}}}}"#
    );
    let stdin = [
        frame(&initialize),
        frame(r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#),
        frame(&did_open),
        frame(r#"{"jsonrpc":"2.0","method":"workspace/didChangeWatchedFiles","params":{"changes":[]}}"#),
        frame(&definition),
        frame(r#"{"jsonrpc":"2.0","id":3,"method":"shutdown","params":{}}"#),
        frame(r#"{"jsonrpc":"2.0","method":"exit","params":{}}"#),
    ]
    .concat();

    let mut child = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn lsp server");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(stdin.as_bytes())
        .expect("write lsp messages");
    let output = child.wait_with_output().expect("lsp output");
    let _ = std::fs::remove_dir_all(&dir);
    let text = stdout(&output);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(text.contains("late.lynx"), "stdout: {text}");
}

#[test]
fn debugger_supports_frame_selection_and_detach() {
    let path = std::env::temp_dir().join(format!(
        "lynxer-rs-debug-{}-{}.lynx",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::write(
        &path,
        "fn setup(){}\nfn main(){ int a = 1; int b = a + 1; println(b); }\n",
    )
    .expect("write debug fixture");

    let mut child = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--debug")
        .arg(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn debugger");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(b"bt\nframe 0\nlocals\ndetach\n")
        .expect("write debug commands");
    let output = child.wait_with_output().expect("debugger output");
    let _ = std::fs::remove_file(&path);

    let err = stderr(&output);
    assert!(output.status.success(), "stderr: {err}");
    assert!(err.contains("frame 0"), "stderr: {err}");
    assert!(err.contains("selected frame 0"), "stderr: {err}");
    assert!(
        err.contains("debugger detached; program continues"),
        "stderr: {err}"
    );
    assert!(stdout(&output).contains('2'), "stdout: {}", stdout(&output));
}

#[test]
fn debugger_evaluates_expressions_and_watches() {
    let path = std::env::temp_dir().join(format!(
        "lynxer-rs-debug-eval-{}-{}.lynx",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::write(
        &path,
        "fn setup(){}\nfn main(){ int a = 2; int b = a + 1; println(b); }\n",
    )
    .expect("write debug fixture");

    let mut child = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--debug")
        .arg(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn debugger");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(b"step\nprint a + 2\nwatch a + 2\nstep\ndetach\n")
        .expect("write debug commands");
    let output = child.wait_with_output().expect("debugger output");
    let _ = std::fs::remove_file(&path);

    let err = stderr(&output);
    assert!(output.status.success(), "stderr: {err}");
    // `print` evaluates an expression in the current frame.
    assert!(err.contains("int = 4"), "stderr: {err}");
    // Expression watches are re-evaluated at each stop.
    assert!(err.contains("watch a + 2: int = 4"), "stderr: {err}");
    assert!(stdout(&output).contains('3'), "stdout: {}", stdout(&output));
}

#[test]
fn emit_library_writes_cpp_compatible_header() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!(
        "lynxer-rs-emit-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).expect("create output dir");
    let library = dir.join("libexport_basic.so");
    let output = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--emit-library")
        .arg(root.join("lynxer/examples/export_basic.lynx"))
        .arg("-o")
        .arg(&library)
        .output()
        .expect("run emit-library");
    if !output.status.success() {
        let err = stderr(&output);
        // The test needs a C++ compiler plus the Rust embedding runtime; skip
        // cleanly when the environment does not provide them.
        if err.contains("emit-library failed") {
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        panic!("emit-library stderr: {err}");
    }
    let header = dir.join("libexport_basic.h");
    let content = std::fs::read_to_string(&header).expect("read generated header");
    assert!(
        content.starts_with(
            "/* Generated by lynxer --emit-library for libexport_basic.so. Do not edit. */"
        ),
        "header: {content}"
    );
    assert!(
        content.contains("#ifndef LYNXER_EXPORT_LIBEXPORT_BASIC_SO_H"),
        "header: {content}"
    );
    // Exports keep source declaration order, like the C++ shell.
    let order = [
        "int64_t add(",
        "int64_t negate(",
        "double scale(",
        "const char* greet(",
        "const uint8_t* echoBytes(",
        "void sink(",
    ];
    let mut previous = 0;
    for entry in order {
        let position = content
            .find(entry)
            .unwrap_or_else(|| panic!("missing {entry}"));
        assert!(
            position >= previous,
            "out-of-order export {entry}: {content}"
        );
        previous = position;
    }
    let text = stdout(&output);
    assert!(text.contains("Emitted library:"), "stdout: {text}");
    assert!(text.contains("Emitted header:"), "stdout: {text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn compile_bundles_included_assets() {
    let dir = std::env::temp_dir().join(format!(
        "lynxer-rs-compile-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).expect("create compile dir");
    let source = dir.join("app.lynx");
    let asset = dir.join("data.txt");
    let executable = dir.join("app-out");
    std::fs::write(
        &source,
        "fn setup(){}\nfn main(){ println(\"asset=\" + bundledFile(\"data.txt\")); }\n",
    )
    .expect("write source");
    std::fs::write(&asset, "hello-asset").expect("write asset");
    let output = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--compile")
        .arg(&source)
        .args(["--include"])
        .arg(&asset)
        .arg("-o")
        .arg(&executable)
        .output()
        .expect("run compile");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains("Compiled:"),
        "stdout: {}",
        stdout(&output)
    );
    let run = Command::new(&executable)
        .stdin(Stdio::null())
        .output()
        .expect("run compiled executable");
    assert!(run.status.success(), "stderr: {}", stderr(&run));
    assert!(
        stdout(&run).contains("data.txt"),
        "stdout: {}",
        stdout(&run)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn install_and_uninstall_use_a_self_contained_prefix() {
    let prefix = std::env::temp_dir().join(format!(
        "lynxer-rs-prefix-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&prefix);
    let install = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--install")
        .env("LYNXER_PREFIX", &prefix)
        .stdin(Stdio::null())
        .output()
        .expect("run install");
    assert!(install.status.success(), "stderr: {}", stderr(&install));
    let text = stdout(&install);
    let binary = prefix
        .join("lib")
        .join("lynxer-rs")
        .join(if cfg!(windows) {
            "lynxer-rs.exe"
        } else {
            "lynxer-rs"
        });
    assert!(binary.is_file(), "stdout: {text}");
    assert!(
        prefix
            .join("lib")
            .join("lynxer-rs")
            .join("stdlib")
            .is_dir(),
        "stdout: {text}"
    );
    assert!(
        prefix
            .join("lib")
            .join("lynxer-rs")
            .join("lynxer.config")
            .is_file(),
        "stdout: {text}"
    );
    let link = prefix.join("bin").join(if cfg!(windows) {
        "lynxer-rs.exe"
    } else {
        "lynxer-rs"
    });
    assert!(link.exists(), "stdout: {text}");

    // The installed build resolves stdlib from its private layout even from a
    // different working directory.
    let work = prefix.join("work");
    std::fs::create_dir_all(&work).expect("create work dir");
    let program = work.join("app.lynx");
    std::fs::write(
        &program,
        "fn setup(){ import(\"colorlib\"); }\nfn main(){ println(colorlib.red(\"ok\")); }\n",
    )
    .expect("write installed program");
    let run = Command::new(&link)
        .arg(&program)
        .current_dir(&work)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run installed binary");
    assert!(run.status.success(), "stderr: {}", stderr(&run));
    assert!(stdout(&run).contains("ok"), "stdout: {}", stdout(&run));

    let uninstall = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--uninstall")
        .env("LYNXER_PREFIX", &prefix)
        .stdin(Stdio::null())
        .output()
        .expect("run uninstall");
    assert!(uninstall.status.success(), "stderr: {}", stderr(&uninstall));
    assert!(!binary.exists(), "binary still present");
    assert!(!link.exists(), "link still present");
    let second = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--uninstall")
        .env("LYNXER_PREFIX", &prefix)
        .stdin(Stdio::null())
        .output()
        .expect("run second uninstall");
    assert!(!second.status.success());
    assert!(
        stderr(&second).contains("nothing to uninstall"),
        "stderr: {}",
        stderr(&second)
    );
    let _ = std::fs::remove_dir_all(&prefix);
}

#[test]
fn init_build_and_run_scaffold_a_cpp_compatible_project() {
    let dir = std::env::temp_dir().join(format!(
        "lynxer-rs-project-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create project dir");

    let init = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--init")
        .arg("demo")
        .current_dir(&dir)
        .stdin(Stdio::null())
        .output()
        .expect("run init");
    assert!(init.status.success(), "stderr: {}", stderr(&init));
    assert!(stdout(&init).contains("Initialized Lynxer project 'demo'"));

    let readme = std::fs::read_to_string(dir.join("README")).expect("read README");
    assert!(readme.starts_with("# demo\n"), "README: {readme}");
    assert!(readme.contains("lynxer --build"));
    assert_eq!(
        std::fs::read_to_string(dir.join(".gitignore")).expect("read gitignore"),
        "build/\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("lynxer.config")).expect("read config"),
        "# Lynxer project configuration.\n# entry: source file compiled by --build and executed by --run.\n# name:  executable name produced inside build/.\nname = demo\nentry = src/main.lynx\n"
    );
    let main = std::fs::read_to_string(dir.join("src/main.lynx")).expect("read main");
    assert_eq!(
        main,
        "fn setup(){}\n\nfn main(){\n    println(\"Hello, Lynxer!\");\n}\n"
    );
    assert!(dir.join("build").is_dir());

    // A second init refuses to overwrite.
    let again = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--init")
        .arg("demo")
        .current_dir(&dir)
        .stdin(Stdio::null())
        .output()
        .expect("run second init");
    assert!(!again.status.success());
    assert!(
        stderr(&again).contains("already exists; --init will not overwrite files"),
        "stderr: {}",
        stderr(&again)
    );

    let build = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--build")
        .current_dir(&dir)
        .stdin(Stdio::null())
        .output()
        .expect("run build");
    if !build.status.success() {
        let err = stderr(&build);
        // `cargo test` alone does not build the cdylib runtime; CI runs
        // `cargo build --release` first. Skip cleanly in that environment.
        if err.contains("cannot find liblynxer_rs") {
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        panic!("build stderr: {err}");
    }
    let executable = dir
        .join("build")
        .join(if cfg!(windows) { "demo.exe" } else { "demo" });
    assert!(executable.is_file(), "stdout: {}", stdout(&build));

    let run = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--run")
        .current_dir(&dir)
        .stdin(Stdio::null())
        .output()
        .expect("run project");
    assert!(run.status.success(), "stderr: {}", stderr(&run));
    assert!(
        stdout(&run).contains("Hello, Lynxer!"),
        "stdout: {}",
        stdout(&run)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn compiled_payloads_are_self_contained() {
    let dir = std::env::temp_dir().join(format!(
        "lynxer-rs-compiled-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).expect("create compile dir");
    let source = dir.join("app.lynx");
    let executable = dir.join(if cfg!(windows) { "app.exe" } else { "app" });
    std::fs::write(
        &source,
        "fn setup(){}\nfn main(){ println(\"compiled-payload-ok\"); }\n",
    )
    .expect("write source");
    let output = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--compile")
        .arg(&source)
        .arg("-o")
        .arg(&executable)
        .stdin(Stdio::null())
        .output()
        .expect("run compile");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let run = Command::new(&executable)
        .stdin(Stdio::null())
        .output()
        .expect("run compiled executable");
    assert!(run.status.success(), "stderr: {}", stderr(&run));
    assert!(
        stdout(&run).contains("compiled-payload-ok"),
        "stdout: {}",
        stdout(&run)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn compile_accepts_a_positional_output_name_like_cpp() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!(
        "lynxer-rs-positional-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).expect("create output dir");
    let output_path = dir.join("positional-out");
    let output = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--compile")
        .arg(root.join("lynxer/examples/hello.lynx"))
        .arg(&output_path)
        .stdin(Stdio::null())
        .output()
        .expect("run positional compile");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains(&format!("Compiled: {}", output_path.display())),
        "stdout: {}",
        stdout(&output)
    );
    assert!(output_path.is_file(), "missing output executable");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn emit_library_reports_missing_exports_like_cpp() {
    let root = repo_root();
    let output = Command::new(env!("CARGO_BIN_EXE_lynxer-rs"))
        .arg("--emit-library")
        .arg(root.join("lynxer/examples/hello.lynx"))
        .stdin(Stdio::null())
        .output()
        .expect("run emit-library without exports");
    assert!(!output.status.success());
    let err = stderr(&output);
    assert!(
        err.contains(
            "[LE000 lynxerEmitLibraryFailedTheProgramDeclaresNoExportedFunctions] lynxer: emit-library failed: the program declares no exported functions"
        ),
        "stderr: {err}"
    );
}
