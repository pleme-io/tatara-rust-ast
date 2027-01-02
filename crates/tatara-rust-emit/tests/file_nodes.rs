//! The 0.1.8 nodes, rendered through `emit_file` and read back as Rust: a
//! `no_std` file with typed control flow, arithmetic and a const. The output
//! is re-parsed by `syn` inside `emit_file`, so a malformed rendering fails
//! here, and the strings below pin what a reader sees.

use tatara_rust_ast::{
    BinOp, Block, Expr, File, Fn, FnParam, FnSig, Generics, Ident, Inline, InnerAttr, IntSuffix,
    Item, Stmt, TypeRef, Visibility,
};
use tatara_rust_emit::emit_file;

fn id(s: &str) -> Ident {
    Ident::new(s)
}

fn path(s: &str) -> Expr {
    Expr::Path {
        segments: vec![id(s)],
    }
}

#[test]
fn a_no_std_file_with_a_loop_renders_and_reparses() {
    let count = Item::Fn {
        vis: Visibility::Pub,
        inline: None,
        item: Fn {
            sig: FnSig {
                name: id("count"),
                generics: Generics::default(),
                params: vec![FnParam {
                    name: "n".into(),
                    ty: TypeRef::simple("u32"),
                }],
                return_type: Some(TypeRef::simple("u32")),
            },
            body: Block {
                stmts: vec![
                    Stmt::Local {
                        name: id("i"),
                        mutable: true,
                        ty: Some(TypeRef::simple("u32")),
                        value: Expr::Int {
                            value: 0,
                            suffix: Some(IntSuffix::U32),
                        },
                    },
                    Stmt::Semi {
                        expr: Expr::Loop {
                            body: Block {
                                stmts: vec![
                                    Stmt::Semi {
                                        expr: Expr::If {
                                            cond: Box::new(Expr::Binary {
                                                op: BinOp::Ge,
                                                lhs: Box::new(path("i")),
                                                rhs: Box::new(path("n")),
                                            }),
                                            then_branch: Block {
                                                stmts: vec![Stmt::Semi { expr: Expr::Break }],
                                            },
                                            else_branch: None,
                                        },
                                    },
                                    Stmt::Semi {
                                        expr: Expr::Assign {
                                            target: id("i"),
                                            value: Box::new(Expr::Call {
                                                func: vec![id("step")],
                                                args: vec![path("i")],
                                            }),
                                        },
                                    },
                                ],
                            },
                        },
                    },
                    Stmt::Tail { expr: path("i") },
                ],
            },
        },
    };
    let file = File {
        attrs: vec![
            InnerAttr {
                path: vec![id("no_std")],
                args: vec![],
            },
            InnerAttr {
                path: vec![id("forbid")],
                args: vec![id("unsafe_code")],
            },
        ],
        items: vec![
            Item::Const {
                vis: Visibility::Private,
                name: id("UART"),
                ty: TypeRef::simple("usize"),
                value: Expr::Int {
                    value: 0x1000_0000,
                    suffix: None,
                },
            },
            count,
        ],
    };
    let out = emit_file(&file).expect("renders to a file syn accepts");
    assert!(
        out.starts_with("#![no_std]\n#![forbid(unsafe_code)]\n"),
        "{out}"
    );
    assert!(out.contains("const UART: usize = 268435456;"), "{out}");
    assert!(out.contains("pub fn count(n: u32) -> u32 {"), "{out}");
    assert!(out.contains("let mut i: u32 = 0u32;"), "{out}");
    assert!(out.contains("if (i >= n) {"), "{out}");
    assert!(out.contains("i = step(i);"), "{out}");

    // The same tree survives JSON, which is how a compiler outside Rust hands
    // it over.
    let json = serde_json::to_string(&file).unwrap();
    let back: File = serde_json::from_str(&json).unwrap();
    assert_eq!(file, back);
}

#[test]
fn an_unknown_node_kind_is_refused_at_the_border() {
    let bad = r#"{"items":[{"kind":"fn","item":{"sig":{"name":"f"},"body":{"stmts":[{"kind":"tail","expr":{"kind":"goto","label":"x"}}]}}}]}"#;
    assert!(serde_json::from_str::<File>(bad).is_err());
}

fn emitted(inline: Option<Inline>) -> String {
    let item = Item::Fn {
        vis: Visibility::Private,
        inline,
        item: Fn {
            sig: FnSig {
                name: id("one"),
                generics: Generics::default(),
                params: vec![],
                return_type: None,
            },
            body: Block { stmts: vec![] },
        },
    };
    emit_file(&File {
        attrs: vec![],
        items: vec![item],
    })
    .expect("emits")
}

#[test]
fn a_function_says_what_it_asks_of_the_inliner() {
    assert_eq!(emitted(None).trim(), "fn one() {}");
    assert_eq!(
        emitted(Some(Inline::Always)).trim(),
        "#[inline(always)]\nfn one() {}"
    );
    assert_eq!(
        emitted(Some(Inline::Never)).trim(),
        "#[inline(never)]\nfn one() {}"
    );
    assert_eq!(emitted(Some(Inline::Hint)).trim(), "#[inline]\nfn one() {}");
}

#[test]
fn a_function_written_before_inline_was_a_field_still_reads() {
    let old = r#"{"kind":"fn","vis":"pub","item":{"sig":{"name":"f"},"body":{"stmts":[]}}}"#;
    let item: Item = serde_json::from_str(old).expect("reads");
    assert!(matches!(item, Item::Fn { inline: None, .. }));
    let new = old.replace(r#""item""#, r#""inline":"always","item""#);
    let item: Item = serde_json::from_str(&new).expect("reads");
    assert!(matches!(
        item,
        Item::Fn {
            inline: Some(Inline::Always),
            ..
        }
    ));
}

#[test]
fn a_constant_table_is_a_reference_to_an_array_of_its_values() {
    let doc = r#"{"items":[{"kind":"const","name":"T","ty":{"ident":"Place","generics":[{"ident":"i64"}],"reference":{"kind":"shared"}},"value":{"kind":"ref","expr":{"kind":"array","elems":[{"kind":"signed-int","value":-1,"suffix":"i64"},{"kind":"int","value":2,"suffix":"i64"}]}}},{"kind":"const","name":"E","ty":{"ident":"Place","generics":[{"ident":"i64"}],"reference":{"kind":"shared"}},"value":{"kind":"ref","expr":{"kind":"array","elems":[]}}}]}"#;
    let file = serde_json::from_str::<File>(doc).expect("a file of nodes");
    let out = emit_file(&file).expect("renders to a file syn accepts");
    assert!(out.contains("const T: &Place<i64> = (&[(-1i64), 2i64]);"), "{out}");
    assert!(out.contains("const E: &Place<i64> = (&[]);"), "{out}");
}
