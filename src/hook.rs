use std::{
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use crate::{Result, error::Error, git};

const NAME: &str = "pre-commit";

pub const BACKUP: &str = "pre-commit.rust-formatter.bak";

const MARKER: &str = "# rust-formatter-hook:";

const VERSION: u32 = 2;

const LEGACY_VERSIONS: u32 = 1;

const FALLBACK_PREFIX: &str = "elif [ -x ";

const FALLBACK_SUFFIX: &str = " ]; then";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Restage,
    Check,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Restage => "restage",
            Self::Check => "check",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        match name {
            "restage" => Some(Self::Restage),
            "check" => Some(Self::Check),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Absent,
    Ours { version: u32, mode: Mode },
    Edited { version: u32, mode: Mode },
    Foreign,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    GitDir,
    WorkTree,
    Shared,
}

#[derive(Clone, Debug)]
pub struct Located {
    pub directory: PathBuf,
    pub path: PathBuf,
    pub state: State,
    pub placement: Placement,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Installed {
    Fresh,
    Unchanged,
    Upgraded { version: u32, mode: Mode },
    Forced,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uninstalled {
    Removed(Mode),
    Restored(Mode),
    Absent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Foreign,
    Edited,
    Backup,
}

pub fn locate(cwd: &Path) -> Result<Located> {
    let directory = git::hooks_dir(cwd)?;
    let path = directory.join(NAME);
    let state = state(&path)?;
    let placement = placement(cwd, &directory)?;

    Ok(Located {
        directory,
        path,
        state,
        placement,
    })
}

fn placement(cwd: &Path, directory: &Path) -> Result<Placement> {
    let directory = resolve(directory);
    let git_dir = resolve(&git::common_git_dir(cwd)?);

    if directory.starts_with(&git_dir) {
        return Ok(Placement::GitDir);
    }

    match git::repository_root(cwd) {
        Ok(root) if directory.starts_with(resolve(&root)) => Ok(Placement::WorkTree),
        _ => Ok(Placement::Shared),
    }
}

fn resolve(path: &Path) -> PathBuf {
    let mut missing = Vec::new();
    let mut existing = path;

    loop {
        if let Ok(canonical) = existing.canonicalize() {
            return missing
                .iter()
                .rev()
                .fold(canonical, |resolved, part| resolved.join(part));
        }

        let (Some(parent), Some(name)) = (existing.parent(), existing.file_name()) else {
            return path.to_path_buf();
        };

        missing.push(name.to_owned());
        existing = parent;
    }
}

fn state(path: &Path) -> Result<State> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(State::Absent),
        Err(err) => return Err(Error::io(path, err)),
    };

    let Ok(text) = std::str::from_utf8(&bytes) else {
        return Ok(State::Foreign);
    };

    let Some((version, mode)) = header(text) else {
        return Ok(State::Foreign);
    };

    if is_generated(text, version, mode) {
        Ok(State::Ours { version, mode })
    } else {
        Ok(State::Edited { version, mode })
    }
}

fn header(text: &str) -> Option<(u32, Mode)> {
    let line = text.lines().find(|line| line.starts_with(MARKER))?;
    let fields = line[MARKER.len()..].split_whitespace().filter_map(|field| {
        let (key, value) = field.split_once('=')?;
        Some((key, value))
    });
    let mut version = 0;
    let mut mode = Mode::Restage;

    for (key, value) in fields {
        match key {
            "version" => version = value.parse().unwrap_or(0),
            "mode" => mode = Mode::parse(value).unwrap_or(mode),
            _ => {}
        }
    }
    Some((version, mode))
}

fn is_generated(text: &str, version: u32, mode: Mode) -> bool {
    let Some(fallback) = recorded_fallback(text) else {
        return false;
    };

    render(version, mode, &fallback).is_some_and(|generated| generated == text)
}

fn recorded_fallback(text: &str) -> Option<PathBuf> {
    let line = text
        .lines()
        .find(|line| line.starts_with(FALLBACK_PREFIX))?;
    let quoted = line
        .strip_prefix(FALLBACK_PREFIX)?
        .strip_suffix(FALLBACK_SUFFIX)?;
    let inner = quoted.strip_prefix('\'')?.strip_suffix('\'')?;

    Some(PathBuf::from(inner.replace(r"'\''", "'")))
}

fn script(mode: Mode, fallback: &Path) -> String {
    render(VERSION, mode, fallback).unwrap_or_default()
}

fn render(version: u32, mode: Mode, fallback: &Path) -> Option<String> {
    let note = match version {
        0..=LEGACY_VERSIONS => {
            "# Written by `rust-formatter hook install`; remove it with\n\
             # `rust-formatter hook uninstall`. Editing this file is fine, but the\n\
             # line above is how it is recognised and upgraded -- keep it.\n"
        }

        VERSION => {
            "# Written by `rust-formatter hook install`; remove it with\n\
             # `rust-formatter hook uninstall`. `hook install` refuses to replace\n\
             # a copy that has been edited, and `hook uninstall` leaves it alone.\n"
        }

        _ => return None,
    };

    let preamble = format!(
        "#!/bin/sh\n\
         {MARKER} version={version} mode={mode}\n\
         #\n\
         {note}\
         set -eu\n\
         \n\
         if command -v rust-formatter >/dev/null 2>&1; then\n\
         \tformatter=rust-formatter\n\
         {FALLBACK_PREFIX}{fallback}{FALLBACK_SUFFIX}\n\
         \tformatter={fallback}\n\
         else\n\
         \tprintf 'pre-commit: rust-formatter is not on PATH, and %s is gone.\\n' {fallback} >&2\n\
         \tprintf 'pre-commit: install it again, or run `rust-formatter hook uninstall`.\\n' >&2\n\
         \texit 1\n\
         fi\n\
         \n",
        mode = mode.name(),
        fallback = quote(fallback),
    );

    let action = match mode {
        Mode::Restage => "exec \"$formatter\" --staged --restage\n".to_string(),
        Mode::Check => "if \"$formatter\" --staged --check; then\n\
                        \texit 0\n\
                        fi\n\
                        printf 'pre-commit: run `rust-formatter --staged --restage` and stage the result.\\n' >&2\n\
                        exit 1\n"
            .to_string(),
    };

    Some(preamble + &action)
}

fn quote(path: &Path) -> String {
    let text = path.to_string_lossy();
    format!("'{}'", text.replace('\'', r"'\''"))
}

pub fn install(
    cwd: &Path,
    mode: Mode,
    force: bool,
    fallback: &Path,
) -> Result<(Located, std::result::Result<Installed, Refused>)> {
    let located = locate(cwd)?;
    let body = script(mode, fallback);

    let outcome = match located.state {
        State::Foreign if !force => return Ok((located, Err(Refused::Foreign))),
        State::Edited { .. } if !force => return Ok((located, Err(Refused::Edited))),

        State::Foreign | State::Edited { .. } => {
            let backup = located.directory.join(BACKUP);

            if backup.exists() {
                return Ok((located, Err(Refused::Backup)));
            }

            fs::copy(&located.path, &backup).map_err(|err| Error::io(&backup, err))?;
            Installed::Forced
        }

        State::Ours { version, mode: had } => {
            let existing = fs::read(&located.path).map_err(|err| Error::io(&located.path, err))?;

            if existing == body.as_bytes() {
                Installed::Unchanged
            } else {
                Installed::Upgraded { version, mode: had }
            }
        }

        State::Absent => Installed::Fresh,
    };

    if outcome != Installed::Unchanged {
        write(&located.directory, &located.path, &body)?;
    }
    Ok((located, Ok(outcome)))
}

fn write(directory: &Path, path: &Path, contents: &str) -> Result<()> {
    fs::create_dir_all(directory).map_err(|err| Error::io(directory, err))?;

    let mut file =
        tempfile::NamedTempFile::new_in(directory).map_err(|err| Error::io(directory, err))?;

    file.write_all(contents.as_bytes())
        .map_err(|err| Error::io(path, err))?;
    file.flush().map_err(|err| Error::io(path, err))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        file.as_file()
            .set_permissions(fs::Permissions::from_mode(0o755))
            .map_err(|err| Error::io(path, err))?;
    }

    file.persist(path)
        .map_err(|err| Error::io(path, err.error))?;
    Ok(())
}

pub fn uninstall(cwd: &Path) -> Result<(Located, std::result::Result<Uninstalled, Refused>)> {
    let located = locate(cwd)?;
    let outcome = match located.state {
        State::Foreign => return Ok((located, Err(Refused::Foreign))),
        State::Edited { .. } => return Ok((located, Err(Refused::Edited))),
        State::Absent => Uninstalled::Absent,

        State::Ours { mode, .. } => {
            fs::remove_file(&located.path).map_err(|err| Error::io(&located.path, err))?;

            let backup = located.directory.join(BACKUP);

            if backup.exists() {
                fs::rename(&backup, &located.path).map_err(|err| Error::io(&backup, err))?;
                Uninstalled::Restored(mode)
            } else {
                Uninstalled::Removed(mode)
            }
        }
    };
    Ok((located, Ok(outcome)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hook_we_wrote_is_recognised_with_its_mode() {
        for mode in [Mode::Restage, Mode::Check] {
            let text = script(mode, Path::new("/usr/bin/rust-formatter"));

            assert_eq!(header(&text), Some((VERSION, mode)), "{mode:?}");
        }
    }
    #[test]
    fn an_unreadable_field_still_leaves_the_hook_ours() {
        let bare = format!("#!/bin/sh\n{MARKER}\nexec rust-formatter --staged --restage\n");

        assert_eq!(header(&bare), Some((0, Mode::Restage)));

        let future = format!("#!/bin/sh\n{MARKER} version=99 mode=elsewhere shape=round\n");

        assert_eq!(header(&future), Some((99, Mode::Restage)));
    }

    #[test]
    fn somebody_elses_hook_is_not_ours() {
        assert_eq!(header("#!/bin/sh\nexec cargo fmt --check\n"), None);
        assert_eq!(header(""), None);
    }

    #[test]
    fn the_script_does_what_the_mode_it_names_says() {
        let restage = script(Mode::Restage, Path::new("/opt/rf"));

        assert!(restage.contains("mode=restage"), "{restage}");
        assert!(
            restage.contains("exec \"$formatter\" --staged --restage\n"),
            "{restage}"
        );
        assert!(!restage.contains("--check"), "{restage}");

        let check = script(Mode::Check, Path::new("/opt/rf"));

        assert!(check.contains("mode=check"), "{check}");
        assert!(
            check.contains("if \"$formatter\" --staged --check; then"),
            "{check}"
        );
        assert!(!check.contains("exec"), "{check}");
    }
    #[test]
    fn the_script_is_indented_the_way_a_shell_script_is() {
        for mode in [Mode::Restage, Mode::Check] {
            let text = script(mode, Path::new("/opt/rf"));

            assert!(text.starts_with("#!/bin/sh\n"), "{text}");
            assert!(text.ends_with('\n'), "{text}");

            for line in text.lines() {
                assert!(
                    !line.starts_with("    ") && !line.starts_with(" \t"),
                    "{mode:?}: {line:?} is indented with spaces:\n{text}"
                );
            }
        }
    }
    #[test]
    fn a_missing_formatter_fails_the_commit() {
        let text = script(Mode::Restage, Path::new("/opt/rf"));

        assert!(text.contains("elif [ -x '/opt/rf' ]; then"), "{text}");
        assert!(text.contains("exit 1"), "{text}");
    }
    #[test]
    fn the_fallback_path_is_one_shell_word() {
        assert_eq!(quote(Path::new("/home/a b/rf")), "'/home/a b/rf'");
        assert_eq!(quote(Path::new("/home/it's/rf")), r"'/home/it'\''s/rf'");

        let text = script(Mode::Restage, Path::new("/home/it's/rf"));

        assert!(text.contains(r"'/home/it'\''s/rf'"), "{text}");
    }

    #[test]
    fn a_generated_script_is_recognised_whatever_its_fallback_is_spelled_like() {
        for fallback in ["/opt/rf", "/home/a b/rf", "/home/it's/rf"] {
            for mode in [Mode::Restage, Mode::Check] {
                let text = script(mode, Path::new(fallback));

                assert_eq!(recorded_fallback(&text), Some(PathBuf::from(fallback)));
                assert!(is_generated(&text, VERSION, mode), "{fallback} {mode:?}");
            }
        }
    }

    #[test]
    fn an_older_generated_script_is_still_recognised() {
        let text = render(1, Mode::Check, Path::new("/opt/rf")).unwrap();

        assert!(text.contains("Editing this file is fine"), "{text}");
        assert_eq!(header(&text), Some((1, Mode::Check)));
        assert!(is_generated(&text, 1, Mode::Check));
    }

    #[test]
    fn any_extra_byte_makes_a_script_edited() {
        let text = script(Mode::Restage, Path::new("/opt/rf"));

        assert!(!is_generated(&format!("{text}\n"), VERSION, Mode::Restage));
        assert!(!is_generated(
            &text.replace("set -eu", "set -u"),
            VERSION,
            Mode::Restage
        ));
        assert!(!is_generated(&text, VERSION, Mode::Check));
        assert!(render(VERSION + 1, Mode::Restage, Path::new("/opt/rf")).is_none());
    }
}
