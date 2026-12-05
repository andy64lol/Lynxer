//! End-to-end checks: run the built binary on real programs and compare stdout,
//! stderr and the exit status. These cover the subset documented in TODO.md.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn run_source(source: &str, stdin: &str) -> Output {
    let path = std::env::temp_dir().join(format!(
        "lynxer-rust-test-{}-{}.lynx",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::write(&path, source).expect("write fixture");
    let output = run_file(&path, stdin);
    let _ = std::fs::remove_file(&path);
    output
}

fn run_file(path: &PathBuf, stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_lynxer-rust"))
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn interpreter");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(stdin.as_bytes())
        .expect("write stdin");
    child.wait_with_output().expect("wait for interpreter")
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
        "caught: division by zero\ncode=divisionByZero\nhasTraceback=true\nraised\nfinally1\nfinally2\n1\nfin-return\n1\n"
    );
    assert!(
        stderr(&output).contains("[LE000 userRaised] unhandled"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn version_matches_the_cpp_config() {
    let output = Command::new(env!("CARGO_BIN_EXE_lynxer-rust"))
        .arg("--version")
        .output()
        .expect("run --version");
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "Lynxer 0.1.9b3"
    );
}
