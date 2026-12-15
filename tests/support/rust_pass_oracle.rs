use std::fmt;

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use rust_formatter::rust_pass::{Pass, apply};

use super::rust_comments::{Comment, comments, skip_regions};

const ORDER_FREE: [&str; 12] = [
    "allow",
    "warn",
    "deny",
    "forbid",
    "expect",
    "must_use",
    "inline",
    "cold",
    "track_caller",
    "non_exhaustive",
    "deprecated",
    "repr",
];
const UNORDERED_LISTS: [&str; 6] = ["derive", "allow", "warn", "deny", "forbid", "expect"];

#[derive(Debug)]
pub enum Broken {
    UnparseableTouched {
        output: String,
    },
    OutputUnparseable {
        output: String,
    },
    NotIdempotent {
        once: String,
        twice: String,
    },
    TokensChanged {
        at: usize,
        before: Option<String>,
        after: Option<String>,
        output: String,
    },
    CommentsChanged {
        before: Vec<Comment>,
        after: Vec<Comment>,
        output: String,
    },
    SkipRegionsChanged {
        before: Vec<String>,
        after: Vec<String>,
        output: String,
    },
}

impl fmt::Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnparseableTouched { output } => {
                write!(f, "the pass edited source syn cannot parse:\n{output}")
            }

            Self::OutputUnparseable { output } => {
                write!(f, "the pass produced source syn cannot parse:\n{output}")
            }

            Self::NotIdempotent { once, twice } => {
                write!(f, "not idempotent\n--- once\n{once}\n--- twice\n{twice}")
            }

            Self::TokensChanged {
                at,
                before,
                after,
                output,
            } => write!(
                f,
                "token stream changed at {at}: {before:?} became {after:?}\n{output}"
            ),
            Self::CommentsChanged {
                before,
                after,
                output,
            } => write!(
                f,
                "comments changed\n  before: {before:?}\n   after: {after:?}\n{output}"
            ),
            Self::SkipRegionsChanged {
                before,
                after,
                output,
            } => write!(
                f,
                "#[rustfmt::skip] regions changed\n  before: {before:?}\n   after: {after:?}\n{output}"
            ),
        }
    }
}

pub fn check(source: &str, pass: Pass) -> Result<String, Broken> {
    check_with(source, |text| apply(text, pass))
}

pub fn check_with(source: &str, transform: impl Fn(&str) -> String) -> Result<String, Broken> {
    let parses = syn::parse_file(source).is_ok();
    let tokens = canonical_tokens(source);

    proc_macro2::extra::invalidate_current_thread_spans();

    let once = transform(source);

    if !parses {
        return if once == source {
            Ok(once)
        } else {
            Err(Broken::UnparseableTouched { output: once })
        };
    }

    if syn::parse_file(&once).is_err() {
        proc_macro2::extra::invalidate_current_thread_spans();
        return Err(Broken::OutputUnparseable { output: once });
    }

    let after = canonical_tokens(&once);

    proc_macro2::extra::invalidate_current_thread_spans();

    if let (Some(before), Some(after)) = (&tokens, &after)
        && let Some(at) = first_difference(before, after)
    {
        return Err(Broken::TokensChanged {
            at,
            before: before.get(at).cloned(),
            after: after.get(at).cloned(),
            output: once,
        });
    }

    let before = comments(source);
    let after = comments(&once);

    if before != after {
        return Err(Broken::CommentsChanged {
            before,
            after,
            output: once,
        });
    }

    let before = skip_regions(source);
    let after = skip_regions(&once);

    if before != after {
        return Err(Broken::SkipRegionsChanged {
            before,
            after,
            output: once,
        });
    }

    let twice = transform(&once);

    if twice != once {
        return Err(Broken::NotIdempotent { once, twice });
    }
    Ok(once)
}

fn first_difference(before: &[String], after: &[String]) -> Option<usize> {
    let shared = before.len().min(after.len());

    (0..shared)
        .find(|&index| before[index] != after[index])
        .or_else(|| (before.len() != after.len()).then_some(shared))
}

pub fn canonical_tokens(source: &str) -> Option<Vec<String>> {
    let stream: TokenStream = without_shebang(source).parse().ok()?;
    let mut pieces = Vec::new();

    flatten(stream, &mut pieces);
    Some(pieces)
}

fn without_shebang(source: &str) -> &str {
    match source.strip_prefix("#!") {
        Some(rest) if !rest.trim_start().starts_with('[') => {
            source.find('\n').map_or("", |end| &source[end..])
        }

        _ => source,
    }
}

fn flatten(stream: TokenStream, pieces: &mut Vec<String>) {
    let trees: Vec<TokenTree> = stream.into_iter().collect();
    let mut index = 0;
    let mut run: Vec<String> = Vec::new();

    while index < trees.len() {
        if let Some((attribute, next)) = attribute_at(&trees, index) {
            let rendered = canonical_attribute(&attribute);

            if order_free(&attribute) {
                run.push(rendered);
            } else {
                close_run(&mut run, pieces);
                pieces.push(rendered);
            }

            index = next;
            continue;
        }

        close_run(&mut run, pieces);

        match &trees[index] {
            TokenTree::Group(group) => {
                let (open, close) = delimiters(group.delimiter());

                pieces.push(open.to_owned());
                flatten(group.stream(), pieces);
                pieces.push(close.to_owned());
            }

            tree => pieces.push(render_leaf(tree)),
        }

        index += 1;
    }

    close_run(&mut run, pieces);
}

fn close_run(run: &mut Vec<String>, pieces: &mut Vec<String>) {
    run.sort();
    pieces.append(run);
}

struct Attribute<'a> {
    inner: bool,
    body: &'a proc_macro2::Group,
}

fn attribute_at(trees: &[TokenTree], index: usize) -> Option<(Attribute<'_>, usize)> {
    let TokenTree::Punct(pound) = trees.get(index)? else {
        return None;
    };

    if pound.as_char() != '#' {
        return None;
    }

    let inner =
        matches!(trees.get(index + 1), Some(TokenTree::Punct(bang)) if bang.as_char() == '!');
    let at = index + 1 + usize::from(inner);

    match trees.get(at)? {
        TokenTree::Group(body) if body.delimiter() == Delimiter::Bracket => {
            Some((Attribute { inner, body }, at + 1))
        }

        _ => None,
    }
}

fn attribute_name(attribute: &Attribute<'_>) -> Option<String> {
    let mut trees = attribute.body.stream().into_iter();

    let TokenTree::Ident(name) = trees.next()? else {
        return None;
    };
    let single_segment =
        !matches!(trees.next(), Some(TokenTree::Punct(punct)) if punct.as_char() == ':');
    single_segment.then(|| name.to_string())
}

fn order_free(attribute: &Attribute<'_>) -> bool {
    attribute_name(attribute).is_some_and(|name| ORDER_FREE.contains(&name.as_str()))
}

fn canonical_attribute(attribute: &Attribute<'_>) -> String {
    let marker = if attribute.inner { "#![" } else { "#[" };
    let unordered =
        attribute_name(attribute).is_some_and(|name| UNORDERED_LISTS.contains(&name.as_str()));
    let trees: Vec<TokenTree> = attribute.body.stream().into_iter().collect();

    let body = match trees.as_slice() {
        [TokenTree::Ident(name), TokenTree::Group(list)]
            if unordered && list.delimiter() == Delimiter::Parenthesis =>
        {
            format!("{name}({})", sorted_elements(list.stream()).join(","))
        }

        _ => render_stream(attribute.body.stream()),
    };
    format!("{marker}{body}]")
}

fn sorted_elements(stream: TokenStream) -> Vec<String> {
    let mut elements = vec![String::new()];

    for tree in stream {
        match &tree {
            TokenTree::Punct(punct) if punct.as_char() == ',' => elements.push(String::new()),

            _ => {
                if let Some(last) = elements.last_mut() {
                    last.push_str(&render_tree(&tree));
                    last.push(' ');
                }
            }
        }
    }

    elements.retain(|element| !element.is_empty());
    elements.sort();
    elements
}

fn render_stream(stream: TokenStream) -> String {
    stream
        .into_iter()
        .map(|tree| render_tree(&tree))
        .collect::<Vec<_>>()
        .join(" ")
}

fn render_tree(tree: &TokenTree) -> String {
    match tree {
        TokenTree::Group(group) => {
            let (open, close) = delimiters(group.delimiter());
            format!("{open}{}{close}", render_stream(group.stream()))
        }

        leaf => render_leaf(leaf),
    }
}

fn render_leaf(tree: &TokenTree) -> String {
    match tree {
        TokenTree::Punct(punct) if punct.spacing() == Spacing::Joint => {
            format!("{}~", punct.as_char())
        }

        TokenTree::Punct(punct) => punct.as_char().to_string(),
        other => other.to_string(),
    }
}

fn delimiters(delimiter: Delimiter) -> (&'static str, &'static str) {
    match delimiter {
        Delimiter::Parenthesis => ("(", ")"),
        Delimiter::Brace => ("{", "}"),
        Delimiter::Bracket => ("[", "]"),
        Delimiter::None => ("«", "»"),
    }
}
