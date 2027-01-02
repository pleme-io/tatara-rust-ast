//! `tatara-rust-ast` — typed Rust AST primitives.
//!
//! L0 of the `(defrust …)` ladder. Everything here is plain typed data
//! (Serde + serde_json round-trippable). Emission, parsing, and
//! macro-shape primitives live in sibling crates that consume these
//! types via the three load-bearing traits:
//!
//! - [`ToRustTokens`] — every node materializes to `proc_macro2::TokenStream`.
//! - [`FromSyn`] — every node parses from its `syn` counterpart for round-trip tests.
//! - [`CompileToCrate`] — macro-shape specs (derive, attr, fn-like) compile
//!   to a complete proc-macro crate scaffold (Cargo.toml + src/lib.rs).
//!
//! Scope of v0: enough primitives to author a working derive proc macro.
//! Extension shape: every new node type follows the same "impl all three
//! traits, add a serde-tagged enum arm" template. Single-shape extension.

use proc_macro2::TokenStream;
use quote::quote;
use serde::{Deserialize, Serialize};

pub mod cargo;
pub mod cargo_manifest;
pub mod error;
pub mod from_syn;
pub mod item;
pub mod scaffold;
pub mod traits;

pub use cargo::render_proc_macro_cargo_toml;
pub use cargo_manifest::{CargoManifest, Dep, DetailedDep, Lib, Package};
pub use error::AstError;
pub use item::{File, Inline, InnerAttr, Item, StructField, Variant, Visibility};
pub use scaffold::{CrateScaffold, FileEntry};
pub use traits::{CompileToCrate, FromSyn, ToRustTokens};

// ============================================================================
// IDENTIFIERS, PATHS, TYPES
// ============================================================================

/// A Rust identifier — `Foo`, `my_fn`, `T`. Validation deferred to `syn::Ident::new`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Ident(pub String);

impl Ident {
    #[must_use]
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }
}

impl ToRustTokens for Ident {
    fn to_rust_tokens(&self) -> TokenStream {
        let id = syn::Ident::new(&self.0, proc_macro2::Span::call_site());
        quote!(#id)
    }
}

/// A type reference — `String`, `Vec<T>`, `&'a str`. Recursive on `generics`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeRef {
    pub ident: Ident,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub generics: Vec<TypeRef>,
    /// Reference shape (`&` or `&mut`) plus optional lifetime. None for owned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<RefKind>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "kind")]
pub enum RefKind {
    /// `&` or `&'<lifetime>`.
    Shared {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lifetime: Option<String>,
    },
    /// `&mut` or `&'<lifetime> mut`.
    Mut {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lifetime: Option<String>,
    },
}

impl RefKind {
    /// Shorthand `&` (no lifetime).
    #[must_use]
    pub fn shared() -> Self {
        Self::Shared { lifetime: None }
    }
    /// Shorthand `&'static` / `&'a`.
    #[must_use]
    pub fn shared_lifetime(lt: impl Into<String>) -> Self {
        Self::Shared {
            lifetime: Some(lt.into()),
        }
    }
    /// Shorthand `&mut`.
    #[must_use]
    pub fn mut_() -> Self {
        Self::Mut { lifetime: None }
    }
}

impl TypeRef {
    #[must_use]
    pub fn simple(ident: impl Into<String>) -> Self {
        Self {
            ident: Ident::new(ident),
            generics: vec![],
            reference: None,
        }
    }

    #[must_use]
    pub fn generic(ident: impl Into<String>, generics: Vec<TypeRef>) -> Self {
        Self {
            ident: Ident::new(ident),
            generics,
            reference: None,
        }
    }
}

impl ToRustTokens for TypeRef {
    fn to_rust_tokens(&self) -> TokenStream {
        let id = self.ident.to_rust_tokens();
        let base = if self.generics.is_empty() {
            quote!(#id)
        } else {
            let gs = self.generics.iter().map(ToRustTokens::to_rust_tokens);
            quote!(#id<#(#gs),*>)
        };
        match &self.reference {
            None => base,
            Some(RefKind::Shared { lifetime: None }) => quote!(& #base),
            Some(RefKind::Shared { lifetime: Some(lt) }) => {
                let lt = lifetime_tok(lt);
                quote!(& #lt #base)
            }
            Some(RefKind::Mut { lifetime: None }) => quote!(&mut #base),
            Some(RefKind::Mut { lifetime: Some(lt) }) => {
                let lt = lifetime_tok(lt);
                quote!(& #lt mut #base)
            }
        }
    }
}

// ============================================================================
// GENERICS
// ============================================================================

/// Generic parameter list (`<T: Trait, 'a>`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Generics {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub type_params: Vec<TypeParam>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lifetimes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeParam {
    pub name: Ident,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bounds: Vec<TypeRef>,
    /// `T = U`: the type meant where none is given. Only an item that is
    /// a type may have one; rustc refuses it on a function.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<TypeRef>,
}

impl Generics {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.type_params.is_empty() && self.lifetimes.is_empty()
    }
}

/// Build a `syn::Lifetime` from a name that may or may not include the
/// leading apostrophe (`'a` and `a` are both accepted; both render `'a`).
fn lifetime_tok(name: &str) -> syn::Lifetime {
    let owned;
    let s = if name.starts_with('\'') {
        name
    } else {
        owned = format!("'{name}");
        &owned
    };
    syn::Lifetime::new(s, proc_macro2::Span::call_site())
}

impl ToRustTokens for Generics {
    fn to_rust_tokens(&self) -> TokenStream {
        if self.is_empty() {
            return TokenStream::new();
        }
        let lts = self.lifetimes.iter().map(|lt| {
            let lt = lifetime_tok(lt);
            quote!(#lt)
        });
        let tps = self.type_params.iter().map(|p| {
            let id = p.name.to_rust_tokens();
            let bound = if p.bounds.is_empty() {
                quote!()
            } else {
                let bs = p.bounds.iter().map(ToRustTokens::to_rust_tokens);
                quote!(: #(#bs)+*)
            };
            let meant = p.default.as_ref().map_or_else(TokenStream::new, |d| {
                let d = d.to_rust_tokens();
                quote!(= #d)
            });
            quote!(#id #bound #meant)
        });
        quote!(< #(#lts,)* #(#tps),* >)
    }
}

// ============================================================================
// EXPRESSIONS + STATEMENTS + BLOCKS
// ============================================================================

/// Subset of Rust expressions sufficient for derive-macro bodies.
/// Extension shape: add a variant + Display impl + ToRustTokens arm.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Expr {
    /// A literal — `"hi"`, `42`, `true`.
    Literal { value: String },
    /// A path expression — `self`, `name`, `crate::Foo::bar`.
    Path { segments: Vec<Ident> },
    /// Method call — `x.foo(arg)`.
    MethodCall {
        receiver: Box<Expr>,
        method: Ident,
        args: Vec<Expr>,
    },
    /// Macro invocation — `format!("...", x)`. Stored as raw token text
    /// because macros are arbitrary; downstream re-parses with `syn`.
    MacroCall { path: Vec<Ident>, tokens: String },
    /// A `quote!{}` template — escape hatch for emission. `tokens` is the
    /// interior text of the `quote!{}`. Used inside derive-macro fn bodies
    /// to defer to `proc_macro2`'s splicing.
    QuoteTemplate { tokens: String },

    // ── Typed control flow and arithmetic (0.1.8). Unlike `Literal`, none of
    // these carries source text: every one renders from typed parts, so a
    // compiler emitting through them cannot produce malformed Rust.
    /// An integer literal with an optional type suffix: `3u32`, `0x10`.
    Int {
        value: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        suffix: Option<IntSuffix>,
    },
    /// `true` or `false`.
    Bool { value: bool },
    /// A call to a path: `f(a, b)`, `core::mem::swap(a, b)`.
    Call { func: Vec<Ident>, args: Vec<Expr> },
    /// `lhs op rhs`, parenthesised so precedence is the tree's.
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    /// `!e` or `-e`.
    Unary { op: UnOp, expr: Box<Expr> },
    /// `if cond { … } else { … }`.
    If {
        cond: Box<Expr>,
        then_branch: Block,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        else_branch: Option<Block>,
    },
    /// `loop { … }`.
    Loop { body: Block },
    /// `break`.
    Break,
    /// `continue`.
    Continue,
    /// `return` or `return e`.
    Return {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<Box<Expr>>,
    },
    /// `name = value` (the target is a local).
    Assign { target: Ident, value: Box<Expr> },
    /// A block used as an expression: `{ … }`.
    Block { block: Block },

    /// A signed integer literal: `-5i64` renders `(-5i64)`, so a method
    /// call on it applies to the whole value; `i64::MIN` renders.
    SignedInt {
        value: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        suffix: Option<IntSuffix>,
    },
    /// An array of these values: `[a, b]`, its length the number of them.
    Array { elems: Vec<Expr> },
    /// A field of a value: `base.field`.
    Field { base: Box<Expr>, field: Ident },
    /// A struct or struct-variant literal: `Shape::Circle { r: e }`.
    StructLit {
        path: Vec<Ident>,
        #[serde(default)]
        fields: Vec<FieldInit>,
    },
    /// `match scrutinee { pattern [if guard] => body, … }`.
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<Arm>,
    },
    /// `&e` or `&mut e`.
    Ref {
        #[serde(default)]
        mutable: bool,
        expr: Box<Expr>,
    },
    /// `*e`.
    Deref { expr: Box<Expr> },
    /// A string literal: `"a \"b\"\n"`. The text is the value, not source:
    /// it renders escaped, so no value can produce malformed Rust.
    Str { value: String },
}

/// One field of a struct literal: `name: value`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldInit {
    pub name: Ident,
    pub value: Expr,
}

/// One arm of a `match`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Arm {
    pub pattern: Pattern,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<Expr>,
    pub body: Expr,
}

/// One field of a struct pattern: `name: pattern`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldPat {
    pub name: Ident,
    pub pattern: Pattern,
}

/// A pattern, typed: no pattern is carried as source text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Pattern {
    /// `_`.
    Wild,
    /// `name`, `ref name` or `mut name`.
    Bind {
        name: Ident,
        #[serde(default)]
        by_ref: bool,
        #[serde(default)]
        mutable: bool,
    },
    /// A signed integer literal pattern: `3i64`, `-1i64`.
    Int {
        value: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        suffix: Option<IntSuffix>,
    },
    /// A path: a unit variant or a constant, `Shape::Empty`.
    Path { segments: Vec<Ident> },
    /// `Path { a: p, b: p [, ..] }`.
    Struct {
        path: Vec<Ident>,
        #[serde(default)]
        fields: Vec<FieldPat>,
        #[serde(default)]
        rest: bool,
    },
    /// `Path(p, p)`.
    TupleStruct {
        path: Vec<Ident>,
        elems: Vec<Pattern>,
    },
}

fn int_literal(magnitude: u64, suffix: Option<IntSuffix>) -> TokenStream {
    let text = match suffix {
        None => magnitude.to_string(),
        Some(s) => format!("{magnitude}{}", s.as_str()),
    };
    let lit = syn::LitInt::new(&text, proc_macro2::Span::call_site());
    quote!(#lit)
}

fn path_tokens(segments: &[Ident]) -> TokenStream {
    let segs: Vec<_> = segments.iter().map(ToRustTokens::to_rust_tokens).collect();
    quote!( #(#segs)::* )
}

impl ToRustTokens for Pattern {
    fn to_rust_tokens(&self) -> TokenStream {
        match self {
            Self::Wild => quote!(_),
            Self::Bind {
                name,
                by_ref,
                mutable,
            } => {
                let n = name.to_rust_tokens();
                let r = if *by_ref { quote!(ref) } else { quote!() };
                let m = if *mutable { quote!(mut) } else { quote!() };
                quote!(#r #m #n)
            }
            Self::Int { value, suffix } => {
                let lit = int_literal(value.unsigned_abs(), *suffix);
                if *value < 0 { quote!(-#lit) } else { lit }
            }
            Self::Path { segments } => path_tokens(segments),
            Self::Struct { path, fields, rest } => {
                let p = path_tokens(path);
                let f = fields.iter().map(|fp| {
                    let (n, pat) = (fp.name.to_rust_tokens(), fp.pattern.to_rust_tokens());
                    quote!(#n: #pat)
                });
                if *rest {
                    quote!(#p { #(#f,)* .. })
                } else {
                    quote!(#p { #(#f),* })
                }
            }
            Self::TupleStruct { path, elems } => {
                let p = path_tokens(path);
                let e = elems.iter().map(ToRustTokens::to_rust_tokens);
                quote!(#p(#(#e),*))
            }
        }
    }
}

impl ToRustTokens for Arm {
    fn to_rust_tokens(&self) -> TokenStream {
        let p = self.pattern.to_rust_tokens();
        let b = self.body.to_rust_tokens();
        match &self.guard {
            None => quote!(#p => #b,),
            Some(g) => {
                let g = g.to_rust_tokens();
                quote!(#p if #g => #b,)
            }
        }
    }
}

/// The suffix of an integer literal, which fixes its type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IntSuffix {
    U8,
    U16,
    U32,
    U64,
    Usize,
    I8,
    I16,
    I32,
    I64,
    Isize,
}

impl IntSuffix {
    /// The suffix as Rust spells it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::U8 => "u8",
            Self::U16 => "u16",
            Self::U32 => "u32",
            Self::U64 => "u64",
            Self::Usize => "usize",
            Self::I8 => "i8",
            Self::I16 => "i16",
            Self::I32 => "i32",
            Self::I64 => "i64",
            Self::Isize => "isize",
        }
    }
}

/// A binary operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

impl ToRustTokens for BinOp {
    fn to_rust_tokens(&self) -> TokenStream {
        match self {
            Self::Add => quote!(+),
            Self::Sub => quote!(-),
            Self::Mul => quote!(*),
            Self::Div => quote!(/),
            Self::Rem => quote!(%),
            Self::Eq => quote!(==),
            Self::Ne => quote!(!=),
            Self::Lt => quote!(<),
            Self::Le => quote!(<=),
            Self::Gt => quote!(>),
            Self::Ge => quote!(>=),
            Self::And => quote!(&&),
            Self::Or => quote!(||),
            Self::BitAnd => quote!(&),
            Self::BitOr => quote!(|),
            Self::BitXor => quote!(^),
            Self::Shl => quote!(<<),
            Self::Shr => quote!(>>),
        }
    }
}

/// A unary operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UnOp {
    Not,
    Neg,
}

impl ToRustTokens for Expr {
    fn to_rust_tokens(&self) -> TokenStream {
        match self {
            Self::Literal { value } => {
                let v: proc_macro2::TokenStream = value.parse().unwrap_or_else(|_| {
                    let s = value;
                    quote!(#s)
                });
                v
            }
            Self::Path { segments } => {
                let segs: Vec<_> = segments.iter().map(ToRustTokens::to_rust_tokens).collect();
                quote!( #(#segs)::* )
            }
            Self::MethodCall {
                receiver,
                method,
                args,
            } => {
                let r = receiver.to_rust_tokens();
                let m = method.to_rust_tokens();
                let a = args.iter().map(ToRustTokens::to_rust_tokens);
                quote!(#r.#m(#(#a),*))
            }
            Self::MacroCall { path, tokens } => {
                let segs: Vec<_> = path.iter().map(ToRustTokens::to_rust_tokens).collect();
                let body: TokenStream = tokens.parse().unwrap_or_else(|_| quote!());
                quote!( #(#segs)::*!(#body) )
            }
            Self::QuoteTemplate { tokens } => {
                let body: TokenStream = tokens.parse().unwrap_or_else(|_| quote!());
                quote!(quote::quote! { #body })
            }
            Self::Int { value, suffix } => int_literal(*value, *suffix),
            Self::Bool { value } => {
                if *value {
                    quote!(true)
                } else {
                    quote!(false)
                }
            }
            Self::Call { func, args } => {
                let segs: Vec<_> = func.iter().map(ToRustTokens::to_rust_tokens).collect();
                let a = args.iter().map(ToRustTokens::to_rust_tokens);
                quote!( #(#segs)::*(#(#a),*) )
            }
            Self::Binary { op, lhs, rhs } => {
                let (o, l, r) = (
                    op.to_rust_tokens(),
                    lhs.to_rust_tokens(),
                    rhs.to_rust_tokens(),
                );
                quote!((#l #o #r))
            }
            Self::Unary { op, expr } => {
                let e = expr.to_rust_tokens();
                match op {
                    UnOp::Not => quote!((!#e)),
                    UnOp::Neg => quote!((-#e)),
                }
            }
            Self::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let c = cond.to_rust_tokens();
                let t = then_branch.to_rust_tokens();
                match else_branch {
                    None => quote!(if #c #t),
                    Some(e) => {
                        let e = e.to_rust_tokens();
                        quote!(if #c #t else #e)
                    }
                }
            }
            Self::Loop { body } => {
                let b = body.to_rust_tokens();
                quote!(loop #b)
            }
            Self::Break => quote!(break),
            Self::Continue => quote!(continue),
            Self::Return { value } => match value {
                None => quote!(return),
                Some(v) => {
                    let v = v.to_rust_tokens();
                    quote!(return #v)
                }
            },
            Self::Assign { target, value } => {
                let (t, v) = (target.to_rust_tokens(), value.to_rust_tokens());
                quote!(#t = #v)
            }
            Self::Block { block } => block.to_rust_tokens(),
            Self::SignedInt { value, suffix } => {
                let lit = int_literal(value.unsigned_abs(), *suffix);
                if *value < 0 { quote!((-#lit)) } else { lit }
            }
            Self::Array { elems } => {
                let e = elems.iter().map(ToRustTokens::to_rust_tokens);
                quote!([#(#e),*])
            }
            Self::Field { base, field } => {
                let (b, f) = (base.to_rust_tokens(), field.to_rust_tokens());
                quote!(#b.#f)
            }
            Self::StructLit { path, fields } => {
                let p = path_tokens(path);
                let f = fields.iter().map(|fi| {
                    let (n, v) = (fi.name.to_rust_tokens(), fi.value.to_rust_tokens());
                    quote!(#n: #v)
                });
                quote!(#p { #(#f),* })
            }
            Self::Match { scrutinee, arms } => {
                let s = scrutinee.to_rust_tokens();
                let a = arms.iter().map(ToRustTokens::to_rust_tokens);
                quote!(match #s { #(#a)* })
            }
            Self::Ref { mutable, expr } => {
                let e = expr.to_rust_tokens();
                if *mutable {
                    quote!((&mut #e))
                } else {
                    quote!((&#e))
                }
            }
            Self::Deref { expr } => {
                let e = expr.to_rust_tokens();
                quote!((*#e))
            }
            Self::Str { value } => {
                let lit = proc_macro2::Literal::string(value);
                quote!(#lit)
            }
        }
    }
}

/// Statement — `let x = …;`, `expr;`, or `expr` (final tail).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Stmt {
    Let {
        name: Ident,
        value: Expr,
    },
    Semi {
        expr: Expr,
    },
    Tail {
        expr: Expr,
    },
    /// `let [mut] name[: ty] = value;` (0.1.8).
    Local {
        name: Ident,
        #[serde(default)]
        mutable: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ty: Option<TypeRef>,
        value: Expr,
    },
}

impl ToRustTokens for Stmt {
    fn to_rust_tokens(&self) -> TokenStream {
        match self {
            Self::Let { name, value } => {
                let n = name.to_rust_tokens();
                let v = value.to_rust_tokens();
                quote!(let #n = #v;)
            }
            Self::Semi { expr } => {
                let e = expr.to_rust_tokens();
                quote!(#e;)
            }
            Self::Tail { expr } => expr.to_rust_tokens(),
            Self::Local {
                name,
                mutable,
                ty,
                value,
            } => {
                let n = name.to_rust_tokens();
                let v = value.to_rust_tokens();
                let m = if *mutable { quote!(mut) } else { quote!() };
                match ty {
                    None => quote!(let #m #n = #v;),
                    Some(t) => {
                        let t = t.to_rust_tokens();
                        quote!(let #m #n: #t = #v;)
                    }
                }
            }
        }
    }
}

/// `{ stmt; stmt; tail }` block.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub stmts: Vec<Stmt>,
}

impl ToRustTokens for Block {
    fn to_rust_tokens(&self) -> TokenStream {
        let s = self.stmts.iter().map(ToRustTokens::to_rust_tokens);
        quote!({ #(#s)* })
    }
}

// ============================================================================
// FN + IMPL — the impl block a derive macro produces
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FnParam {
    pub name: String,
    pub ty: TypeRef,
}

impl ToRustTokens for FnParam {
    fn to_rust_tokens(&self) -> TokenStream {
        if self.name == "self" {
            return match &self.ty.reference {
                Some(RefKind::Shared { .. }) => quote!(&self),
                Some(RefKind::Mut { .. }) => quote!(&mut self),
                None => quote!(self),
            };
        }
        let name = syn::Ident::new(&self.name, proc_macro2::Span::call_site());
        let ty = self.ty.to_rust_tokens();
        quote!(#name: #ty)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FnSig {
    pub name: Ident,
    #[serde(default, skip_serializing_if = "Generics::is_empty")]
    pub generics: Generics,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<FnParam>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_type: Option<TypeRef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fn {
    pub sig: FnSig,
    pub body: Block,
}

impl ToRustTokens for Fn {
    fn to_rust_tokens(&self) -> TokenStream {
        let name = self.sig.name.to_rust_tokens();
        let gens = self.sig.generics.to_rust_tokens();
        let params = self.sig.params.iter().map(ToRustTokens::to_rust_tokens);
        let ret = match &self.sig.return_type {
            None => quote!(),
            Some(t) => {
                let t = t.to_rust_tokens();
                quote!(-> #t)
            }
        };
        let body = self.body.to_rust_tokens();
        quote!(fn #name #gens (#(#params),*) #ret #body)
    }
}

/// `impl <Trait> for <TypeRef> { fn… fn… }`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Impl {
    #[serde(default, skip_serializing_if = "Generics::is_empty")]
    pub generics: Generics,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trait_ref: Option<TypeRef>,
    pub self_type: TypeRef,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Fn>,
}

impl ToRustTokens for Impl {
    fn to_rust_tokens(&self) -> TokenStream {
        let gens = self.generics.to_rust_tokens();
        let target = self.self_type.to_rust_tokens();
        let trait_for = match &self.trait_ref {
            None => quote!(),
            Some(t) => {
                let t = t.to_rust_tokens();
                quote!(#t for)
            }
        };
        let items = self.items.iter().map(ToRustTokens::to_rust_tokens);
        quote!(impl #gens #trait_for #target { #(#items)* })
    }
}

/// `use a::b::c;` — emitted at the top of a generated proc-macro crate's lib.rs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UseStmt {
    pub path: Vec<Ident>,
}

impl ToRustTokens for UseStmt {
    fn to_rust_tokens(&self) -> TokenStream {
        let segs: Vec<_> = self.path.iter().map(ToRustTokens::to_rust_tokens).collect();
        quote!(use #(#segs)::*;)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prettyplease::unparse;
    use syn::{File, parse2};

    fn render(item: TokenStream) -> String {
        let wrapped: TokenStream = quote!(#item);
        let f: File = parse2(quote!( #wrapped )).expect("parse file");
        unparse(&f)
    }

    #[test]
    fn a_string_renders_escaped_and_parses_back_to_its_value() {
        let value = "say \"hi\"\\ \n\t\u{0} é 字 }";
        let e = Expr::Str {
            value: value.to_string(),
        };
        let lit: syn::LitStr = syn::parse2(e.to_rust_tokens()).expect("a string literal");
        assert_eq!(lit.value(), value);
        let json = serde_json::to_string(&e).expect("json");
        assert!(json.contains("\"kind\":\"str\""), "{json}");
    }

    #[test]
    fn ident_roundtrips() {
        let id = Ident::new("Foo");
        assert_eq!(id.to_rust_tokens().to_string(), "Foo");
    }

    #[test]
    fn type_ref_simple() {
        let t = TypeRef::simple("String");
        assert_eq!(t.to_rust_tokens().to_string(), "String");
    }

    #[test]
    fn type_ref_generic() {
        let t = TypeRef::generic("Vec", vec![TypeRef::simple("u8")]);
        assert_eq!(t.to_rust_tokens().to_string(), "Vec < u8 >");
    }

    #[test]
    fn impl_with_method_renders() {
        let i = Impl {
            generics: Generics::default(),
            trait_ref: Some(TypeRef::simple("StaticName")),
            self_type: TypeRef::simple("Foo"),
            items: vec![Fn {
                sig: FnSig {
                    name: Ident::new("type_name"),
                    generics: Generics::default(),
                    params: vec![],
                    return_type: Some(TypeRef {
                        ident: Ident::new("str"),
                        generics: vec![],
                        reference: Some(RefKind::shared_lifetime("static")),
                    }),
                },
                body: Block {
                    stmts: vec![Stmt::Tail {
                        expr: Expr::Literal {
                            value: "\"Foo\"".to_string(),
                        },
                    }],
                },
            }],
        };
        let rendered = render(i.to_rust_tokens());
        assert!(rendered.contains("impl StaticName for Foo"));
        assert!(rendered.contains("fn type_name"));
    }

    #[test]
    fn serde_round_trip_impl() {
        let i = Impl {
            generics: Generics::default(),
            trait_ref: Some(TypeRef::simple("Greet")),
            self_type: TypeRef::simple("Bar"),
            items: vec![],
        };
        let j = serde_json::to_string(&i).unwrap();
        let back: Impl = serde_json::from_str(&j).unwrap();
        assert_eq!(i, back);
    }
}
