use std::fmt;

use rust_formatter::format_toml;
use toml_edit::{DocumentMut, InlineTable, Item, Table, Value};

use super::{
    comments::{self, Unmatched},
    directives::{region_spans, regions, regions_survive, regroup_moves_a_region},
    spellings::{self, spellings},
    styles::Profile,
    toml_tree::{Tree, tree_of},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Movement {
    pub keys: bool,
    pub arrays: bool,
}

impl Movement {
    pub const NONE: Self = Self {
        keys: false,
        arrays: false,
    };

    pub fn between(before: &Tree, after: &Tree) -> Self {
        Self {
            keys: before.normalized(true, false) != after.normalized(true, false),
            arrays: before.normalized(false, true) != after.normalized(false, true),
        }
    }

    pub fn any(self) -> bool {
        self.keys || self.arrays
    }

    pub fn comment_view(self, src: &str) -> Vec<String> {
        let mut list = comments::normalized(src);

        if self.any() {
            list.sort();
        }
        list
    }

    pub fn spelling_view(self, pairs: &[(String, String)]) -> Vec<String> {
        let mut view: Vec<String> = pairs
            .iter()
            .map(|(path, repr)| {
                let path = if self.arrays {
                    spellings::erase_indices(path)
                } else {
                    path.clone()
                };
                format!("{path} = {repr}")
            })
            .collect();

        if self.any() {
            view.sort();
        }
        view
    }
}

#[derive(Debug)]
pub enum Violation {
    FormatFailed(toml_edit::TomlError),
    OutputDoesNotParse(toml_edit::TomlError),
    ValueTreeChanged {
        before: Tree,
        after: Tree,
    },
    SpellingChanged {
        before: Vec<String>,
        after: Vec<String>,
    },
    NotIdempotent {
        once: String,
        twice: String,
    },
    CommentsChanged {
        before: Vec<String>,
        after: Vec<String>,
    },
    CommentMoved(Unmatched),
    NotLeftAsWritten {
        written: String,
        output: String,
    },
    RegionChanged {
        before: Vec<String>,
        after: Vec<String>,
    },
}

impl Violation {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::FormatFailed(_) => "format failed on a parseable document",
            Self::OutputDoesNotParse(_) => "output does not parse",
            Self::ValueTreeChanged { .. } => "value tree changed",
            Self::SpellingChanged { .. } => "value spelling changed",
            Self::NotIdempotent { .. } => "not idempotent",
            Self::CommentsChanged { .. } => "comments changed",
            Self::CommentMoved(_) => "comment moved to another key",
            Self::NotLeftAsWritten { .. } => "a regroup across a region was not left as written",
            Self::RegionChanged { .. } => "directive region changed",
        }
    }
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.kind())?;
        match self {
            Self::FormatFailed(err) | Self::OutputDoesNotParse(err) => write!(f, "{err}"),
            Self::ValueTreeChanged { before, after } => write!(f, "{before:?}\n  ->\n{after:?}"),

            Self::SpellingChanged { before, after }
            | Self::CommentsChanged { before, after }
            | Self::RegionChanged { before, after } => {
                write!(f, "expected {before:?}\n  actual {after:?}")
            }

            Self::NotIdempotent { once, twice } => {
                write!(f, "first pass:\n{once}\nsecond pass:\n{twice}")
            }

            Self::CommentMoved(Unmatched { expected, actual }) => {
                write!(f, "expected {expected:?}\n  actual {actual:?}")
            }

            Self::NotLeftAsWritten { written, output } => {
                write!(f, "expected\n{written}\n  actual\n{output}")
            }
        }
    }
}

pub fn movement(source: &str, output: &str, profile: &Profile) -> Option<Movement> {
    let mut before = source.parse::<DocumentMut>().ok()?;
    let mut after = output.parse::<DocumentMut>().ok()?;

    if profile.style.cargo_conventions {
        collapse_version_tables(&mut before);
        collapse_version_tables(&mut after);
    }
    Some(Movement::between(&tree_of(&before), &tree_of(&after)))
}

pub fn check(source: &str, profile: &Profile) -> Result<(), Violation> {
    let Ok(mut parsed) = source.parse::<DocumentMut>() else {
        return Ok(());
    };
    let baseline = parsed.to_string();
    let left_as_written = profile.style.directives && regroup_moves_a_region(source, &baseline);

    let reference = if left_as_written { source } else { &baseline };

    let once = format_toml(source, &profile.style).map_err(Violation::FormatFailed)?;
    let mut formatted = once
        .parse::<DocumentMut>()
        .map_err(Violation::OutputDoesNotParse)?;

    if profile.style.cargo_conventions {
        collapse_version_tables(&mut parsed);
        collapse_version_tables(&mut formatted);
    }

    let (before, after) = (tree_of(&parsed), tree_of(&formatted));

    if profile.normalize(&before) != profile.normalize(&after) {
        return Err(Violation::ValueTreeChanged {
            before: profile.normalize(&before),
            after: profile.normalize(&after),
        });
    }

    let movement = Movement::between(&before, &after);
    let spelled_before = movement.spelling_view(&spellings(&parsed));
    let spelled_after = movement.spelling_view(&spellings(&formatted));

    if spelled_before != spelled_after {
        return Err(Violation::SpellingChanged {
            before: spelled_before,
            after: spelled_after,
        });
    }

    let twice = format_toml(&once, &profile.style).map_err(Violation::FormatFailed)?;

    if once != twice {
        return Err(Violation::NotIdempotent { once, twice });
    }

    let commented_before = movement.comment_view(reference);
    let commented_after = movement.comment_view(&once);

    if commented_before != commented_after {
        return Err(Violation::CommentsChanged {
            before: commented_before,
            after: commented_after,
        });
    }

    let frozen = if profile.style.directives {
        region_spans(reference)
    } else {
        Vec::new()
    };

    comments::anchors_survive_around(reference, &once, movement.arrays, &frozen)
        .map_err(Violation::CommentMoved)?;

    if left_as_written {
        let written = if source.is_empty() || source.ends_with('\n') {
            source.to_owned()
        } else {
            format!("{source}\n")
        };

        if once != written {
            return Err(Violation::NotLeftAsWritten {
                written,
                output: once,
            });
        }
    }

    if profile.style.directives && !regions_survive(source, &once) {
        return Err(Violation::RegionChanged {
            before: regions(source),
            after: regions(&once),
        });
    }

    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Root,
    Workspace,
    TargetRoot,
    TargetCfg,
    Deps,
    Other,
}

impl Scope {
    fn child(self, key: &str) -> Self {
        let dependency_table = matches!(
            key,
            "dependencies" | "dev-dependencies" | "build-dependencies"
        );

        match self {
            Self::Root | Self::TargetCfg if dependency_table => Self::Deps,
            Self::Workspace if key == "dependencies" => Self::Deps,
            Self::Root if key == "workspace" => Self::Workspace,
            Self::Root if key == "target" => Self::TargetRoot,
            Self::TargetRoot => Self::TargetCfg,
            _ => Self::Other,
        }
    }
}

pub fn collapse_version_tables(doc: &mut DocumentMut) {
    collapse_in_table(doc.as_table_mut(), Scope::Root);
}

fn collapse_in_table(table: &mut Table, scope: Scope) {
    for (key, item) in table.iter_mut() {
        let child = scope.child(key.get());

        if scope == Scope::Deps
            && let Some(version) = sole_version(item)
        {
            *item = Item::Value(version);
            continue;
        }
        match item {
            Item::Table(inner) => collapse_in_table(inner, child),
            Item::Value(Value::InlineTable(inner)) => collapse_in_inline(inner, child),
            Item::Value(_) | Item::None | Item::ArrayOfTables(_) => {}
        }
    }
}

fn collapse_in_inline(table: &mut InlineTable, scope: Scope) {
    for (key, value) in table.iter_mut() {
        let child = scope.child(key.get());

        if scope == Scope::Deps
            && let Some(version) = sole_version_value(value)
        {
            *value = version;
            continue;
        }

        if let Value::InlineTable(inner) = value {
            collapse_in_inline(inner, child);
        }
    }
}

fn sole_version(item: &Item) -> Option<Value> {
    match item {
        Item::Value(value) => sole_version_value(value),
        Item::Table(table) if table.len() == 1 => match table.get("version")? {
            Item::Value(value) if value.is_str() => Some(value.clone()),
            _ => None,
        },
        Item::Table(_) | Item::None | Item::ArrayOfTables(_) => None,
    }
}

fn sole_version_value(value: &Value) -> Option<Value> {
    let table = value.as_inline_table()?;

    match table.get("version") {
        Some(version) if table.len() == 1 && version.is_str() => Some(version.clone()),
        _ => None,
    }
}
