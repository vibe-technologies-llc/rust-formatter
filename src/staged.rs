use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use crate::{
    error::{Error, Result},
    git::{self, GitPlan, GitScope},
    output::Emit,
    report::unified_diff,
    runner::{FileOutcome, FileStatus, FormatResult, FormatterOptions},
    selection::{FileSource, Kind, Plan},
};

const STDIN_NAME: &str = "<stdin>";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Drift {
    WorkingTree,
    CheckIndex,
    FormatIndex,
}

impl Drift {
    pub(crate) fn of(options: &FormatterOptions, restage: bool) -> Self {
        let staged = matches!(
            &options.source,
            FileSource::Git(selection) if selection.scope == GitScope::Staged
        );

        if !staged || options.emit == Emit::Stdout {
            Self::WorkingTree
        } else if options.check {
            Self::CheckIndex
        } else if restage {
            Self::FormatIndex
        } else {
            Self::WorkingTree
        }
    }

    fn handled(self, check: bool) -> &'static str {
        match self {
            Self::WorkingTree if check => "checked the working tree",
            Self::WorkingTree => "formatted the working tree",
            Self::CheckIndex => "checked the staged content",

            Self::FormatIndex => {
                "formatted the staged content in the index and left the working tree alone"
            }
        }
    }
}

pub(crate) fn warnings(plan: &Plan, drift: Drift, check: bool) -> Vec<String> {
    let drifted = drifted(plan);
    let handled = drift.handled(check);

    let mut selected: Vec<&PathBuf> = listed(plan)
        .into_iter()
        .filter(|path| drifted.contains(*path))
        .collect();

    selected.sort_unstable();
    selected.dedup();
    selected
        .into_iter()
        .map(|path| {
            format!(
                "warning: {} has unstaged changes; {handled}",
                path.display()
            )
        })
        .collect()
}

pub(crate) struct Staged {
    git: GitPlan,
    files: Vec<PathBuf>,
    drift: Drift,
}

pub(crate) fn take(plan: &mut Plan, drift: Drift) -> Option<Staged> {
    if drift == Drift::WorkingTree {
        return None;
    }

    let git = plan.git.clone()?;
    let drifted = drifted(plan);
    let mut files = Vec::new();

    for target in &mut plan.targets {
        let crate::TargetKind::FileList {
            rust_files,
            toml_files,
        } = target
        else {
            continue;
        };

        for list in [rust_files, toml_files] {
            list.retain(|path| {
                let keep = !drifted.contains(path);

                if !keep {
                    files.push(path.clone());
                }
                keep
            });
        }
    }

    files.sort_unstable();
    files.dedup();
    (!files.is_empty()).then_some(Staged { git, files, drift })
}

impl Staged {
    pub(crate) fn settle(self, options: &FormatterOptions, result: &mut FormatResult) {
        for path in &self.files {
            result.files += 1;

            if let Err(err) = self.settle_one(path, options, result) {
                result.file_errors.push(err);

                if options.fail_fast {
                    break;
                }
            }
        }

        result
            .outcomes
            .sort_unstable_by(|left, right| left.path.cmp(&right.path));
        result
            .file_errors
            .sort_by_key(std::string::ToString::to_string);

        let needs_formatting = result
            .outcomes
            .iter()
            .any(|outcome| outcome.status == FileStatus::NeedsFormatting);

        if !result.file_errors.is_empty() {
            result.exit_code = 2;
        } else if result.exit_code == 0 {
            result.exit_code = i32::from(needs_formatting);
        }
    }

    fn settle_one(
        &self,
        path: &Path,
        options: &FormatterOptions,
        result: &mut FormatResult,
    ) -> Result<()> {
        let Some(blob) = git::staged_blob(&self.git, path)? else {
            return Ok(());
        };
        let buffer = crate::format_buffer(&blob.bytes, path, Some(path), options)
            .map_err(|err| relocated(err, path))?;

        result.warnings.extend(buffer.warnings);
        result.versions.extend(buffer.versions);

        let changed = match buffer.language {
            Kind::Toml => buffer.formatted != buffer.original,
            Kind::Rust => buffer.product != blob.bytes,
        };

        if !changed {
            return Ok(());
        }

        let outcome = if self.drift == Drift::CheckIndex {
            FileOutcome {
                path: path.to_path_buf(),
                language: buffer.language,
                status: FileStatus::NeedsFormatting,
                diff: options.wants_diff().then(|| {
                    unified_diff(
                        path,
                        &buffer.original,
                        &buffer.formatted,
                        options.diff_context,
                    )
                }),
                note: None,
            }
        } else {
            blob.replace(&buffer.product)?;
            FileOutcome {
                path: path.to_path_buf(),
                language: buffer.language,
                status: FileStatus::Formatted,
                diff: None,
                note: None,
            }
        };

        result.outcomes.push(outcome);
        Ok(())
    }
}

fn drifted(plan: &Plan) -> HashSet<PathBuf> {
    plan.git
        .as_ref()
        .map_or_default(|git| git.drifted.iter().cloned().collect())
}

fn listed(plan: &Plan) -> Vec<&PathBuf> {
    plan.targets
        .iter()
        .flat_map(|target| match target {
            crate::TargetKind::FileList {
                rust_files,
                toml_files,
            } => rust_files.iter().chain(toml_files).collect(),
            _ => Vec::new(),
        })
        .collect()
}

fn relocated(err: Error, path: &Path) -> Error {
    let path = path.to_path_buf();

    match err {
        Error::TomlParse {
            line,
            column,
            message,
            details,
            ..
        } => Error::TomlParse {
            path,
            line,
            column,
            message,
            details,
        },
        Error::RustfmtDiagnostic {
            line,
            column,
            message,
            ..
        } => Error::RustfmtDiagnostic {
            path,
            line,
            column,
            message,
        },
        Error::Io {
            path: reported,
            source,
        } if reported == Path::new(STDIN_NAME) => Error::Io { path, source },
        other => other,
    }
}
