use std::fmt::Write as _;

use proptest::prelude::*;
use rust_formatter::rust_pass::Pass;

const NAMES: [&str; 7] = ["a", "b", "c", "x", "y", "z", "out"];
const CALLEES: [&str; 4] = ["go", "run", "combine", "Project::new"];
const METHODS: [&str; 4] = ["push", "len", "clip_for", "normalize"];
const ASSERTIONS: [&str; 5] = [
    "assert",
    "assert_eq",
    "debug_assert",
    "debug_assert_ne",
    "prop_assert",
];
const PATHS: [&str; 3] = ["std::fmt", "std::collections::BTreeMap", "super::*"];
const DERIVES: [&str; 13] = [
    "Clone",
    "Copy",
    "Debug",
    "Default",
    "Hash",
    "PartialEq",
    "Eq",
    "PartialOrd",
    "Ord",
    "Serialize",
    "serde::Deserialize",
    "std::fmt::Debug",
    "::core::hash::Hash",
];
const LINT_LEVELS: [&str; 5] = ["allow", "warn", "deny", "forbid", "expect"];
const LINTS: [&str; 6] = [
    "dead_code",
    "unused",
    "clippy::pedantic",
    "clippy::too_many_lines",
    "missing_docs",
    "rustdoc::all",
];
const PLAIN_ATTRIBUTES: [&str; 14] = [
    "must_use",
    "inline",
    "inline(always)",
    "cold",
    "track_caller",
    "non_exhaustive",
    "deprecated",
    "deprecated(note = \"old\")",
    "repr(C)",
    "cfg(test)",
    "cfg_attr(test, derive(Debug, Clone))",
    "doc = \"attribute doc\"",
    "serde(rename_all = \"camelCase\")",
    "cfg_attr(rustfmt, rustfmt::skip)",
];
const WORDS: [&str; 6] = ["why", "note", "keep this", "see below", "a b c", "todo"];
const INDENT: &str = "    ";

#[derive(Clone, Copy, Debug)]
pub enum CommentKind {
    Line,
    Block,
    OuterDoc,
}

#[derive(Clone, Debug)]
pub enum Attribute {
    Derive(Vec<&'static str>),
    Lint {
        level: &'static str,
        lints: Vec<&'static str>,
        reason: bool,
    },
    Plain(&'static str),
    Skip,
}

#[derive(Clone, Debug)]
pub enum Prefix {
    Attribute(Attribute),
    Comment(CommentKind, &'static str),
}

#[derive(Clone, Debug)]
pub struct Spaced<T> {
    blank_before: usize,
    node: T,
}

#[derive(Clone, Debug)]
pub struct Block {
    stmts: Vec<Spaced<Statement>>,
    tail: Option<Vec<&'static str>>,
}

#[derive(Clone, Debug)]
pub struct Statement {
    prefix: Vec<Prefix>,
    kind: StatementKind,
    trailing: Option<&'static str>,
}

#[derive(Clone, Debug)]
pub enum Init {
    Call(&'static str, Vec<&'static str>),
    Method(&'static str, &'static str, Vec<&'static str>),
    Literal(u8),
    Block { skip: bool, block: Block },
    Closure(Block),
}

#[derive(Clone, Debug)]
pub enum StatementKind {
    Let {
        mutable: bool,
        name: &'static str,
        init: Init,
    },
    Assert(&'static str, Vec<&'static str>),
    Call(&'static str, Vec<&'static str>),
    Method(&'static str, &'static str, Vec<&'static str>),
    Assign(&'static str, &'static str),
    Print(Vec<&'static str>),
    If {
        condition: &'static str,
        then: Block,
        otherwise: Option<Block>,
    },
    ForEach(&'static str, Block),
    Use(&'static str),
    Macro(Vec<Spaced<Statement>>),
    Comment(CommentKind, &'static str),
}

#[derive(Clone, Debug)]
pub enum Item {
    Fn {
        prefix: Vec<Prefix>,
        body: Block,
    },
    Struct {
        prefix: Vec<Prefix>,
        fields: Vec<&'static str>,
    },
    Impl(Vec<Spaced<Item>>),
    MacroRules(Vec<Spaced<Statement>>),
}

#[derive(Clone, Debug)]
pub struct Source {
    inner: Vec<Attribute>,
    items: Vec<Spaced<Item>>,
}

impl Source {
    pub fn render(&self) -> String {
        let mut out = String::new();

        for attribute in &self.inner {
            out.push_str("#!");
            out.push_str(&attribute.render(false));
            out.push('\n');
        }

        for item in &self.items {
            blank_lines(&mut out, item.blank_before);
            item.node.render(&mut out, 0, false);
        }
        out
    }
}

impl Attribute {
    fn render(&self, skipped: bool) -> String {
        let gap = if skipped { ",  " } else { ", " };
        match self {
            Self::Derive(paths) => format!("[derive({})]", paths.join(gap)),

            Self::Lint {
                level,
                lints,
                reason,
            } => {
                let reason = if *reason {
                    format!("{gap}reason = \"because\"")
                } else {
                    String::new()
                };
                format!("[{level}({}{reason})]", lints.join(gap))
            }

            Self::Plain(text) => format!("[{text}]"),
            Self::Skip => "[rustfmt::skip]".to_owned(),
        }
    }
}

impl Prefix {
    fn is_skip(&self) -> bool {
        matches!(self, Self::Attribute(Attribute::Skip))
    }

    fn render(&self, out: &mut String, depth: usize, skipped: bool) {
        indent(out, depth);

        match self {
            Self::Attribute(attribute) => {
                out.push('#');
                out.push_str(&attribute.render(skipped));
            }

            Self::Comment(kind, text) => out.push_str(&comment(*kind, text)),
        }

        out.push('\n');
    }
}

impl Block {
    fn render(&self, out: &mut String, depth: usize, skipped: bool) {
        for stmt in &self.stmts {
            blank_lines(out, stmt.blank_before);
            stmt.node.render(out, depth, skipped);
        }

        if let Some(tail) = &self.tail {
            indent(out, depth);
            out.push_str(&tail.join(if skipped { "  +  " } else { " + " }));
            out.push('\n');
        }
    }

    fn render_braced(&self, out: &mut String, depth: usize, skipped: bool) {
        out.push_str("{\n");
        self.render(out, depth + 1, skipped);
        indent(out, depth);
        out.push('}');
    }
}

impl Statement {
    fn render(&self, out: &mut String, depth: usize, skipped: bool) {
        let skipped = skipped || self.prefix.iter().any(Prefix::is_skip);

        for prefix in &self.prefix {
            prefix.render(out, depth, skipped);
        }

        indent(out, depth);

        let single_line = self.kind.render(out, depth, skipped);

        if single_line && let Some(text) = self.trailing {
            out.push_str(" // ");
            out.push_str(text);
        }

        out.push('\n');
    }
}

impl StatementKind {
    fn render(&self, out: &mut String, depth: usize, skipped: bool) -> bool {
        match self {
            Self::Let {
                mutable,
                name,
                init,
            } => {
                out.push_str(if *mutable { "let mut " } else { "let " });
                out.push_str(name);
                out.push_str(if skipped { "  =  " } else { " = " });

                let single_line = init.render(out, depth, skipped);

                out.push(';');
                single_line
            }

            Self::Assert(name, args) => {
                let _ = write!(out, "{name}!{};", arguments(args, skipped));
                true
            }

            Self::Call(callee, args) => {
                let _ = write!(out, "{callee}{};", arguments(args, skipped));
                true
            }

            Self::Method(receiver, method, args) => {
                let _ = write!(out, "{receiver}.{method}{};", arguments(args, skipped));
                true
            }

            Self::Assign(target, value) => {
                let _ = write!(out, "{target} = {value};");
                true
            }

            Self::Print(args) => {
                let mut all = vec!["\"{}\""];

                all.extend(args);

                let _ = write!(out, "println!{};", arguments(&all, skipped));
                true
            }

            Self::If {
                condition,
                then,
                otherwise,
            } => {
                let _ = write!(out, "if {condition} ");

                then.render_braced(out, depth, skipped);

                if let Some(otherwise) = otherwise {
                    out.push_str(" else ");
                    otherwise.render_braced(out, depth, skipped);
                }
                false
            }

            Self::ForEach(receiver, body) => {
                let _ = write!(out, "{receiver}.iter().for_each(|item| ");

                body.render_braced(out, depth, skipped);
                out.push_str(");");
                false
            }

            Self::Use(path) => {
                let _ = write!(out, "use {path};");
                true
            }

            Self::Macro(body) => {
                out.push_str("m! {\n");

                for stmt in body {
                    blank_lines(out, stmt.blank_before);
                    stmt.node.render(out, depth + 1, skipped);
                }

                indent(out, depth);
                out.push('}');
                false
            }

            Self::Comment(kind, text) => {
                out.push_str(&comment(*kind, text));
                false
            }
        }
    }
}

impl Init {
    fn render(&self, out: &mut String, depth: usize, skipped: bool) -> bool {
        match self {
            Self::Call(callee, args) => {
                let _ = write!(out, "{callee}{}", arguments(args, skipped));
                true
            }

            Self::Method(receiver, method, args) => {
                let _ = write!(out, "{receiver}.{method}{}", arguments(args, skipped));
                true
            }

            Self::Literal(value) => {
                out.push_str(&value.to_string());
                true
            }

            Self::Block { skip, block } => {
                if *skip {
                    out.push_str("#[rustfmt::skip] ");
                }

                block.render_braced(out, depth, skipped || *skip);
                false
            }

            Self::Closure(block) => {
                out.push_str("|| ");
                block.render_braced(out, depth, skipped);
                false
            }
        }
    }
}

impl Item {
    fn render(&self, out: &mut String, depth: usize, skipped: bool) {
        match self {
            Self::Fn { prefix, body } => {
                let skipped = skipped || prefix.iter().any(Prefix::is_skip);

                for line in prefix {
                    line.render(out, depth, skipped);
                }

                indent(out, depth);
                out.push_str("fn f() ");
                body.render_braced(out, depth, skipped);
                out.push('\n');
            }

            Self::Struct { prefix, fields } => {
                let skipped = skipped || prefix.iter().any(Prefix::is_skip);

                for line in prefix {
                    line.render(out, depth, skipped);
                }

                indent(out, depth);
                out.push_str("struct S {\n");

                for field in fields {
                    indent(out, depth + 1);

                    let _ = writeln!(out, "{field}: u8,");
                }

                indent(out, depth);
                out.push_str("}\n");
            }

            Self::Impl(methods) => {
                indent(out, depth);
                out.push_str("impl S {\n");

                for method in methods {
                    blank_lines(out, method.blank_before);
                    method.node.render(out, depth + 1, skipped);
                }

                indent(out, depth);
                out.push_str("}\n");
            }

            Self::MacroRules(body) => {
                indent(out, depth);
                out.push_str("macro_rules! m {\n");
                indent(out, depth + 1);
                out.push_str("() => {\n");

                for stmt in body {
                    blank_lines(out, stmt.blank_before);
                    stmt.node.render(out, depth + 2, skipped);
                }

                indent(out, depth + 1);
                out.push_str("};\n");
                indent(out, depth);
                out.push_str("}\n");
            }
        }
    }
}

fn indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str(INDENT);
    }
}

fn blank_lines(out: &mut String, count: usize) {
    for _ in 0..count {
        out.push('\n');
    }
}

fn comment(kind: CommentKind, text: &str) -> String {
    match kind {
        CommentKind::Line => format!("// {text}"),
        CommentKind::Block => format!("/* {text} */"),
        CommentKind::OuterDoc => format!("/// {text}"),
    }
}

fn arguments(args: &[&str], skipped: bool) -> String {
    if skipped {
        format!("(  {}  )", args.join(",   "))
    } else {
        format!("({})", args.join(", "))
    }
}

pub fn arb_pass() -> impl Strategy<Value = Pass> {
    (any::<bool>(), prop::option::weighted(0.9, 1usize..=3)).prop_map(
        |(sort_attributes, max_blank_lines)| Pass {
            sort_attributes,
            max_blank_lines,
        },
    )
}

pub fn arb_source() -> impl Strategy<Value = Source> {
    (
        prop::collection::vec(arb_inner_attribute(), 0..=2),
        prop::collection::vec(spaced(arb_item()), 1..=4),
    )
        .prop_map(|(inner, items)| Source { inner, items })
}

fn arb_inner_attribute() -> impl Strategy<Value = Attribute> {
    prop_oneof![
        8 => arb_lint(),
        1 => Just(Attribute::Skip),
    ]
}

fn spaced<T: std::fmt::Debug>(node: impl Strategy<Value = T>) -> impl Strategy<Value = Spaced<T>> {
    (arb_blank_lines(), node).prop_map(|(blank_before, node)| Spaced { blank_before, node })
}

fn arb_blank_lines() -> impl Strategy<Value = usize> {
    prop_oneof![
        6 => Just(0usize),
        3 => Just(1usize),
        1 => 2usize..=3,
    ]
}

fn arb_item() -> impl Strategy<Value = Item> {
    prop_oneof![
        5 => arb_fn(),
        2 => (arb_prefix(), prop::collection::vec(prop::sample::select(&NAMES[..]), 1..=3))
            .prop_map(|(prefix, fields)| Item::Struct { prefix, fields }),
        2 => prop::collection::vec(spaced(arb_fn()), 1..=3).prop_map(Item::Impl),
        1 => prop::collection::vec(spaced(arb_statement(0)), 1..=4).prop_map(Item::MacroRules),
    ]
}

fn arb_fn() -> impl Strategy<Value = Item> {
    (arb_prefix(), arb_block(2)).prop_map(|(prefix, body)| Item::Fn { prefix, body })
}

fn arb_prefix() -> impl Strategy<Value = Vec<Prefix>> {
    prop::collection::vec(
        prop_oneof![
            8 => arb_attribute().prop_map(Prefix::Attribute),
            2 => (arb_comment_kind(), arb_word()).prop_map(|(kind, text)| Prefix::Comment(kind, text)),
        ],
        0..=5,
    )
}

fn arb_statement_prefix() -> impl Strategy<Value = Vec<Prefix>> {
    prop::collection::vec(
        prop_oneof![
            3 => arb_lint().prop_map(Prefix::Attribute),
            2 => Just(Prefix::Attribute(Attribute::Skip)),
            1 => Just(Prefix::Attribute(Attribute::Plain("cfg(test)"))),
            1 => Just(Prefix::Attribute(Attribute::Plain("must_use"))),
            2 => arb_word().prop_map(|text| Prefix::Comment(CommentKind::Line, text)),
        ],
        0..=2,
    )
}

fn arb_attribute() -> impl Strategy<Value = Attribute> {
    prop_oneof![
        3 => prop::sample::subsequence(DERIVES.to_vec(), 1..=6)
            .prop_shuffle()
            .prop_map(Attribute::Derive),
        3 => arb_lint(),
        5 => prop::sample::select(&PLAIN_ATTRIBUTES[..]).prop_map(Attribute::Plain),
        1 => Just(Attribute::Skip),
    ]
}

fn arb_lint() -> impl Strategy<Value = Attribute> {
    (
        prop::sample::select(&LINT_LEVELS[..]),
        prop::sample::subsequence(LINTS.to_vec(), 1..=4).prop_shuffle(),
        prop::bool::weighted(0.2),
    )
        .prop_map(|(level, lints, reason)| Attribute::Lint {
            level,
            lints,
            reason,
        })
}

fn arb_comment_kind() -> impl Strategy<Value = CommentKind> {
    prop_oneof![
        Just(CommentKind::Line),
        Just(CommentKind::Block),
        Just(CommentKind::OuterDoc),
    ]
}

fn arb_word() -> impl Strategy<Value = &'static str> {
    prop::sample::select(&WORDS[..])
}

fn arb_name() -> impl Strategy<Value = &'static str> {
    prop::sample::select(&NAMES[..])
}

fn arb_args() -> impl Strategy<Value = Vec<&'static str>> {
    prop::collection::vec(arb_name(), 0..=3)
}

fn arb_block(depth: u32) -> BoxedStrategy<Block> {
    (
        prop::collection::vec(spaced(arb_statement(depth)), 0..=6),
        prop::option::weighted(0.25, prop::collection::vec(arb_name(), 1..=2)),
    )
        .prop_map(|(stmts, tail)| Block { stmts, tail })
        .boxed()
}

fn arb_statement(depth: u32) -> BoxedStrategy<Statement> {
    (
        arb_statement_prefix(),
        arb_statement_kind(depth),
        prop::option::weighted(0.15, arb_word()),
    )
        .prop_map(|(prefix, kind, trailing)| {
            let prefix = match kind {
                StatementKind::Comment(..) => Vec::new(),
                _ => prefix,
            };
            Statement {
                prefix,
                kind,
                trailing,
            }
        })
        .boxed()
}

fn arb_statement_kind(depth: u32) -> BoxedStrategy<StatementKind> {
    let flat = prop_oneof![
        8 => (any::<bool>(), arb_name(), arb_flat_init())
            .prop_map(|(mutable, name, init)| StatementKind::Let { mutable, name, init }),
        4 => (prop::sample::select(&ASSERTIONS[..]), prop::collection::vec(arb_name(), 1..=2))
            .prop_map(|(name, args)| StatementKind::Assert(name, args)),
        3 => (prop::sample::select(&CALLEES[..]), arb_args())
            .prop_map(|(callee, args)| StatementKind::Call(callee, args)),
        3 => (arb_name(), prop::sample::select(&METHODS[..]), arb_args())
            .prop_map(|(receiver, method, args)| StatementKind::Method(receiver, method, args)),
        1 => (arb_name(), arb_name()).prop_map(|(target, value)| StatementKind::Assign(target, value)),
        1 => arb_args().prop_map(StatementKind::Print),
        1 => prop::sample::select(&PATHS[..]).prop_map(StatementKind::Use),
        2 => (prop_oneof![Just(CommentKind::Line), Just(CommentKind::Block)], arb_word())
            .prop_map(|(kind, text)| StatementKind::Comment(kind, text)),
    ];

    if depth == 0 {
        return flat.boxed();
    }

    let inner = depth - 1;
    prop_oneof![
        12 => flat,
        2 => (arb_name(), arb_block(inner), prop::option::weighted(0.4, arb_block(inner)))
            .prop_map(|(condition, then, otherwise)| StatementKind::If { condition, then, otherwise }),
        2 => (arb_name(), arb_block(inner)).prop_map(|(receiver, body)| StatementKind::ForEach(receiver, body)),
        2 => (any::<bool>(), arb_name(), arb_nested_init(inner))
            .prop_map(|(mutable, name, init)| StatementKind::Let { mutable, name, init }),
        1 => prop::collection::vec(spaced(arb_statement(0)), 1..=4).prop_map(StatementKind::Macro),
    ]
    .boxed()
}

fn arb_flat_init() -> impl Strategy<Value = Init> {
    prop_oneof![
        3 => (prop::sample::select(&CALLEES[..]), arb_args()).prop_map(|(callee, args)| Init::Call(callee, args)),
        3 => (arb_name(), prop::sample::select(&METHODS[..]), arb_args())
            .prop_map(|(receiver, method, args)| Init::Method(receiver, method, args)),
        1 => any::<u8>().prop_map(Init::Literal),
    ]
}

fn arb_nested_init(depth: u32) -> impl Strategy<Value = Init> {
    prop_oneof![
        (prop::bool::weighted(0.4), arb_block(depth))
            .prop_map(|(skip, block)| Init::Block { skip, block }),
        arb_block(depth).prop_map(Init::Closure),
    ]
}
