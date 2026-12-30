use flat_js_bytecode::literal_pool_word_mask;
use flat_js_compiler::{compile_script, compile_script_utf16, CompileError, CompileOptions};

#[test]
fn literal_words_match_js_rounding() {
    let positions = [0, 1, 3393264, 4393264, 9999999, 2147483647];
    assert_eq!(
        positions.map(|i| literal_pool_word_mask(i) as i32),
        [0, 586073567, -1908335485, 880044265, -668979135, 1707821974]
    );
}

#[test]
fn script_output_matches_the_reference() {
    let p = compile_script(
        "1+2",
        CompileOptions {
            eval_mode: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(p.code_length, 24);
    assert_eq!(
        p.words,
        [
            1,
            0,
            1,
            1,
            1,
            0,
            1,
            -2147483624,
            1,
            0,
            1,
            1,
            1,
            0,
            11,
            1,
            1,
            1,
            2,
            79,
            17,
            16,
            3,
            44,
            1643693040,
            41977090,
            1068105555,
            -83654171
        ]
    );
}

#[test]
fn lone_surrogate_and_escaped_surrogate_have_identical_values() {
    let a = compile_script_utf16(&[34, 0xd800, 34], Default::default()).unwrap();
    let b = compile_script(r#""\ud800""#, Default::default()).unwrap();
    assert_eq!(a.words, b.words);
}

#[test]
fn parser_and_semantics_both_reject_early_errors() {
    for src in [
        "const x =",
        "let x;let x",
        "'use strict';with(o){}",
        "/(/",
        "return 1",
        "f() ||= x",
        "[f()] = []",
    ] {
        assert!(
            matches!(
                compile_script(src, Default::default()),
                Err(CompileError::Syntax { .. })
            ),
            "{src}"
        );
    }
}

#[test]
fn optional_syntax_is_gated() {
    for (src, enabled) in [
        ("@dec class C {}", cfg!(feature = "decorators")),
        ("{using x=null;}", cfg!(feature = "resources")),
        ("f()=1", cfg!(feature = "annexb")),
        ("if (true) function f() {}", cfg!(feature = "annexb")),
        ("label: function f() {}", cfg!(feature = "annexb")),
        ("<!-- comment\n1", cfg!(feature = "annexb")),
        ("--> comment\n1", cfg!(feature = "annexb")),
    ] {
        assert_eq!(
            compile_script(src, Default::default()).is_ok(),
            enabled,
            "{src}"
        );
    }
}

#[cfg(feature = "modules")]
#[test]
fn module_requests_preserve_identity_and_phase() {
    let p = flat_js_compiler::compile_module(
        "import {x} from 'a';export {x};export * from 'a';import defer * as ns from 'a'; await x()",
        Default::default(),
    )
    .unwrap();
    let m = p.module.unwrap();
    assert!(m.has_await);
    assert_eq!(m.requests.len(), 2);
    assert_eq!(m.requests[1].phase, "defer");
    assert_eq!(m.exports[0].1.request, Some(0));
    assert_eq!(m.stars, [0]);
}

#[cfg(feature = "eval-context")]
#[test]
fn eval_permissions_follow_arrow_boundaries() {
    use flat_js_bytecode::eval_flag::*;
    use flat_js_compiler::eval::{compile_eval, EvalContext};
    let names = ["#a".to_owned()];
    let ctx = EvalContext {
        flags: RUNTIME_EVAL | SUPER_PROPERTY | NEW_TARGET | IN_CLASS_INITIALIZER,
        private_names: &names,
        body_start: 0,
    };
    let eval = |s: &str| {
        compile_eval(
            &s.encode_utf16().collect::<Vec<_>>(),
            ctx,
            Default::default(),
        )
    };
    for s in [
        "() => super.x",
        "this.#a",
        "new.target",
        "function f(){return arguments}",
    ] {
        assert!(eval(s).is_ok(), "{s}");
    }
    for s in [
        "function f(){return super.x}",
        "super()",
        "this.#b",
        "() => arguments",
    ] {
        assert!(eval(s).is_err(), "{s}");
    }
}

#[cfg(feature = "debug-info")]
#[test]
fn span_and_location_are_in_code_units() {
    let p = compile_script(
        "'🍐';\nfunction f(){}",
        CompileOptions {
            range: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(&p.spans[1..], [6, 20]);
    assert_eq!(p.source_map.len(), p.code_length as usize);
    assert_eq!(p.source_map[0], [0, 0, 1, 14]);
}

#[cfg(feature = "function-table")]
#[test]
fn table_uses_reverse_slot_order() {
    let p = compile_script(
        "let a,b;function f(){}",
        CompileOptions {
            preserve_runtime_binding_names: true,
            ..Default::default()
        },
    )
    .unwrap();
    let text = String::from_utf16(&p.functions.unwrap()).unwrap();
    assert!(text.starts_with("-1\tf\tb\ta\n\n"));
    assert!(text.ends_with("\t0\t0\tf\n"));
}

#[test]
fn inherited_strict_mode_keeps_the_script_goal() {
    let options = CompileOptions {
        with_strict: true,
        ..Default::default()
    };
    assert!(compile_script("let await=1; await", options).is_ok());
    for s in ["with({}){}", "var eval=0", "using a=null", "import.meta"] {
        assert!(
            matches!(compile_script(s, options), Err(CompileError::Syntax { .. })),
            "{s}"
        );
    }
}

#[cfg(all(feature = "cli", feature = "modules"))]
#[test]
fn cli_modules_use_the_module_completion_rules() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new(env!("CARGO_BIN_EXE_flat_js_compile"))
        .args(["--module", "--eval-mode", "--range"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let source = "export const x = 42; x";
    child
        .stdin
        .take()
        .unwrap()
        .write_all(source.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let expected = flat_js_compiler::compile_module(source, flat_js_compiler::wire::options(8));
    let bytes = flat_js_compiler::wire::pack(expected)
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    assert_eq!(output.stdout, bytes);
}
