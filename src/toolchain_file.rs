use std::path::{Path, PathBuf};

use crate::detector;

const NAMES: [&str; 2] = ["rust-toolchain.toml", "rust-toolchain"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    pub channel: String,
    pub path: PathBuf,
}

pub fn discover(start: &Path) -> Option<Pin> {
    let workspace =
        detector::find_cargo_manifest(start).map(|manifest| detector::workspace_root(&manifest));

    detector::discovery_ancestors(start, workspace.as_deref(), true)
        .into_iter()
        .flat_map(|dir| NAMES.map(|name| dir.join(name)))
        .find_map(|candidate| {
            read(&candidate).map(|channel| Pin {
                channel,
                path: candidate,
            })
        })
}

fn read(path: &Path) -> Option<String> {
    let source = std::fs::read_to_string(path).ok()?;
    let trimmed = source.trim();

    if trimmed.is_empty() {
        return None;
    }

    if let Ok(document) = trimmed.parse::<toml_edit::DocumentMut>()
        && let Some(table) = document.get("toolchain")
    {
        return table
            .get("channel")
            .and_then(|item| item.as_str())
            .map(str::trim)
            .filter(|channel| !channel.is_empty())
            .map(str::to_owned);
    }

    if is_legacy_spelling(path) {
        bare_channel(trimmed)
    } else {
        None
    }
}

fn is_legacy_spelling(path: &Path) -> bool {
    path.extension().is_none()
}

fn bare_channel(source: &str) -> Option<String> {
    let channel = source.lines().next()?.trim();
    (!channel.is_empty() && !channel.starts_with('#') && !channel.contains(char::is_whitespace))
        .then(|| channel.to_owned())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn at(dir: &Path, name: &str, body: &str) {
        fs::write(dir.join(name), body).unwrap();
    }

    #[test]
    fn the_channel_is_read_out_of_the_toolchain_table() {
        let temp = tempfile::tempdir().unwrap();

        at(
            temp.path(),
            "rust-toolchain.toml",
            "[toolchain]\nchannel = \"nightly-2026-06-01\"\ncomponents = [\"rustfmt\"]\n",
        );

        let found = discover(temp.path()).unwrap();

        assert_eq!(found.channel, "nightly-2026-06-01");
        assert_eq!(found.path, temp.path().join("rust-toolchain.toml"));
    }

    #[test]
    fn a_legacy_file_is_a_bare_channel_name() {
        let temp = tempfile::tempdir().unwrap();

        at(temp.path(), "rust-toolchain", "stable\n");

        assert_eq!(discover(temp.path()).unwrap().channel, "stable");
    }

    #[test]
    fn the_toml_spelling_is_preferred_over_the_legacy_one() {
        let temp = tempfile::tempdir().unwrap();

        at(temp.path(), "rust-toolchain", "stable\n");
        at(
            temp.path(),
            "rust-toolchain.toml",
            "[toolchain]\nchannel = \"beta\"\n",
        );

        assert_eq!(discover(temp.path()).unwrap().channel, "beta");
    }

    #[test]
    fn a_file_with_no_channel_contributes_nothing() {
        let temp = tempfile::tempdir().unwrap();

        at(
            temp.path(),
            "rust-toolchain.toml",
            "[toolchain]\ncomponents = [\"rustfmt\"]\n",
        );

        assert!(discover(temp.path()).is_none());

        at(temp.path(), "rust-toolchain.toml", "this is not = = toml\n");

        assert!(discover(temp.path()).is_none());

        at(temp.path(), "rust-toolchain.toml", "   \n");

        assert!(discover(temp.path()).is_none());
    }

    #[test]
    fn an_unparseable_toml_file_is_not_read_as_a_bare_channel() {
        let temp = tempfile::tempdir().unwrap();

        at(
            temp.path(),
            "rust-toolchain.toml",
            "[toolchain]\nchannel = \"nightly\n",
        );

        assert!(discover(temp.path()).is_none());

        at(temp.path(), "rust-toolchain.toml", "nightly\n");

        assert!(discover(temp.path()).is_none());
    }

    fn workspace_in(dir: &Path) -> PathBuf {
        let member = dir.join("member");

        fs::create_dir_all(&member).unwrap();
        at(dir, "Cargo.toml", "[workspace]\nmembers = [\"member\"]\n");
        at(
            &member,
            "Cargo.toml",
            "[package]\nname = \"member\"\nversion = \"0.1.0\"\n",
        );

        member
    }

    #[test]
    fn a_file_above_the_start_is_found_inside_a_repository() {
        let temp = tempfile::tempdir().unwrap();
        let nested = temp.path().join("crates").join("member");

        fs::create_dir_all(&nested).unwrap();
        fs::create_dir(temp.path().join(".git")).unwrap();
        at(
            temp.path(),
            "rust-toolchain.toml",
            "[toolchain]\nchannel = \"nightly\"\n",
        );

        assert_eq!(discover(&nested).unwrap().channel, "nightly");
    }

    #[test]
    fn a_file_in_a_parent_with_no_repository_or_workspace_is_not_read() {
        let temp = tempfile::tempdir().unwrap();
        let scratch = temp.path().join("scratch");

        fs::create_dir_all(&scratch).unwrap();
        at(
            temp.path(),
            "rust-toolchain.toml",
            "[toolchain]\nchannel = \"nightly\"\n",
        );

        assert!(discover(&scratch).is_none());
        assert_eq!(discover(temp.path()).unwrap().channel, "nightly");
    }

    #[test]
    fn a_pin_above_the_workspace_is_found_inside_a_repository() {
        let temp = tempfile::tempdir().unwrap();
        let workspace = temp.path().join("rust");

        fs::create_dir_all(&workspace).unwrap();
        fs::create_dir(temp.path().join(".git")).unwrap();
        at(
            temp.path(),
            "rust-toolchain.toml",
            "[toolchain]\nchannel = \"nightly\"\n",
        );

        let member = workspace_in(&workspace);

        assert_eq!(discover(&member).unwrap().channel, "nightly");
    }

    #[test]
    fn a_pin_above_the_workspace_is_not_read_without_a_repository() {
        let temp = tempfile::tempdir().unwrap();
        let workspace = temp.path().join("rust");

        fs::create_dir_all(&workspace).unwrap();
        at(
            temp.path(),
            "rust-toolchain.toml",
            "[toolchain]\nchannel = \"nightly\"\n",
        );

        let member = workspace_in(&workspace);

        assert!(discover(&member).is_none());

        at(
            &workspace,
            "rust-toolchain.toml",
            "[toolchain]\nchannel = \"beta\"\n",
        );

        assert_eq!(discover(&member).unwrap().channel, "beta");
    }

    #[test]
    fn the_search_stops_at_the_repository_boundary() {
        let temp = tempfile::tempdir().unwrap();
        let repository = temp.path().join("repository");

        fs::create_dir_all(repository.join(".git")).unwrap();
        at(
            temp.path(),
            "rust-toolchain.toml",
            "[toolchain]\nchannel = \"nightly\"\n",
        );

        assert!(discover(&repository).is_none());
    }
}
