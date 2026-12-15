use std::ops::Range;

use toml_edit::{Array, Document, InlineTable, Item, Table, Value};

const EDGE_WHITESPACE: [char; 2] = [' ', '\t'];
const MAX_ABUTTING_QUOTES: usize = 2;

pub fn comments(src: &str) -> Vec<String> {
    comment_spans(src)
        .into_iter()
        .map(|(_, body)| body.trim_matches(EDGE_WHITESPACE).to_owned())
        .collect()
}

pub fn normalized(src: &str) -> Vec<String> {
    comments(src)
        .into_iter()
        .map(|body| canonical(&body))
        .collect()
}

fn canonical(body: &str) -> String {
    let text = body.trim_start_matches('#');

    format!(
        "{}#{}",
        body.len() - text.len(),
        text.trim_matches(EDGE_WHITESPACE)
    )
}

pub fn comment_spans(src: &str) -> Vec<(usize, &str)> {
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;

    while i < bytes.len() {
        match bytes[i] {
            b'#' => {
                let start = i;

                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }

                out.push((start, src[start + 1..i].trim_end_matches('\r')));
            }

            b'"' | b'\'' => i = skip_string(bytes, i),
            _ => i += 1,
        }
    }

    out
}

pub fn skip_string(bytes: &[u8], open: usize) -> usize {
    let quote = bytes[open];
    let multiline = bytes[open..].starts_with(&[quote, quote, quote]);
    let escapes = quote == b'"';

    if multiline {
        let mut i = open + 3;

        while i < bytes.len() {
            if escapes && bytes[i] == b'\\' {
                i += 2;
                continue;
            }

            if bytes[i..].starts_with(&[quote, quote, quote]) {
                let mut end = i + 3;

                while end < bytes.len() && bytes[end] == quote && end - i < 3 + MAX_ABUTTING_QUOTES
                {
                    end += 1;
                }

                return end;
            }

            i += 1;
        }

        return bytes.len();
    }

    let mut i = open + 1;

    while i < bytes.len() {
        if escapes && bytes[i] == b'\\' {
            i += 2;
            continue;
        }

        if bytes[i] == quote {
            return i + 1;
        }

        if bytes[i] == b'\n' {
            return i;
        }

        i += 1;
    }
    bytes.len()
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Segment {
    Key(String),
    Index(usize),
    AnyIndex,
}

pub type Path = Vec<Segment>;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Anchor {
    Entry(Path),
    Either(Path, Path),
    Unanchored,
}

impl Anchor {
    fn accepts(&self, other: &Path) -> bool {
        match self {
            Self::Unanchored => true,
            Self::Entry(path) => related(path, other),
            Self::Either(before, after) => related(before, other) || related(after, other),
        }
    }

    fn erase_indices(self) -> Self {
        match self {
            Self::Entry(path) => Self::Entry(erase_indices(path)),

            Self::Either(before, after) => {
                Self::Either(erase_indices(before), erase_indices(after))
            }

            Self::Unanchored => Self::Unanchored,
        }
    }
}

fn related(one: &Path, other: &Path) -> bool {
    one.starts_with(other) || other.starts_with(one)
}

fn erase_indices(path: Path) -> Path {
    path.into_iter()
        .map(|segment| match segment {
            Segment::Index(_) => Segment::AnyIndex,
            other => other,
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Anchored {
    pub body: String,
    pub anchor: Anchor,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unmatched {
    pub expected: Vec<Anchored>,
    pub actual: Vec<Anchored>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Reference,
    Output,
}

pub fn anchored(src: &str, side: Side) -> Option<Vec<Anchored>> {
    anchored_outside(src, side, &[])
}

fn anchored_outside(src: &str, side: Side, frozen: &[Range<usize>]) -> Option<Vec<Anchored>> {
    let doc = Document::parse(src).ok()?;
    let mut map = Landmarks::default();

    map.table(doc.as_table(), &mut Vec::new());

    Some(
        comment_spans(src)
            .into_iter()
            .map(|(at, body)| Anchored {
                body: canonical(body.trim_matches(EDGE_WHITESPACE)),
                anchor: if frozen.iter().any(|span| span.contains(&at)) {
                    Anchor::Unanchored
                } else {
                    map.anchor(src, at, side)
                },
            })
            .collect(),
    )
}

pub fn anchors_survive(reference: &str, output: &str, arrays_moved: bool) -> Result<(), Unmatched> {
    anchors_survive_around(reference, output, arrays_moved, &[])
}

pub fn anchors_survive_around(
    reference: &str,
    output: &str,
    arrays_moved: bool,
    frozen: &[Range<usize>],
) -> Result<(), Unmatched> {
    let (Some(expected), Some(actual)) = (
        anchored_outside(reference, Side::Reference, frozen),
        anchored(output, Side::Output),
    ) else {
        return Ok(());
    };
    let erase = |list: Vec<Anchored>| -> Vec<Anchored> {
        list.into_iter()
            .map(|item| Anchored {
                anchor: if arrays_moved {
                    item.anchor.erase_indices()
                } else {
                    item.anchor
                },
                ..item
            })
            .collect()
    };

    let (expected, actual) = (erase(expected), erase(actual));

    if matches_every(&expected, &actual) {
        Ok(())
    } else {
        Err(Unmatched { expected, actual })
    }
}

fn matches_every(expected: &[Anchored], actual: &[Anchored]) -> bool {
    let mut owner: Vec<Option<usize>> = vec![None; actual.len()];

    (0..expected.len()).all(|source| {
        let mut seen = vec![false; actual.len()];

        augment(source, expected, actual, &mut owner, &mut seen)
    })
}

fn augment(
    source: usize,
    expected: &[Anchored],
    actual: &[Anchored],
    owner: &mut [Option<usize>],
    seen: &mut [bool],
) -> bool {
    for target in 0..actual.len() {
        let candidate = &actual[target];
        let Anchor::Entry(path) = &candidate.anchor else {
            continue;
        };

        if seen[target]
            || candidate.body != expected[source].body
            || !expected[source].anchor.accepts(path)
        {
            continue;
        }

        seen[target] = true;

        if owner[target].is_none_or(|other| augment(other, expected, actual, owner, seen)) {
            owner[target] = Some(source);
            return true;
        }
    }
    false
}

#[derive(Debug)]
struct Landmark {
    span: Range<usize>,
    path: Path,
}

#[derive(Debug, Default)]
struct Landmarks {
    marks: Vec<Landmark>,
    containers: Vec<Landmark>,
}

impl Landmarks {
    fn mark(&mut self, span: Option<Range<usize>>, path: &Path) {
        if let Some(span) = span.filter(|span| !span.is_empty()) {
            self.marks.push(Landmark {
                span,
                path: path.clone(),
            });
        }
    }

    fn table(&mut self, table: &Table, path: &mut Path) {
        for (name, item) in table {
            path.push(Segment::Key(name.to_owned()));

            match item {
                Item::None => {}

                Item::Value(value) => {
                    self.mark(table.key(name).and_then(toml_edit::Key::span), path);
                    self.value(value, path);
                }

                Item::Table(child) => {
                    if child.is_dotted() {
                        self.mark(table.key(name).and_then(toml_edit::Key::span), path);
                    } else {
                        self.mark(child.span(), path);
                    }

                    self.table(child, path);
                }

                Item::ArrayOfTables(array) => {
                    for (index, child) in array.iter().enumerate() {
                        path.push(Segment::Index(index));
                        self.mark(child.span(), path);
                        self.table(child, path);
                        path.pop();
                    }
                }
            }

            path.pop();
        }
    }

    fn inline_table(&mut self, table: &InlineTable, path: &mut Path) {
        for (name, value) in table {
            path.push(Segment::Key(name.to_owned()));
            self.mark(table.key(name).and_then(toml_edit::Key::span), path);
            self.value(value, path);
            path.pop();
        }
    }

    fn array(&mut self, array: &Array, path: &mut Path) {
        for (index, value) in array.iter().enumerate() {
            path.push(Segment::Index(index));
            self.value(value, path);
            path.pop();
        }
    }

    fn value(&mut self, value: &Value, path: &mut Path) {
        self.mark(value.span(), path);
        match value {
            Value::Array(array) => {
                self.container(value.span(), path);
                self.array(array, path);
            }

            Value::InlineTable(table) => {
                self.container(value.span(), path);
                self.inline_table(table, path);
            }

            _ => {}
        }
    }

    fn container(&mut self, span: Option<Range<usize>>, path: &Path) {
        if let Some(span) = span.filter(|span| !span.is_empty()) {
            self.containers.push(Landmark {
                span,
                path: path.clone(),
            });
        }
    }

    fn anchor(&self, src: &str, at: usize, side: Side) -> Anchor {
        let line_start = src[..at].rfind('\n').map_or(0, |newline| newline + 1);
        let before = src[line_start..at].trim_end_matches(EDGE_WHITESPACE);
        let enclosing = self
            .containers
            .iter()
            .filter(|container| container.span.start < at && at < container.span.end)
            .min_by_key(|container| container.span.len());
        let inside = |mark: &&Landmark| {
            enclosing.is_none_or(|container| {
                container.span.start < mark.span.start && mark.span.end < container.span.end
            })
        };

        if !(before.is_empty() || before.ends_with(['[', '{'])) {
            let on_line = self
                .marks
                .iter()
                .filter(inside)
                .filter(|mark| mark.span.end <= at && mark.span.end > line_start)
                .max_by_key(|mark| (mark.span.end, std::cmp::Reverse(mark.path.len())));

            if let Some(mark) = on_line {
                return Anchor::Entry(mark.path.clone());
            }
        }

        let previous = self
            .marks
            .iter()
            .filter(inside)
            .filter(|mark| mark.span.end <= at)
            .max_by_key(|mark| (mark.span.end, std::cmp::Reverse(mark.path.len())));
        let after_a_lone_comma = before.trim_start_matches(EDGE_WHITESPACE) == ",";

        let next = self
            .marks
            .iter()
            .filter(inside)
            .filter(|mark| mark.span.start > at)
            .min_by_key(|mark| (mark.span.start, mark.path.len()));

        match (next, side) {
            (Some(mark), Side::Reference)
                if after_a_lone_comma && let Some(previous) = previous =>
            {
                Anchor::Either(previous.path.clone(), mark.path.clone())
            }

            (Some(mark), Side::Output) => Anchor::Entry(mark.path.clone()),

            (Some(mark), Side::Reference) if !blank_line_between(src, at, mark.span.start) => {
                Anchor::Entry(mark.path.clone())
            }

            (None, Side::Output) => {
                Anchor::Entry(enclosing.map_or_else(Path::new, |container| container.path.clone()))
            }

            _ => Anchor::Unanchored,
        }
    }
}

fn blank_line_between(src: &str, from: usize, to: usize) -> bool {
    src[from..to]
        .split('\n')
        .skip(1)
        .collect::<Vec<_>>()
        .split_last()
        .is_some_and(|(_, middle)| {
            middle
                .iter()
                .any(|line| line.trim_matches([' ', '\t', '\r']).is_empty())
        })
}
