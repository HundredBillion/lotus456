use lotus_script::{compile, Interp, Recorder, Value};
use std::rc::Rc;

#[test]
fn unreachable_class_cycles_are_reclaimed_and_live_aliases_survive() {
    let mut it = Interp::new(Box::new(Recorder::default()));
    it.load(
        compile(
            r#"
Class Node
    Public Link As Node
End Class
Function Pair() As Node
    Dim a As New Node
    Dim b As New Node
    Set a.Link = b
    Set b.Link = a
    Set Pair = a
End Function
Function Single() As Node
    Dim a As New Node
    Set a.Link = a
    Set Single = a
End Function
"#,
        )
        .unwrap(),
    )
    .unwrap();
    let Value::Object(live) = it.call("Pair", vec![]).unwrap() else {
        panic!()
    };
    let mut expired = Vec::new();
    for name in ["Single", "Pair"] {
        let Value::Object(instance) = it.call(name, vec![]).unwrap() else {
            panic!()
        };
        expired.push(Rc::downgrade(&instance));
    }
    for _ in 0..512 {
        it.call("Single", vec![]).unwrap();
    }
    assert!(expired.iter().all(|p| p.upgrade().is_none()));
    let Value::Object(peer) = live.borrow().fields["LINK"].borrow().value.clone() else {
        panic!()
    };
    let Value::Object(back) = peer.borrow().fields["LINK"].borrow().value.clone() else {
        panic!()
    };
    assert!(Rc::ptr_eq(&live, &back));
    let last = Rc::downgrade(&live);
    drop((live, peer, back));
    drop(it);
    assert!(last.upgrade().is_none());
}
