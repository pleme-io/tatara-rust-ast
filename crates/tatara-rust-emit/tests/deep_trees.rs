//! A compiler writes expressions as deep as its program nests them, far past
//! the 128 levels serde reads by default.

use tatara_rust_emit::{emit_file, read_file, with_deep_stack};

fn nested(depth: usize) -> String {
    let open = r#"{"kind":"unary","op":"neg","expr":"#.repeat(depth);
    let close = "}".repeat(depth);
    format!(
        r#"{{"items":[{{"kind":"const","name":"T","ty":{{"ident":"i64"}},"value":{open}{{"kind":"int","value":2,"suffix":"i64"}}{close}}}]}}"#
    )
}

#[test]
fn a_file_nested_a_thousand_deep_is_read_and_rendered() {
    let out = with_deep_stack(|| {
        let file = read_file(&nested(1000)).expect("reads at any depth");
        emit_file(&file).expect("renders at any depth")
    });
    assert_eq!(out.matches('-').count(), 1000);
}

#[test]
fn what_follows_the_file_is_refused() {
    assert!(read_file(&format!("{} {{}}", nested(1))).is_err());
    assert!(read_file(r#"{"items":[{"kind":"no such node"}]}"#).is_err());
}
