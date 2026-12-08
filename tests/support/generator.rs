use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
};

use proptest::prelude::*;
use rust_formatter::{
    ArrayStyle, InlineTableStyle, PackageOrder, Spacing, TomlIndent, TomlStyle, TomlVersion,
    TrailingComma,
};

use super::{comments, styles::Profile};

const KEY_POOL: &[&str] = &[
    "a",
    "b",
    "c",
    "key",
    "name",
    "x-y",
    "z_1",
    "0",
    "true",
    "with space",
    "dot.ted",
    "",
    "版",
    "quote\"d",
];

const PAD_POOL: &[&str] = &["", "", "", "", " ", "  ", "\t"];

const STRING_POOL: &[&str] = &[
    "",
    "plain",
    "with space",
    "has # hash",
    "has \" quote",
    "has ' apostrophe",
    "back\\slash",
    "tab\there",
    "new\nline",
    "trailing ",
    "版 unicode",
    "# leading hash",
    "= equals",
    "[bracket]",
    "{brace}",
];

const DATETIME_POOL: &[&str] = &[
    "1979-05-27T07:32:00Z",
    "1979-05-27T00:32:00-07:00",
    "1979-05-27T07:32:00.999999Z",
    "1979-05-27T07:32:00",
    "1979-05-27",
    "07:32:00",
    "00:32:00.999999",
];

const COMMENT_POOL: &[&str] = &[
    "a comment",
    "",
    "  padded  ",
    "with \"quotes\" and 'apostrophes'",
    "### hashes",
    "unicode 版",
    "key = \"looks like toml\"",
];

const UNICODE_WHITESPACE_COMMENT_POOL: &[&str] = &[
    "\u{a0}no-break edges\u{a0}",
    " \u{3000}ideographic",
    "em space\u{2003}",
    "\u{a0}",
    "\u{2028}line separator",
];

const DIRECTIVE_POOL: &[&str] = &[
    " fmt: off",
    " fmt: on",
    " taplo: fmt-off",
    " taplo: fmt-on",
    " rust-formatter: fmt-off",
    " rust-formatter: fmt-on",
];

const CRATE_POOL: &[&str] = &[
    "serde",
    "tokio",
    "anyhow",
    "zzz",
    "aaa",
    "x8",
    "x16",
    "Bee",
    "_x",
    "rand_core",
];

const VERSION_POOL: &[&str] = &["1", "1.0.219", "0.3", "=2.1.0", "^0.4.1", "*"];

const FEATURE_POOL: &[&str] = &["std", "derive", "full", "alloc", "dep:serde", "zz", "a"];

const DEP_FIELDS: &[&str] = &[
    "version",
    "features",
    "path",
    "optional",
    "default-features",
    "git",
    "package",
    "workspace",
];

const PACKAGE_FIELDS: &[&str] = &[
    "name",
    "version",
    "edition",
    "description",
    "authors",
    "license",
    "keywords",
    "categories",
    "readme",
    "zzz",
];

const FEATURE_NAMES: &[&str] = &["default", "std", "full", "serde", "x16", "x8"];

const WORKSPACE_FIELDS: &[&str] = &["members", "exclude", "default-members", "resolver"];

const TARGET_FIELDS: &[&str] = &["name", "path", "test", "required-features"];

const CARGO_ROOTS: &[&str] = &[
    "package",
    "lib",
    "bin",
    "example",
    "test",
    "bench",
    "features",
    "dependencies",
    "dev-dependencies",
    "build-dependencies",
    "target",
    "badges",
    "lints",
    "workspace",
    "profile",
    "patch",
    "replace",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyStyle {
    Bare,
    Basic,
    Literal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenKey {
    pub logical: String,
    pub style: KeyStyle,
}

impl GenKey {
    fn bare(logical: &str) -> Self {
        Self {
            logical: logical.to_owned(),
            style: KeyStyle::Bare,
        }
    }

    pub fn render(&self) -> String {
        match self.style {
            KeyStyle::Bare if is_bare_key(&self.logical) => self.logical.clone(),
            KeyStyle::Literal if can_be_literal(&self.logical) => {
                format!("'{}'", self.logical)
            }
            _ => render_basic_string(&self.logical),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrStyle {
    Basic,
    Literal,
    MlBasic,
    MlLiteral,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntStyle {
    Dec,
    Plus,
    Underscore,
    Hex,
    Oct,
    Bin,
}

#[derive(Clone, Debug, Default)]
pub struct Notes {
    pub above: Option<String>,
    pub after_value: Option<String>,
    pub after_comma: Option<String>,
}

static NO_NOTES: Notes = Notes::NONE;

impl Notes {
    const NONE: Self = Self {
        above: None,
        after_value: None,
        after_comma: None,
    };

    fn any(&self) -> bool {
        self.above.is_some() || self.after_value.is_some() || self.after_comma.is_some()
    }

    fn follows_value(&self) -> bool {
        self.after_value.is_some() || self.after_comma.is_some()
    }
}

#[derive(Clone, Debug)]
pub struct InlineEntry {
    pub path: Vec<GenKey>,
    pub value: GenValue,
    pub notes: Notes,
    pub after_eq: Option<String>,
}

#[derive(Clone, Debug)]
pub enum GenValue {
    Str(String, StrStyle),
    Int(i64, IntStyle),
    Float(f64),
    Bool(bool),
    Datetime(String),
    Array {
        items: Vec<GenValue>,
        multiline: bool,
        trailing_comma: bool,
        notes: Vec<Notes>,
        tail: Option<String>,
    },
    Inline {
        entries: Vec<InlineEntry>,
        multiline: bool,
        trailing_comma: bool,
        tail: Option<String>,
    },
}

impl GenValue {
    pub fn render(&self, depth: usize) -> String {
        let mut out = String::new();

        self.push(&mut out, depth);
        out
    }

    fn is_container(&self) -> bool {
        matches!(self, Self::Array { .. } | Self::Inline { .. })
    }

    fn push(&self, out: &mut String, depth: usize) {
        match self {
            GenValue::Str(text, style) => out.push_str(&render_string(text, *style)),
            GenValue::Int(value, style) => out.push_str(&render_int(*value, *style)),
            GenValue::Float(value) => out.push_str(&render_float(*value)),
            GenValue::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            GenValue::Datetime(value) => out.push_str(value),
            GenValue::Array {
                items,
                multiline,
                trailing_comma,
                notes,
                tail,
            } => push_array(
                out,
                items,
                Layout {
                    multiline: *multiline,
                    trailing_comma: *trailing_comma,
                    tail: tail.as_ref(),
                    depth,
                },
                notes,
            ),
            GenValue::Inline {
                entries,
                multiline,
                trailing_comma,
                tail,
            } => push_inline(
                out,
                entries,
                Layout {
                    multiline: *multiline,
                    trailing_comma: *trailing_comma,
                    tail: tail.as_ref(),
                    depth,
                },
            ),
        }
    }
}

#[derive(Clone, Copy)]
struct Layout<'a> {
    multiline: bool,
    trailing_comma: bool,
    tail: Option<&'a String>,
    depth: usize,
}

impl Layout<'_> {
    fn pad(&self) -> String {
        INDENT.repeat(self.depth + 1)
    }

    fn comma_after(&self, index: usize, len: usize) -> bool {
        index + 1 < len || self.trailing_comma
    }

    fn close(&self, out: &mut String, has_items: bool, bracket: char) {
        if self.multiline {
            push_own_line(out, &self.pad(), self.tail);
            if has_items || self.tail.is_some() {
                out.push('\n');
                out.push_str(&INDENT.repeat(self.depth));
            }
        }
        out.push(bracket);
    }
}

fn push_comment(out: &mut String, comment: &str) {
    out.push_str(" #");
    out.push_str(comment);
}

fn push_own_line(out: &mut String, pad: &str, comment: Option<&String>) {
    if let Some(comment) = comment {
        out.push('\n');
        out.push_str(pad);
        out.push('#');
        out.push_str(comment);
    }
}

fn push_separator(out: &mut String, layout: Layout<'_>, comma: bool, notes: &Notes) {
    if layout.multiline
        && let Some(comment) = &notes.after_value
    {
        push_comment(out, comment);
        if comma {
            out.push('\n');
            out.push_str(&layout.pad());
        }
    }
    if comma {
        out.push(',');
        if layout.multiline
            && let Some(comment) = &notes.after_comma
        {
            push_comment(out, comment);
        }
    }
}

fn push_array(out: &mut String, items: &[GenValue], layout: Layout<'_>, notes: &[Notes]) {
    out.push('[');

    let pad = layout.pad();

    for (index, item) in items.iter().enumerate() {
        let note = notes.get(index).unwrap_or(&NO_NOTES);

        if layout.multiline {
            push_own_line(out, &pad, note.above.as_ref());
            out.push('\n');
            out.push_str(&pad);
        } else if index > 0 {
            out.push(' ');
        }
        item.push(out, layout.depth + 1);
        push_separator(out, layout, layout.comma_after(index, items.len()), note);
    }
    layout.close(out, !items.is_empty(), ']');
}

fn push_inline(out: &mut String, entries: &[InlineEntry], layout: Layout<'_>) {
    if entries.is_empty() && !(layout.multiline && layout.tail.is_some()) {
        out.push_str("{}");
        return;
    }

    out.push('{');

    let pad = layout.pad();

    for (index, entry) in entries.iter().enumerate() {
        if layout.multiline {
            push_own_line(out, &pad, entry.notes.above.as_ref());
            out.push('\n');
            out.push_str(&pad);
        } else {
            out.push(' ');
        }
        out.push_str(&render_path(&entry.path, &KeyPad::default()));
        out.push_str(" =");
        match (&entry.after_eq, layout.multiline) {
            (Some(comment), true) => {
                push_comment(out, comment);
                out.push('\n');
                out.push_str(&pad);
            }
            _ => out.push(' '),
        }
        entry.value.push(out, layout.depth + 1);
        push_separator(
            out,
            layout,
            layout.comma_after(index, entries.len()),
            &entry.notes,
        );
    }
    if layout.multiline {
        layout.close(out, true, '}');
    } else {
        out.push_str(" }");
    }
}

const INDENT: &str = "    ";

#[derive(Clone, Debug, Default)]
pub struct Lead {
    pub blanks: usize,
    pub comments: Vec<String>,
    pub detached_by: usize,
}

impl Lead {
    fn render(&self, out: &mut String) {
        for _ in 0..self.blanks {
            out.push('\n');
        }
        for comment in &self.comments {
            out.push('#');
            out.push_str(comment);
            out.push('\n');
        }
        if !self.comments.is_empty() {
            for _ in 0..self.detached_by {
                out.push('\n');
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct KeyPad {
    pub before_dot: String,
    pub after_dot: String,
    pub open: String,
    pub close: String,
}

#[derive(Clone, Debug)]
pub struct Pair {
    pub lead: Lead,
    pub path: Vec<GenKey>,
    pub pad: KeyPad,
    pub value: GenValue,
    pub trailing: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Body {
    Pair(Pair),
    Table {
        header: Vec<GenKey>,
        pad: KeyPad,
        array_of_tables: bool,
        trailing: Option<String>,
        pairs: Vec<Pair>,
    },
}

#[derive(Clone, Debug)]
pub struct Item {
    pub lead: Lead,
    pub body: Body,
}

#[derive(Clone, Debug)]
pub struct GenDoc {
    pub items: Vec<Item>,
    pub trailer: Lead,
    pub final_newline: bool,
}

impl GenDoc {
    pub fn render(&self) -> String {
        let mut out = String::new();

        for item in &self.items {
            item.lead.render(&mut out);
            match &item.body {
                Body::Pair(pair) => render_pair(pair, &mut out),
                Body::Table {
                    header,
                    pad,
                    array_of_tables,
                    trailing,
                    pairs,
                } => {
                    let path = render_path(header, pad);
                    let (open, close) = (&pad.open, &pad.close);

                    if *array_of_tables {
                        let _ = write!(out, "[[{open}{path}{close}]]");
                    } else {
                        let _ = write!(out, "[{open}{path}{close}]");
                    }
                    push_trailing(trailing.as_ref(), &mut out);
                    for pair in pairs {
                        pair.lead.render(&mut out);
                        render_pair(pair, &mut out);
                    }
                }
            }
        }
        self.trailer.render(&mut out);
        if !self.final_newline {
            while out.ends_with('\n') {
                out.pop();
            }
        }
        out
    }

    pub fn interleaves_headers(&self) -> bool {
        let headers: Vec<Vec<&str>> = self
            .items
            .iter()
            .filter_map(|item| match &item.body {
                Body::Table { header, .. } => {
                    Some(header.iter().map(|key| key.logical.as_str()).collect())
                }
                Body::Pair(_) => None,
            })
            .collect();
        let shared = |one: &[&str], other: &[&str]| {
            one.iter()
                .zip(other)
                .take_while(|(left, right)| left == right)
                .count()
        };

        (0..headers.len()).any(|first| {
            (first + 2..headers.len()).any(|last| {
                let common = shared(&headers[first], &headers[last]);

                common > 0
                    && headers[first + 1..last]
                        .iter()
                        .any(|between| shared(&headers[first], between) < common)
            })
        })
    }

    pub fn interleaves_dotted_keys_in_braces(&self) -> bool {
        self.items.iter().any(|item| match &item.body {
            Body::Pair(pair) => value_interleaves_dotted_keys(&pair.value),
            Body::Table { pairs, .. } => pairs
                .iter()
                .any(|pair| value_interleaves_dotted_keys(&pair.value)),
        })
    }

    pub fn shapes(&self) -> BTreeSet<Shape> {
        let mut shapes = BTreeSet::new();

        for item in &self.items {
            match &item.body {
                Body::Pair(pair) => value_shapes(&pair.value, &mut shapes),
                Body::Table { header, pairs, .. } => {
                    let cargo = is_cargo_header(header);
                    let deps = is_dependency_header(header);

                    if cargo {
                        shapes.insert(Shape::CargoTableName);
                    }
                    for pair in pairs {
                        if deps && is_cargo_conventions_candidate(pair) {
                            shapes.insert(Shape::CargoConventionsCandidate);
                        }
                        value_shapes(&pair.value, &mut shapes);
                    }
                }
            }
        }

        let unicode_edge =
            |ch: Option<char>| ch.is_some_and(|ch| ch.is_whitespace() && !ch.is_ascii());

        if comments::comments(&self.render())
            .iter()
            .any(|body| unicode_edge(body.chars().next()) || unicode_edge(body.chars().last()))
        {
            shapes.insert(Shape::UnicodeWhitespaceComment);
        }
        shapes
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Shape {
    CommentAfterValue,
    CommentAfterComma,
    CommentBeforeClose,
    CommentAfterNestedClose,
    DottedKeyInBraces,
    SingleKeyInlineWithComment,
    CargoTableName,
    CargoConventionsCandidate,
    UnicodeWhitespaceComment,
}

impl Shape {
    pub const ALL: [Self; 9] = [
        Self::CommentAfterValue,
        Self::CommentAfterComma,
        Self::CommentBeforeClose,
        Self::CommentAfterNestedClose,
        Self::DottedKeyInBraces,
        Self::SingleKeyInlineWithComment,
        Self::CargoTableName,
        Self::CargoConventionsCandidate,
        Self::UnicodeWhitespaceComment,
    ];
}

fn value_interleaves_dotted_keys(value: &GenValue) -> bool {
    match value {
        GenValue::Array { items, .. } => items.iter().any(value_interleaves_dotted_keys),
        GenValue::Inline { entries, .. } => {
            let heads: Vec<&str> = entries
                .iter()
                .map(|entry| entry.path[0].logical.as_str())
                .collect();
            let interleaved = (0..heads.len()).any(|first| {
                (first + 2..heads.len()).any(|last| {
                    heads[first] == heads[last]
                        && heads[first + 1..last]
                            .iter()
                            .any(|head| *head != heads[first])
                })
            });

            interleaved
                || entries
                    .iter()
                    .any(|entry| value_interleaves_dotted_keys(&entry.value))
        }
        _ => false,
    }
}

fn note_shapes(notes: &Notes, value: &GenValue, shapes: &mut BTreeSet<Shape>) {
    if notes.after_value.is_some() {
        shapes.insert(Shape::CommentAfterValue);
    }
    if notes.after_comma.is_some() {
        shapes.insert(Shape::CommentAfterComma);
    }
    if notes.follows_value() && value.is_container() {
        shapes.insert(Shape::CommentAfterNestedClose);
    }
}

fn value_shapes(value: &GenValue, shapes: &mut BTreeSet<Shape>) {
    match value {
        GenValue::Array {
            items, notes, tail, ..
        } => {
            if tail.is_some() {
                shapes.insert(Shape::CommentBeforeClose);
            }
            for (item, notes) in items.iter().zip(notes) {
                note_shapes(notes, item, shapes);
                value_shapes(item, shapes);
            }
        }
        GenValue::Inline { entries, tail, .. } => {
            if tail.is_some() {
                shapes.insert(Shape::CommentBeforeClose);
            }
            if let [entry] = entries.as_slice()
                && (entry.notes.any() || entry.after_eq.is_some() || tail.is_some())
            {
                shapes.insert(Shape::SingleKeyInlineWithComment);
            }
            for entry in entries {
                if entry.path.len() > 1 {
                    shapes.insert(Shape::DottedKeyInBraces);
                }
                note_shapes(&entry.notes, &entry.value, shapes);
                value_shapes(&entry.value, shapes);
            }
        }
        _ => {}
    }
}

fn is_cargo_header(header: &[GenKey]) -> bool {
    header
        .first()
        .is_some_and(|key| CARGO_ROOTS.contains(&key.logical.as_str()))
}

fn is_dependency_header(header: &[GenKey]) -> bool {
    header.last().is_some_and(|key| {
        matches!(
            key.logical.as_str(),
            "dependencies" | "dev-dependencies" | "build-dependencies"
        )
    })
}

fn is_cargo_conventions_candidate(pair: &Pair) -> bool {
    let GenValue::Inline { entries, .. } = &pair.value else {
        return false;
    };

    pair.path.len() == 1
        && matches!(
            entries.as_slice(),
            [InlineEntry { path, value: GenValue::Str(..), .. }]
                if path.len() == 1 && path[0].logical == "version"
        )
}

fn render_pair(pair: &Pair, out: &mut String) {
    out.push_str(&render_path(&pair.path, &pair.pad));
    out.push_str(" = ");
    out.push_str(&pair.value.render(0));
    push_trailing(pair.trailing.as_ref(), out);
}

fn push_trailing(trailing: Option<&String>, out: &mut String) {
    if let Some(comment) = trailing {
        push_comment(out, comment);
    }
    out.push('\n');
}

fn render_path(path: &[GenKey], pad: &KeyPad) -> String {
    let mut out = String::new();

    for (index, key) in path.iter().enumerate() {
        if index > 0 {
            out.push_str(&pad.before_dot);
            out.push('.');
            out.push_str(&pad.after_dot);
        }
        out.push_str(&key.render());
    }
    out
}

fn is_bare_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn can_be_literal(text: &str) -> bool {
    !text.contains('\'') && !text.contains('\n') && !text.contains('\r')
}

fn render_string(text: &str, style: StrStyle) -> String {
    match style {
        StrStyle::Literal if can_be_literal(text) => format!("'{text}'"),
        StrStyle::MlLiteral if can_be_literal(text) && !text.ends_with('\'') => {
            format!("'''\n{text}'''")
        }
        StrStyle::MlBasic => format!(
            "\"\"\"\n{}\"\"\"",
            text.replace('\\', "\\\\").replace('"', "\\\"")
        ),
        _ => render_basic_string(text),
    }
}

fn render_int(value: i64, style: IntStyle) -> String {
    match style {
        IntStyle::Plus if value >= 0 => format!("+{value}"),
        IntStyle::Underscore => {
            let digits = value.unsigned_abs().to_string();
            let grouped: Vec<String> = digits
                .as_bytes()
                .rchunks(3)
                .rev()
                .map(|chunk| String::from_utf8_lossy(chunk).into_owned())
                .collect();
            format!("{}{}", if value < 0 { "-" } else { "" }, grouped.join("_"))
        }
        IntStyle::Hex if value >= 0 => format!("0x{value:X}"),
        IntStyle::Oct if value >= 0 => format!("0o{value:o}"),
        IntStyle::Bin if value >= 0 => format!("0b{value:b}"),
        _ => value.to_string(),
    }
}

fn render_basic_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);

    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                let _ = write!(out, "\\u{:04X}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn render_float(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_owned();
    }
    if value.is_infinite() {
        return if value < 0.0 { "-inf" } else { "inf" }.to_owned();
    }

    let rendered = format!("{value:?}");
    if rendered.contains('.') || rendered.contains('e') || rendered.contains('E') {
        rendered
    } else {
        format!("{rendered}.0")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Claim {
    Value,
    Table,
    ArrayOfTables,
}

#[derive(Default)]
struct Namespace {
    claim: Option<Claim>,
    dotted: bool,
    children: BTreeMap<String, Namespace>,
}

impl Namespace {
    fn claim(&mut self, path: &[GenKey], kind: Claim) -> bool {
        let Some((last, parents)) = path.split_last() else {
            return false;
        };
        let header = kind != Claim::Value;

        let mut node = self;

        for segment in parents {
            node = node.children.entry(segment.logical.clone()).or_default();
            match node.claim {
                Some(Claim::Value | Claim::ArrayOfTables) => return false,
                Some(Claim::Table) if header && node.dotted => return false,
                _ => {}
            }
            if header && node.dotted {
                return false;
            }
            if node.claim.is_none() {
                node.claim = Some(Claim::Table);
                node.dotted = !header;
            }
        }

        let node = node.children.entry(last.logical.clone()).or_default();
        let vacant = node.claim.is_none() && node.children.is_empty() && !node.dotted;

        match kind {
            Claim::Value | Claim::Table if !vacant => return false,
            Claim::ArrayOfTables
                if !(vacant || (node.claim == Some(Claim::ArrayOfTables) && !node.dotted)) =>
            {
                return false;
            }
            _ => {}
        }
        node.claim = Some(kind);
        true
    }

    fn descend(&mut self, path: &[GenKey]) -> &mut Namespace {
        let mut node = self;

        for segment in path {
            node = node.children.entry(segment.logical.clone()).or_default();
        }
        node
    }
}

fn sanitize_pairs(pairs: Vec<Pair>, namespace: &mut Namespace, prefix: &[GenKey]) -> Vec<Pair> {
    let mut kept = Vec::new();

    for mut pair in pairs {
        let mut full = prefix.to_vec();

        full.extend(pair.path.iter().cloned());
        if namespace.claim(&full, Claim::Value) {
            pair.value = sanitize_value(pair.value);
            kept.push(pair);
        }
    }
    kept
}

fn sanitize_value(value: GenValue) -> GenValue {
    match value {
        GenValue::Array {
            items,
            multiline,
            trailing_comma,
            mut notes,
            tail,
        } => {
            let items: Vec<GenValue> = items.into_iter().map(sanitize_value).collect();

            notes.resize(items.len(), Notes::NONE);
            if !multiline {
                notes.fill(Notes::NONE);
            }
            GenValue::Array {
                trailing_comma: trailing_comma && !items.is_empty(),
                items,
                multiline,
                notes,
                tail: tail.filter(|_| multiline),
            }
        }
        GenValue::Inline {
            entries,
            multiline,
            trailing_comma,
            tail,
        } => {
            let mut namespace = Namespace::default();
            let mut kept = Vec::new();

            for entry in entries {
                if namespace.claim(&entry.path, Claim::Value) {
                    kept.push(InlineEntry {
                        value: sanitize_value(entry.value),
                        notes: if multiline { entry.notes } else { Notes::NONE },
                        after_eq: entry.after_eq.filter(|_| multiline),
                        path: entry.path,
                    });
                }
            }

            let grouped = avoid_open_bugs_in_dotted_groups(&mut kept);

            GenValue::Inline {
                trailing_comma: trailing_comma && !kept.is_empty(),
                entries: kept,
                multiline,
                tail: tail.filter(|_| multiline && !grouped),
            }
        }
        other => other,
    }
}

fn avoid_open_bugs_in_dotted_groups(entries: &mut Vec<InlineEntry>) -> bool {
    let mut heads: BTreeMap<String, usize> = BTreeMap::new();

    for entry in entries.iter().filter(|entry| entry.path.len() > 1) {
        *heads.entry(entry.path[0].logical.clone()).or_default() += 1;
    }

    let in_group = |entry: &InlineEntry| {
        entry.path.len() > 1
            && heads
                .get(&entry.path[0].logical)
                .is_some_and(|count| *count > 1)
    };
    let single_key_table =
        |value: &GenValue| matches!(value, GenValue::Inline { entries, .. } if entries.len() == 1);

    entries.retain(|entry| !(in_group(entry) && single_key_table(&entry.value)));
    for entry in entries.iter_mut() {
        if in_group(entry) {
            entry.notes.after_value = None;
            entry.notes.after_comma = None;
        }
    }
    entries.iter().any(in_group)
}

fn sanitize(doc: GenDoc) -> GenDoc {
    let mut namespace = Namespace::default();
    let mut items = Vec::new();

    let (pairs, tables): (Vec<Item>, Vec<Item>) = doc
        .items
        .into_iter()
        .partition(|item| matches!(item.body, Body::Pair(_)));

    for item in pairs.into_iter().chain(tables) {
        match item.body {
            Body::Pair(pair) => {
                if namespace.claim(&pair.path, Claim::Value) {
                    items.push(Item {
                        lead: item.lead,
                        body: Body::Pair(Pair {
                            value: sanitize_value(pair.value),
                            ..pair
                        }),
                    });
                }
            }
            Body::Table {
                header,
                pad,
                array_of_tables,
                trailing,
                pairs,
            } => {
                let kind = if array_of_tables {
                    Claim::ArrayOfTables
                } else {
                    Claim::Table
                };

                if !namespace.claim(&header, kind) {
                    continue;
                }

                let pairs = if array_of_tables {
                    sanitize_pairs(pairs, &mut Namespace::default(), &[])
                } else {
                    let scope = namespace.descend(&header);
                    sanitize_pairs(pairs, scope, &[])
                };

                items.push(Item {
                    lead: item.lead,
                    body: Body::Table {
                        header,
                        pad,
                        array_of_tables,
                        trailing,
                        pairs,
                    },
                });
            }
        }
    }

    GenDoc {
        items,
        trailer: doc.trailer,
        final_newline: doc.final_newline,
    }
}

fn arb_key() -> impl Strategy<Value = GenKey> {
    (
        prop::sample::select(KEY_POOL),
        prop_oneof![
            6 => Just(KeyStyle::Bare),
            2 => Just(KeyStyle::Basic),
            1 => Just(KeyStyle::Literal),
        ],
    )
        .prop_map(|(logical, style)| GenKey {
            logical: logical.to_owned(),
            style,
        })
}

fn arb_path() -> impl Strategy<Value = Vec<GenKey>> {
    prop_oneof![
        6 => prop::collection::vec(arb_key(), 1..2),
        3 => prop::collection::vec(arb_key(), 2..3),
        1 => prop::collection::vec(arb_key(), 3..4),
    ]
}

fn arb_text() -> impl Strategy<Value = String> {
    prop_oneof![
        7 => prop::sample::select(STRING_POOL).prop_map(str::to_owned),
        2 => (1usize..40).prop_map(|n| "y".repeat(n)),
        1 => (85usize..115).prop_map(|n| "z".repeat(n)),
        1 => (40usize..60).prop_map(|n| "\u{8a9e}".repeat(n)),
    ]
}

fn arb_str_style() -> impl Strategy<Value = StrStyle> {
    prop_oneof![
        6 => Just(StrStyle::Basic),
        3 => Just(StrStyle::Literal),
        1 => Just(StrStyle::MlBasic),
        1 => Just(StrStyle::MlLiteral),
    ]
}

fn arb_string() -> impl Strategy<Value = GenValue> {
    (arb_text(), arb_str_style()).prop_map(|(text, style)| GenValue::Str(text, style))
}

fn arb_int() -> impl Strategy<Value = GenValue> {
    let magnitude = prop_oneof![
        6 => -1000i64..1000,
        2 => any::<i64>(),
        1 => Just(i64::MIN),
        1 => Just(i64::MAX),
    ];
    let style = prop_oneof![
        5 => Just(IntStyle::Dec),
        1 => Just(IntStyle::Plus),
        2 => Just(IntStyle::Underscore),
        1 => Just(IntStyle::Hex),
        1 => Just(IntStyle::Oct),
        1 => Just(IntStyle::Bin),
    ];
    (magnitude, style).prop_map(|(value, style)| GenValue::Int(value, style))
}

fn arb_comment() -> impl Strategy<Value = String> {
    prop_oneof![
        12 => prop::sample::select(COMMENT_POOL),
        3 => prop::sample::select(UNICODE_WHITESPACE_COMMENT_POOL),
        1 => prop::sample::select(DIRECTIVE_POOL),
    ]
    .prop_map(str::to_owned)
}

fn arb_note(probability: f64) -> impl Strategy<Value = Option<String>> {
    prop::option::weighted(probability, arb_comment())
}

fn arb_notes() -> impl Strategy<Value = Notes> {
    (arb_note(0.25), arb_note(0.15), arb_note(0.15)).prop_map(
        |(above, after_value, after_comma)| Notes {
            above,
            after_value,
            after_comma,
        },
    )
}

fn arb_array_of(
    items: impl Strategy<Value = Vec<GenValue>>,
    multiline: f64,
) -> impl Strategy<Value = GenValue> {
    (
        items,
        prop::bool::weighted(multiline),
        prop::bool::weighted(0.3),
        arb_note(0.2),
    )
        .prop_flat_map(|(items, multiline, trailing_comma, tail)| {
            let len = items.len();
            (
                Just(items),
                Just(multiline),
                Just(trailing_comma),
                prop::collection::vec(arb_notes(), len),
                Just(tail),
            )
        })
        .prop_map(
            |(items, multiline, trailing_comma, notes, tail)| GenValue::Array {
                items,
                multiline,
                trailing_comma,
                notes,
                tail,
            },
        )
}

fn arb_inline_of(
    entries: impl Strategy<Value = Vec<InlineEntry>>,
    multiline: f64,
) -> impl Strategy<Value = GenValue> {
    (
        entries,
        prop::bool::weighted(multiline),
        prop::bool::weighted(0.25),
        arb_note(0.2),
    )
        .prop_map(
            |(entries, multiline, trailing_comma, tail)| GenValue::Inline {
                entries,
                multiline,
                trailing_comma,
                tail,
            },
        )
}

fn arb_entry_with(
    path: impl Strategy<Value = Vec<GenKey>>,
    value: impl Strategy<Value = GenValue>,
) -> impl Strategy<Value = InlineEntry> {
    (path, value, arb_notes(), arb_note(0.15)).prop_map(|(path, value, notes, after_eq)| {
        InlineEntry {
            path,
            value,
            notes,
            after_eq,
        }
    })
}

fn arb_value() -> impl Strategy<Value = GenValue> {
    let leaf = prop_oneof![
        6 => arb_string(),
        3 => arb_int(),
        2 => prop_oneof![
            any::<f64>().prop_filter("finite", |v| v.is_finite()),
            Just(f64::INFINITY),
            Just(f64::NEG_INFINITY),
            Just(f64::NAN),
        ]
        .prop_map(GenValue::Float),
        2 => any::<bool>().prop_map(GenValue::Bool),
        2 => prop::sample::select(DATETIME_POOL).prop_map(|v| GenValue::Datetime(v.to_owned())),
    ];

    leaf.prop_recursive(3, 32, 6, |inner| {
        let array = arb_array_of(
            prop_oneof![
                3 => prop::collection::vec(inner.clone(), 0..5),
                1 => prop::collection::vec(inner.clone(), 8..16),
            ],
            0.35,
        );
        let inline = arb_inline_of(
            prop_oneof![
                1 => prop::collection::vec(arb_entry_with(arb_path(), inner.clone()), 0..1),
                3 => prop::collection::vec(arb_entry_with(arb_path(), inner.clone()), 1..2),
                3 => prop::collection::vec(arb_entry_with(arb_path(), inner), 2..4),
            ],
            0.35,
        );

        prop_oneof![2 => array, 1 => inline]
    })
}

fn arb_lead() -> impl Strategy<Value = Lead> {
    (
        0usize..3,
        prop::collection::vec(arb_comment(), 0..3),
        prop::sample::select(&[0usize, 0, 1, 2][..]),
    )
        .prop_map(|(blanks, comments, detached_by)| Lead {
            blanks,
            comments,
            detached_by,
        })
}

fn arb_trailing() -> impl Strategy<Value = Option<String>> {
    prop::option::of(arb_comment())
}

fn arb_pad() -> impl Strategy<Value = KeyPad> {
    let slot = || prop::sample::select(PAD_POOL);
    (slot(), slot(), slot(), slot()).prop_map(|(before_dot, after_dot, open, close)| KeyPad {
        before_dot: before_dot.to_owned(),
        after_dot: after_dot.to_owned(),
        open: open.to_owned(),
        close: close.to_owned(),
    })
}

fn arb_pair_with(
    path: impl Strategy<Value = Vec<GenKey>>,
    value: impl Strategy<Value = GenValue>,
) -> impl Strategy<Value = Pair> {
    (arb_lead(), path, arb_pad(), value, arb_trailing()).prop_map(
        |(lead, path, pad, value, trailing)| Pair {
            lead,
            path,
            pad,
            value,
            trailing,
        },
    )
}

fn arb_pair() -> impl Strategy<Value = Pair> {
    arb_pair_with(arb_path(), arb_value())
}

fn key_of(pool: &'static [&'static str]) -> impl Strategy<Value = GenKey> {
    prop::sample::select(pool).prop_map(GenKey::bare)
}

fn arb_plain_string(pool: &'static [&'static str]) -> impl Strategy<Value = GenValue> {
    (prop::sample::select(pool), arb_str_style())
        .prop_map(|(text, style)| GenValue::Str(text.to_owned(), style))
}

fn arb_string_array(pool: &'static [&'static str]) -> impl Strategy<Value = GenValue> {
    arb_array_of(prop::collection::vec(arb_plain_string(pool), 0..5), 0.4)
}

fn arb_field_value(field: &str) -> BoxedStrategy<GenValue> {
    match field {
        "version" => arb_plain_string(VERSION_POOL).boxed(),
        "features" | "keywords" | "categories" | "authors" | "required-features" => {
            arb_string_array(FEATURE_POOL).boxed()
        }
        "members" | "exclude" | "default-members" => arb_string_array(CRATE_POOL).boxed(),
        "optional" | "default-features" | "workspace" | "test" => {
            any::<bool>().prop_map(GenValue::Bool).boxed()
        }
        _ => arb_plain_string(CRATE_POOL).boxed(),
    }
}

fn arb_fields(
    pool: &'static [&'static str],
) -> impl Strategy<Value = Vec<(&'static str, GenValue)>> {
    prop::sample::subsequence(pool, 1..4)
        .prop_shuffle()
        .prop_flat_map(|fields| {
            fields
                .into_iter()
                .map(|field| arb_field_value(field).prop_map(move |value| (field, value)))
                .collect::<Vec<_>>()
        })
}

fn arb_dep_inline() -> impl Strategy<Value = GenValue> {
    let version_only = arb_entry_with(
        Just(vec![GenKey::bare("version")]),
        arb_field_value("version"),
    )
    .prop_map(|entry| vec![entry]);
    let fields = arb_fields(DEP_FIELDS).prop_flat_map(|fields| {
        fields
            .into_iter()
            .map(|(field, value)| arb_entry_with(Just(vec![GenKey::bare(field)]), Just(value)))
            .collect::<Vec<_>>()
    });

    arb_inline_of(prop_oneof![3 => version_only, 4 => fields], 0.4)
}

fn arb_dep_pair() -> impl Strategy<Value = Pair> {
    let whole = (
        key_of(CRATE_POOL).prop_map(|key| vec![key]),
        prop_oneof![
            3 => arb_field_value("version"),
            5 => arb_dep_inline(),
        ],
    );
    let dotted =
        (key_of(CRATE_POOL), prop::sample::select(DEP_FIELDS)).prop_flat_map(|(name, field)| {
            (
                Just(vec![name, GenKey::bare(field)]),
                arb_field_value(field),
            )
        });

    prop_oneof![4 => whole, 1 => dotted].prop_flat_map(|(path, value)| {
        arb_pair_with(Just(path), Just(value)).prop_map(|pair| Pair {
            pad: KeyPad::default(),
            ..pair
        })
    })
}

fn arb_field_pair(pool: &'static [&'static str]) -> impl Strategy<Value = Pair> {
    prop::sample::select(pool).prop_flat_map(|field| {
        arb_pair_with(Just(vec![GenKey::bare(field)]), arb_field_value(field)).prop_map(|pair| {
            Pair {
                pad: KeyPad::default(),
                ..pair
            }
        })
    })
}

fn arb_feature_pair() -> impl Strategy<Value = Pair> {
    key_of(FEATURE_NAMES).prop_flat_map(|key| {
        arb_pair_with(Just(vec![key]), arb_string_array(FEATURE_POOL)).prop_map(|pair| Pair {
            pad: KeyPad::default(),
            ..pair
        })
    })
}

fn header(segments: &[&str]) -> Vec<GenKey> {
    segments
        .iter()
        .map(|segment| GenKey {
            logical: (*segment).to_owned(),
            style: if is_bare_key(segment) {
                KeyStyle::Bare
            } else {
                KeyStyle::Literal
            },
        })
        .collect()
}

fn cargo_table(
    headers: &'static [&'static [&'static str]],
    array_of_tables: bool,
    pairs: impl Strategy<Value = Pair>,
) -> impl Strategy<Value = Body> {
    (
        prop::sample::select(headers),
        arb_trailing(),
        prop::collection::vec(pairs, 0..6),
    )
        .prop_map(move |(segments, trailing, pairs)| Body::Table {
            header: header(segments),
            pad: KeyPad::default(),
            array_of_tables,
            trailing,
            pairs,
        })
}

fn arb_cargo_table() -> impl Strategy<Value = Body> {
    prop_oneof![
        6 => cargo_table(
            &[
                &["dependencies"],
                &["dev-dependencies"],
                &["build-dependencies"],
                &["workspace", "dependencies"],
                &["target", "cfg(unix)", "dependencies"],
                &["patch", "crates-io"],
            ],
            false,
            arb_dep_pair(),
        ),
        2 => cargo_table(&[&["package"], &["workspace", "package"]], false, arb_field_pair(PACKAGE_FIELDS)),
        2 => cargo_table(&[&["features"]], false, arb_feature_pair()),
        1 => cargo_table(&[&["workspace"]], false, arb_field_pair(WORKSPACE_FIELDS)),
        2 => cargo_table(&[&["bin"], &["example"], &["test"], &["bench"]], true, arb_field_pair(TARGET_FIELDS)),
        1 => cargo_table(&[&["lib"], &["profile", "release"], &["lints", "rust"], &["badges"]], false, arb_pair()),
    ]
}

fn arb_item() -> impl Strategy<Value = Item> {
    let table = (
        arb_path(),
        arb_pad(),
        prop::bool::weighted(0.25),
        arb_trailing(),
        prop::collection::vec(arb_pair(), 0..5),
    )
        .prop_map(
            |(header, pad, array_of_tables, trailing, pairs)| Body::Table {
                header,
                pad,
                array_of_tables,
                trailing,
                pairs,
            },
        );

    (
        arb_lead(),
        prop_oneof![
            3 => arb_pair().prop_map(Body::Pair),
            3 => table,
            3 => arb_cargo_table(),
        ],
    )
        .prop_map(|(lead, body)| Item { lead, body })
}

pub fn arb_doc() -> impl Strategy<Value = GenDoc> {
    (
        prop::collection::vec(arb_item(), 0..8),
        arb_lead(),
        prop::bool::weighted(0.9),
    )
        .prop_map(|(items, trailer, final_newline)| {
            sanitize(GenDoc {
                items,
                trailer,
                final_newline,
            })
        })
}

pub fn arb_style() -> impl Strategy<Value = Profile> {
    arb_style_with(prop::bool::weighted(0.2))
}

pub fn arb_cargo_conventions_style() -> impl Strategy<Value = Profile> {
    arb_style_with(Just(true))
}

fn arb_style_with(
    cargo_conventions: impl Strategy<Value = bool>,
) -> impl Strategy<Value = Profile> {
    let shape = (
        arb_indent(),
        arb_width(),
        arb_array_style(),
        arb_inline_table_style(),
        arb_toml_version(),
        arb_trailing_comma(),
        arb_spacing(),
        arb_spacing(),
        arb_package_order(),
    );
    let flags = (
        any::<bool>(),
        any::<bool>(),
        0usize..4,
        prop::collection::vec(any::<bool>(), 14),
        cargo_conventions,
    );

    (shape, flags).prop_map(|(shape, flags)| {
        let (
            indent,
            max_width,
            arrays,
            inline_tables,
            toml_version,
            trailing_comma,
            array_spacing,
            inline_table_spacing,
            package_order,
        ) = shape;
        let (directives, blank_line_before_tables, max_blank_lines, bits, cargo_conventions) =
            flags;

        let inline_tables =
            if toml_version == TomlVersion::V1_0 && inline_tables == InlineTableStyle::Expand {
                InlineTableStyle::Auto
            } else {
                inline_tables
            };
        let sort_grouped = bits[13] && max_blank_lines > 0;

        let style = TomlStyle {
            indent,
            max_width,
            arrays,
            inline_tables,
            toml_version,
            trailing_comma,
            directives,
            blank_line_before_tables,
            max_blank_lines,
            array_spacing,
            inline_table_spacing,
            align_entries: bits[0],
            align_comments: bits[1],
            indent_tables: bits[2],
            indent_entries: bits[3],
            normalize_keys: bits[4],
            sort_deps: bits[5],
            sort_package: bits[6],
            sort_dep_fields: bits[7],
            sort_features: bits[8],
            sort_arrays: bits[9],
            sort_targets: bits[10],
            sort_tables: bits[11],
            sort_keys: bits[12],
            sort_grouped,
            package_order,
            cargo_conventions,
        };
        Profile {
            name: format!("{style:?}"),
            style,
        }
    })
}

fn arb_indent() -> impl Strategy<Value = TomlIndent> {
    let tab_width = 1usize..=8;
    prop_oneof![
        6 => (0usize..=16, tab_width.clone())
            .prop_map(|(n, tab)| TomlIndent::with_tab_width(&" ".repeat(n), tab)),
        2 => tab_width.prop_map(|tab| TomlIndent::with_tab_width("\t", tab)),
    ]
}

fn arb_width() -> impl Strategy<Value = usize> {
    prop_oneof![
        1 => Just(1usize),
        2 => Just(20usize),
        2 => Just(40usize),
        2 => Just(60usize),
        4 => Just(100usize),
        2 => Just(120usize),
        1 => Just(400usize),
        2 => 0usize..=200,
    ]
}

fn arb_array_style() -> impl Strategy<Value = ArrayStyle> {
    prop_oneof![
        Just(ArrayStyle::Preserve),
        Just(ArrayStyle::Auto),
        Just(ArrayStyle::Expand),
    ]
}

fn arb_inline_table_style() -> impl Strategy<Value = InlineTableStyle> {
    prop_oneof![
        Just(InlineTableStyle::Auto),
        Just(InlineTableStyle::Compact),
        Just(InlineTableStyle::Expand),
        Just(InlineTableStyle::Section),
    ]
}

fn arb_toml_version() -> impl Strategy<Value = TomlVersion> {
    prop_oneof![Just(TomlVersion::V1_1), Just(TomlVersion::V1_0)]
}

fn arb_trailing_comma() -> impl Strategy<Value = TrailingComma> {
    prop_oneof![Just(TrailingComma::Never), Just(TrailingComma::Multiline)]
}

fn arb_spacing() -> impl Strategy<Value = Spacing> {
    prop_oneof![Just(Spacing::Compact), Just(Spacing::Spaced)]
}

fn arb_package_order() -> impl Strategy<Value = PackageOrder> {
    prop_oneof![Just(PackageOrder::Book), Just(PackageOrder::StyleGuide)]
}
