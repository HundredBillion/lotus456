//! Modules apart (Interp::load_private): each dialog control's script in
//! 1-2-3 has its own Click and BindEvents, and sees its dialog's globals.

use lotus_script::{compile, Interp, Recorder, Value};

#[test]
fn private_modules_keep_their_names() {
    let mut it = Interp::new(Box::new(Recorder::default()));
    it.load(compile("Function Shared\n Shared = \"s\"\nEnd Function").unwrap())
        .unwrap();
    let globals = it
        .load_private(
            compile(
                "Option Public\nDim Counter As Integer\nSub Bump\n Counter = Counter + 1\nEnd Sub",
            )
            .unwrap(),
            None,
        )
        .unwrap();
    let a = it
        .load_private(
            compile("Function Click\n Bump\n Click = \"a\" & Counter & Shared\nEnd Function")
                .unwrap(),
            Some(globals),
        )
        .unwrap();
    let b = it
        .load_private(
            compile("Function Click\n Bump\n Click = \"b\" & Counter\nEnd Function").unwrap(),
            Some(globals),
        )
        .unwrap();
    // Another dialog's globals with the same names stay apart.
    let other = it
        .load_private(
            compile("Dim Counter As Integer\nSub Bump\n Counter = Counter + 100\nEnd Sub").unwrap(),
            None,
        )
        .unwrap();
    let c = it
        .load_private(
            compile("Function Click\n Bump\n Click = \"c\" & Counter\nEnd Function").unwrap(),
            Some(other),
        )
        .unwrap();
    let got: Vec<Value> = [a, b, c]
        .iter()
        .map(|&m| it.call_in(m, "Click", vec![]).unwrap())
        .collect();
    let got: Vec<String> = got.iter().map(|v| format!("{v:?}")).collect();
    assert_eq!(got, [r#"Str("a1s")"#, r#"Str("b2")"#, r#"Str("c100")"#]);
    assert!(!it.has_proc("Click"), "a private Click is not shared");
    assert!(it.module_has_proc(a, "Click"));
    assert!(
        it.global("Counter").is_none(),
        "a private module's variable is not shared"
    );
}
