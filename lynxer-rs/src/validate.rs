//! Port of the `--validate-executeable` self-check from `lynxer/shell.cpp`.
//!
//! Each case must either run cleanly or raise a source-located error containing
//! the expected fragment. The cases need no external files, so the self-check
//! works from an installed binary.

struct ValidationCase {
    name: &'static str,
    source: &'static str,
    error: &'static str,
}

fn validation_cases() -> &'static [ValidationCase] {
    &[
        ValidationCase {
            name: "arithmetic",
            source: "global setup(){}\nglobal main(){ int x = 2 + 3 * 4; assert(x is 14); }",
            error: "",
        },
        ValidationCase {
            name: "floor-division",
            source: "global setup(){}\nglobal main(){ assert(7 /% 3 is 2); assert(-7 /% 3 is -3); }",
            error: "",
        },
        ValidationCase {
            name: "word-operators",
            source: "global setup(){}\nglobal main(){ assert(true nand true is false); assert(6 bitand 3 is 2); }",
            error: "",
        },
        ValidationCase {
            name: "int-range",
            source: "global setup(){}\nglobal main(){ int8 small = 200; }",
            error: "out of range",
        },
        ValidationCase {
            name: "unknown-variable",
            source: "global setup(){}\nglobal main(){ println(missing); }",
            error: "unknown variable 'missing'",
        },
        ValidationCase {
            name: "builtin-as-value",
            source: "global setup(){}\nglobal main(){ any f = println; }",
            error: "cannot be used as a value",
        },
        ValidationCase {
            name: "division-by-zero",
            source: "global setup(){}\nglobal main(){ int z = 1 /% 0; }",
            error: "division by zero",
        },
        ValidationCase {
            name: "const-reassign",
            source: "global setup(){}\nglobal main(){ const int n = 1; n = 2; }",
            error: "constant",
        },
        ValidationCase {
            name: "field-compound",
            source: "global setup(){}\nclass C { int v = 1; }\nglobal main(){ C c = new C(); c.v += 2; c.v *= 3; assert(c.v is 9); }",
            error: "",
        },
        ValidationCase {
            name: "none-return",
            source: "fn setup(){}\nfn log(str m) -> none { }\nfn main(){ log(\"x\"); }",
            error: "",
        },
        ValidationCase {
            name: "list-value-semantics",
            source: "global setup(){}\nglobal main(){ list a = [1, 2]; list b = listPush(a, 3); assert(returnLength(a) is 2); assert(returnLength(b) is 3); }",
            error: "",
        },
        ValidationCase {
            name: "int64-memory",
            source: "global setup(){}\nglobal main(){ int p = memoryAllocate(16); memoryWriteInt64(p, 0, 9223372036854775807); assert(memoryReadInt64(p, 0) is 9223372036854775807); memoryFree(p); }",
            error: "",
        },
        ValidationCase {
            name: "freed-memory",
            source: "global setup(){}\nglobal main(){ int p = memoryAllocate(8); memoryFree(p); memoryReadInt32(p, 0); }",
            error: "freed memory",
        },
        ValidationCase {
            name: "invalid-address",
            source: "global setup(){}\nglobal main(){ memoryReadInt32(12345, 0); }",
            error: "invalid native memory address",
        },
        ValidationCase {
            name: "enum-switch",
            source: "global setup(){}\nenum s = [ Ok(int v), Err(str m) ]{}\nglobal main(){ any e = s.Ok(5); int seen = 0; switch(e){ case(s.Ok(v)){ seen = v; } default(){ seen = -1; } } assert(seen is 5); }",
            error: "",
        },
        ValidationCase {
            name: "default-parameter",
            source: "global setup(){}\nfunc add(int a, int b = 2) -> int { return a + b; }\nglobal main(){ assert(add(1) is 3); }",
            error: "",
        },
        ValidationCase {
            name: "fn-nested",
            source: "fn outer(){ fn child(){ fn grandchild() -> int { return 42; } } }\nfn main(){ assert(outer.child.grandchild() is 42); }",
            error: "",
        },
        ValidationCase {
            name: "missing-main",
            source: "fn setup(){}",
            error: "program must define fn main()",
        },
        ValidationCase {
            name: "try-catch",
            source: "global setup(){}\nglobal main(){ int caught = 0; try { int z = 1 /% 0; } catch (str e) { caught = 1; } assert(caught is 1); }",
            error: "",
        },
        ValidationCase {
            name: "typing-guard",
            source: "global setup(){}\nglobal main(){ int n = 1.5; }",
            error: "cannot be assigned",
        },
    ]
}

/// Run every validation case. Returns the process exit code (0 on success).
pub fn validate_interpreter() -> i32 {
    let mut failures = 0usize;
    for case in validation_cases() {
        let parsed = crate::parse_source(case.source);
        let outcome = match &parsed {
            Ok(report) => {
                for warning in &report.warnings {
                    let code = warning.code();
                    if code.starts_with("deprecated") {
                        continue;
                    }
                    eprintln!("{}", crate::render_warning(case.name, warning));
                }
                crate::execute_program(&report.program)
            }
            Err(error) => Err(error.clone()),
        };
        match outcome {
            Ok(()) => {
                if case.error.is_empty() {
                    println!("ok   {}", case.name);
                } else {
                    eprintln!(
                        "FAIL {}: expected an error containing '{}'",
                        case.name, case.error
                    );
                    failures += 1;
                }
            }
            Err(error) => {
                if !case.error.is_empty() && error.message.contains(case.error) {
                    println!("ok   {}", case.name);
                } else {
                    eprintln!("FAIL {}: unexpected error: {}", case.name, error.message);
                    failures += 1;
                }
            }
        }
    }
    println!(
        "validator: {} checks, {} failure(s)",
        validation_cases().len(),
        failures
    );
    if failures == 0 {
        0
    } else {
        1
    }
}
