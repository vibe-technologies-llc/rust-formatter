#[path = "support/toolchain.rs"]
mod toolchain;

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command as StdCommand,
};

use assert_cmd::Command;
use predicates::prelude::PredicateBooleanExt;
use tempfile::tempdir;
use toolchain::{needs_nightly, nightly_available};

fn formatter() -> Command {
    let mut cmd = Command::cargo_bin("rust-formatter").unwrap();

    cmd.env("RUST_FORMATTER_CACHE_DIR", cache_dir());
    cmd
}

/// Every suite gets one cache directory of its own, so a run can never read an
/// answer another test wrote and the developer's real cache is left alone.
fn cache_dir() -> &'static std::path::Path {
    static DIR: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    DIR.get_or_init(|| tempfile::tempdir().unwrap()).path()
}

const DIRTY: &str = "foo={path=\"x\"}\n";
const CLEAN: &str = "foo.path = \"x\"\n";

fn write(path: &Path, body: &str) -> PathBuf {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, body).unwrap();
    path.to_path_buf()
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

/// Sets up a repository with one commit, or reports why it could not.
fn git_repo(dir: &Path) -> bool {
    let git = |args: &[&str]| {
        StdCommand::new("git")
            .args(args)
            .current_dir(dir)
            .status()
            .is_ok_and(|status| status.success())
    };

    if !git(&["init", "--quiet", "."]) {
        eprintln!("SKIP: git is unavailable");
        return false;
    }
    git(&["config", "user.email", "test@example.invalid"]);
    git(&["config", "user.name", "test"]);
    write(&dir.join("seed.txt"), "seed\n");
    git(&["add", "-A"])
        && git(&[
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "--quiet",
            "-m",
            "seed",
        ])
}

fn git(dir: &Path, args: &[&str]) {
    assert!(
        StdCommand::new("git")
            .args(args)
            .current_dir(dir)
            .status()
            .unwrap()
            .success(),
        "git {args:?} failed"
    );
}

// ------------------------------------------------------------ multiple paths

#[test]
fn every_named_path_is_formatted() {
    let temp = tempdir().unwrap();
    let a = write(&temp.path().join("a/one.toml"), DIRTY);
    let b = write(&temp.path().join("b/two.toml"), DIRTY);
    let untouched = write(&temp.path().join("c/three.toml"), DIRTY);

    formatter()
        .arg(temp.path().join("a"))
        .arg(temp.path().join("b"))
        .assert()
        .success();

    assert_eq!(read(&a), CLEAN);
    assert_eq!(read(&b), CLEAN);
    assert_eq!(
        read(&untouched),
        DIRTY,
        "an unnamed path must be left alone"
    );
}

/// Naming a directory and a file inside it must not run the file through
/// rustfmt twice, which under `--check` would print its diff twice.
#[test]
fn an_overlapping_path_is_collapsed_into_its_parent() {
    let temp = tempdir().unwrap();
    let nested = write(&temp.path().join("nested/inner.toml"), DIRTY);

    formatter()
        .arg(temp.path())
        .arg(&nested)
        .arg("-v")
        .assert()
        .success()
        .stderr(predicates::str::contains("target: loose directory").count(1));

    assert_eq!(read(&nested), CLEAN);
}

/// A variadic positional in front of `#[arg(last = true)]` is the risky half of
/// clap's grammar: the paths must not swallow the pass-through arguments.
#[test]
fn pass_through_arguments_survive_multiple_paths() {
    let temp = tempdir().unwrap();
    let one = write(&temp.path().join("one.rs"), "fn one() {}\n");
    let two = write(&temp.path().join("two.rs"), "fn two() {}\n");

    formatter()
        .arg(&one)
        .arg(&two)
        .arg("--")
        .arg("--not-a-rustfmt-flag")
        .assert()
        .failure()
        .code(2);
}

#[test]
fn several_targets_collapse_into_one_summary_line() {
    let temp = tempdir().unwrap();

    write(&temp.path().join("a/one.toml"), DIRTY);
    write(&temp.path().join("b/two.toml"), DIRTY);

    formatter()
        .arg(temp.path().join("a"))
        .arg(temp.path().join("b"))
        .assert()
        .success()
        .stderr(predicates::str::contains("Formatted 2 files"));
}

/// With nothing written there is no count to report, so the summary falls back
/// to naming what was covered.
#[test]
fn several_clean_targets_are_named_rather_than_counted() {
    let temp = tempdir().unwrap();

    write(&temp.path().join("a/one.toml"), CLEAN);
    write(&temp.path().join("b/two.toml"), CLEAN);

    formatter()
        .arg(temp.path().join("a"))
        .arg(temp.path().join("b"))
        .assert()
        .success()
        .stderr(predicates::str::contains(
            "Already formatted: 2 targets, 2 files",
        ));
}

// ---------------------------------------------------------------- file lists

#[test]
fn a_file_list_selects_exactly_its_entries() {
    let temp = tempdir().unwrap();
    let listed = write(&temp.path().join("listed.toml"), DIRTY);
    let unlisted = write(&temp.path().join("unlisted.toml"), DIRTY);

    let list = write(
        &temp.path().join("list.txt"),
        &format!("{}\n", listed.display()),
    );

    formatter()
        .arg("--files-from")
        .arg(&list)
        .assert()
        .success();

    assert_eq!(read(&listed), CLEAN);
    assert_eq!(read(&unlisted), DIRTY);
}

/// `git diff -z | rust-formatter --files-from -` is the shape that makes paths
/// with newlines or non-ASCII bytes survive, so both separators have to work
/// without a second flag.
#[test]
fn a_file_list_on_stdin_accepts_either_separator() {
    for separator in ["\n", "\0"] {
        let temp = tempdir().unwrap();
        let one = write(&temp.path().join("one.toml"), DIRTY);
        let two = write(&temp.path().join("two.toml"), DIRTY);

        formatter()
            .arg("--files-from")
            .arg("-")
            .write_stdin(format!(
                "{}{separator}{}{separator}",
                one.display(),
                two.display()
            ))
            .assert()
            .success();

        assert_eq!(read(&one), CLEAN, "separator {separator:?}");
        assert_eq!(read(&two), CLEAN, "separator {separator:?}");
    }
}

/// pre-commit hands over whatever git listed a moment ago; a path deleted since
/// then must not fail the whole run.
#[test]
fn a_file_list_skips_blank_and_vanished_entries() {
    let temp = tempdir().unwrap();
    let kept = write(&temp.path().join("kept.toml"), DIRTY);

    let list = write(
        &temp.path().join("list.txt"),
        &format!(
            "\n{}\n\n{}\n",
            kept.display(),
            temp.path().join("gone.toml").display()
        ),
    );

    formatter()
        .arg("--files-from")
        .arg(&list)
        .assert()
        .success();

    assert_eq!(read(&kept), CLEAN);
}

#[test]
fn an_empty_file_list_is_a_successful_no_op() {
    formatter()
        .arg("--check")
        .arg("--files-from")
        .arg("-")
        .write_stdin("")
        .assert()
        .success()
        .code(0)
        .stderr("");
}

#[test]
fn positional_paths_narrow_a_file_list() {
    let temp = tempdir().unwrap();
    let inside = write(&temp.path().join("keep/one.toml"), DIRTY);
    let outside = write(&temp.path().join("drop/two.toml"), DIRTY);

    let list = write(
        &temp.path().join("list.txt"),
        &format!("{}\n{}\n", inside.display(), outside.display()),
    );

    formatter()
        .arg("--files-from")
        .arg(&list)
        .arg(temp.path().join("keep"))
        .assert()
        .success();

    assert_eq!(read(&inside), CLEAN);
    assert_eq!(read(&outside), DIRTY);
}

// --------------------------------------------------------------- git scoping

#[test]
fn since_selects_committed_and_untracked_changes() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    let committed = write(&temp.path().join("committed.toml"), DIRTY);

    git(temp.path(), &["add", "-A"]);
    git(temp.path(), &["commit", "--quiet", "-m", "change"]);

    let untracked = write(&temp.path().join("untracked.toml"), DIRTY);
    let later = write(&temp.path().join("later.toml"), DIRTY);

    git(temp.path(), &["add", "later.toml"]);
    git(temp.path(), &["commit", "--quiet", "-m", "base"]);

    formatter()
        .current_dir(temp.path())
        .arg("--since")
        .arg("HEAD~2")
        .assert()
        .success();

    assert_eq!(read(&committed), CLEAN);
    assert_eq!(read(&untracked), CLEAN, "a new file is a change too");
    assert_eq!(read(&later), CLEAN, "committed after the ref");
}

#[test]
fn since_with_no_changes_exits_zero_and_says_nothing() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    formatter()
        .current_dir(temp.path())
        .arg("--check")
        .arg("--since")
        .arg("HEAD")
        .assert()
        .success()
        .code(0)
        .stderr("");
}

#[test]
fn since_outside_a_repository_is_a_tool_error() {
    let temp = tempdir().unwrap();

    write(&temp.path().join("a.toml"), DIRTY);

    formatter()
        .current_dir(temp.path())
        .arg("--since")
        .arg("HEAD")
        .assert()
        .failure()
        .code(2)
        .stderr(predicates::str::contains("Not inside a git repository"));
}

#[test]
fn an_unknown_ref_is_a_tool_error() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    formatter()
        .current_dir(temp.path())
        .arg("--since")
        .arg("no-such-ref")
        .assert()
        .failure()
        .code(2)
        .stderr(predicates::str::contains("Unknown git revision"));
}

/// `--all` is a git switch. Without `--end-of-options` it would list every
/// object instead of looking up a ref of that name.
#[test]
fn a_since_ref_that_looks_like_a_git_switch_is_a_ref() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    formatter()
        .current_dir(temp.path())
        .arg("--since")
        .arg("--all")
        .assert()
        .failure()
        .code(2)
        .stderr(predicates::str::contains("Unknown git revision"));
}

#[test]
fn staged_formats_only_staged_paths() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    let staged = write(&temp.path().join("staged.toml"), DIRTY);
    let unstaged = write(&temp.path().join("unstaged.toml"), DIRTY);

    git(temp.path(), &["add", "staged.toml"]);

    formatter()
        .current_dir(temp.path())
        .arg("--staged")
        .assert()
        .success();

    assert_eq!(read(&staged), CLEAN);
    assert_eq!(read(&unstaged), DIRTY);
}

#[test]
fn staged_check_says_it_checked_the_staged_content_of_a_drifted_path() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    let path = write(&temp.path().join("drift.toml"), DIRTY);

    git(temp.path(), &["add", "drift.toml"]);
    write(&path, &format!("{DIRTY}bar={{path=\"y\"}}\n"));

    formatter()
        .current_dir(temp.path())
        .arg("--check")
        .arg("--staged")
        .assert()
        .failure()
        .code(1)
        .stderr(predicates::str::contains(
            "has unstaged changes; checked the staged content",
        ));
}

/// `--staged` selects paths; it must never write to the index on the caller's
/// behalf, or a hook silently rewrites the commit it was asked to inspect.
/// The index fallback must still cover the case it was written for.
#[test]
fn staged_works_before_the_first_commit() {
    let temp = tempdir().unwrap();
    let git_init = StdCommand::new("git")
        .args(["init", "--quiet", "."])
        .current_dir(temp.path())
        .status()
        .is_ok_and(|status| status.success());

    if !git_init {
        eprintln!("SKIP: git is unavailable");
        return;
    }
    git(
        temp.path(),
        &["config", "user.email", "test@example.invalid"],
    );
    git(temp.path(), &["config", "user.name", "test"]);

    let staged = write(&temp.path().join("staged.toml"), DIRTY);
    let untracked = write(&temp.path().join("loose.toml"), DIRTY);

    git(temp.path(), &["add", "staged.toml"]);

    formatter()
        .current_dir(temp.path())
        .arg("--staged")
        .assert()
        .success();

    assert_eq!(read(&staged), CLEAN);
    assert_eq!(read(&untracked), DIRTY);
}

/// A HEAD that exists but cannot be diffed is a git failure, not an unborn
/// branch. Taking the index fallback there would rewrite every tracked file.
#[test]
fn staged_reports_a_git_failure_rather_than_widening() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    let tracked = write(&temp.path().join("tracked.toml"), DIRTY);

    git(temp.path(), &["add", "-A"]);
    git(temp.path(), &["commit", "--quiet", "-m", "tracked"]);

    let staged = write(&temp.path().join("staged.toml"), DIRTY);

    git(temp.path(), &["add", "staged.toml"]);

    let blob = StdCommand::new("git")
        .args(["hash-object", "-w", "seed.txt"])
        .current_dir(temp.path())
        .output()
        .unwrap();

    assert!(blob.status.success());

    git(temp.path(), &["symbolic-ref", "HEAD", "refs/heads/broken"]);
    write(
        &temp.path().join(".git/refs/heads/broken"),
        &String::from_utf8(blob.stdout).unwrap(),
    );

    formatter()
        .current_dir(temp.path())
        .arg("--staged")
        .assert()
        .failure()
        .code(2)
        .stderr(predicates::str::contains("git command failed"));

    assert_eq!(read(&tracked), DIRTY);
    assert_eq!(read(&staged), DIRTY);
}

#[test]
fn staged_never_touches_the_index() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }
    write(&temp.path().join("indexed.toml"), DIRTY);
    git(temp.path(), &["add", "indexed.toml"]);

    let before = StdCommand::new("git")
        .args(["diff", "--cached", "--name-only"])
        .current_dir(temp.path())
        .output()
        .unwrap();

    formatter()
        .current_dir(temp.path())
        .arg("--staged")
        .assert()
        .success();

    let staged_blob = StdCommand::new("git")
        .args(["show", ":indexed.toml"])
        .current_dir(temp.path())
        .output()
        .unwrap();

    assert_eq!(String::from_utf8(staged_blob.stdout).unwrap(), DIRTY);
    assert!(before.status.success());
}

fn show(dir: &Path, spec: &str) -> String {
    let output = StdCommand::new("git")
        .args(["show", spec])
        .current_dir(dir)
        .output()
        .unwrap();

    assert!(output.status.success(), "git show {spec} failed");
    String::from_utf8(output.stdout).unwrap()
}

/// The whole point of `--staged`: without `--restage` the commit carries the
/// bytes the formatter replaced.
#[test]
fn restage_puts_the_formatted_bytes_in_the_index() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    let indexed = write(&temp.path().join("indexed.toml"), DIRTY);

    git(temp.path(), &["add", "indexed.toml"]);

    formatter()
        .current_dir(temp.path())
        .args(["--staged", "--restage"])
        .assert()
        .success();

    assert_eq!(read(&indexed), CLEAN);
    assert_eq!(show(temp.path(), ":indexed.toml"), CLEAN);
}

#[test]
fn restage_formats_a_partially_staged_path_in_the_index_and_leaves_its_working_copy() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    let drifted = write(&temp.path().join("drifted.toml"), DIRTY);
    let clean = write(&temp.path().join("clean.toml"), DIRTY);
    let unstaged = format!("{DIRTY}bar={{path=\"y\"}}\n");

    git(temp.path(), &["add", "-A"]);
    write(&drifted, &unstaged);

    formatter()
        .current_dir(temp.path())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(["--staged", "--restage"])
        .assert()
        .success()
        .stderr(predicates::str::contains(
            "drifted.toml has unstaged changes; formatted the staged content in the index and \
             left the working tree alone",
        ))
        .stderr(predicates::str::contains("was not re-added").not());

    assert_eq!(read(&clean), CLEAN);
    assert_eq!(show(temp.path(), ":clean.toml"), CLEAN);
    assert_eq!(show(temp.path(), ":drifted.toml"), CLEAN);
    assert_eq!(read(&drifted), unstaged);
}

fn isolated_git(dir: &Path, args: &[&str]) {
    let status = StdCommand::new("git")
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .status()
        .unwrap();

    assert!(status.success(), "git {args:?} failed");
}

fn staged_check(dir: &Path) -> assert_cmd::assert::Assert {
    formatter()
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(["--staged", "--check"])
        .assert()
}

#[test]
fn staged_check_fails_on_a_dirty_blob_whose_working_copy_was_fixed() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    let path = write(&temp.path().join("saved.toml"), DIRTY);

    isolated_git(temp.path(), &["add", "saved.toml"]);
    write(&path, CLEAN);

    staged_check(temp.path())
        .failure()
        .code(1)
        .stdout(predicates::str::contains("-foo={path=\"x\"}"))
        .stdout(predicates::str::contains("+foo.path = \"x\""))
        .stderr(predicates::str::contains(
            "saved.toml has unstaged changes; checked the staged content",
        ));

    assert_eq!(read(&path), CLEAN);
    assert_eq!(show(temp.path(), ":saved.toml"), DIRTY);
}

#[test]
fn staged_check_passes_a_clean_blob_whose_working_copy_is_dirty() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    let path = write(&temp.path().join("kept.toml"), CLEAN);

    isolated_git(temp.path(), &["add", "kept.toml"]);
    write(&path, DIRTY);

    staged_check(temp.path()).success().stdout("");

    assert_eq!(read(&path), DIRTY);
}

#[test]
fn staged_list_different_names_a_dirty_blob_whose_working_copy_was_fixed() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    let path = write(&temp.path().join("saved.toml"), DIRTY);

    isolated_git(temp.path(), &["add", "saved.toml"]);
    write(&path, CLEAN);

    formatter()
        .current_dir(temp.path())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(["--staged", "--list-different"])
        .assert()
        .failure()
        .code(1)
        .stdout(predicates::str::ends_with("saved.toml\n"));
}

#[test]
fn restage_formats_a_dirty_blob_whose_working_copy_was_fixed() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    let path = write(&temp.path().join("saved.toml"), DIRTY);

    isolated_git(temp.path(), &["add", "saved.toml"]);
    write(&path, CLEAN);

    formatter()
        .current_dir(temp.path())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(["--staged", "--restage"])
        .assert()
        .success();

    let unstaged = StdCommand::new("git")
        .args(["diff", "--name-only"])
        .current_dir(temp.path())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();

    assert_eq!(read(&path), CLEAN);
    assert_eq!(show(temp.path(), ":saved.toml"), CLEAN);
    assert_eq!(String::from_utf8(unstaged.stdout).unwrap(), "");
}

#[cfg(unix)]
#[test]
fn restage_keeps_the_executable_bit_of_a_drifted_blob() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    let path = write(&temp.path().join("tool.toml"), DIRTY);

    isolated_git(temp.path(), &["add", "tool.toml"]);
    isolated_git(temp.path(), &["update-index", "--chmod=+x", "tool.toml"]);
    write(&path, &format!("{DIRTY}bar=1\n"));

    formatter()
        .current_dir(temp.path())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(["--staged", "--restage"])
        .assert()
        .success();

    let staged = StdCommand::new("git")
        .args(["ls-files", "--stage", "tool.toml"])
        .current_dir(temp.path())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();

    assert!(
        String::from_utf8(staged.stdout)
            .unwrap()
            .starts_with("100755 "),
        "the index entry lost its mode"
    );
    assert_eq!(show(temp.path(), ":tool.toml"), CLEAN);
}

#[test]
fn a_drifted_path_under_a_line_ending_conversion_is_refused() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    write(
        &temp.path().join(".gitattributes"),
        "*.toml text eol=crlf\n",
    );

    let path = write(&temp.path().join("crlf.toml"), "foo={path=\"x\"}\r\n");

    isolated_git(temp.path(), &["add", ".gitattributes", "crlf.toml"]);
    write(&path, "foo={path=\"x\"}\r\nbar=1\r\n");

    staged_check(temp.path())
        .failure()
        .code(2)
        .stderr(predicates::str::contains("line-ending conversion"));

    let json = formatter()
        .current_dir(temp.path())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(["--staged", "--check", "--message-format", "json"])
        .output()
        .unwrap();

    assert_eq!(json.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&json.stdout).contains("\"staged-content-converted\""),
        "{}",
        String::from_utf8_lossy(&json.stdout)
    );
}

#[test]
fn a_drifted_rust_blob_is_checked_at_its_own_path() {
    needs_nightly!();

    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    write(
        &temp.path().join("Cargo.toml"),
        "[package]\nname = \"blob\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );

    let path = write(&temp.path().join("src/lib.rs"), "pub async fn f( ) {}\n");

    isolated_git(temp.path(), &["add", "src/lib.rs"]);
    write(&path, "pub async fn f() {}\n");

    staged_check(temp.path())
        .failure()
        .code(1)
        .stdout(predicates::str::contains("-pub async fn f( ) {}"))
        .stdout(predicates::str::contains("src/lib.rs"));

    assert_eq!(read(&path), "pub async fn f() {}\n");
}

#[test]
fn restage_reaches_the_index_of_each_submodule() {
    let temp = tempdir().unwrap();
    let inner = temp.path().join("sub");

    fs::create_dir_all(&inner).unwrap();
    if !git_repo(&inner) {
        return;
    }

    let outer = temp.path().join("super");

    fs::create_dir_all(&outer).unwrap();
    if !git_repo(&outer) {
        return;
    }

    let added = StdCommand::new("git")
        .args([
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "--quiet",
            "../sub",
            "sub",
        ])
        .current_dir(&outer)
        .status()
        .unwrap();

    if !added.success() {
        eprintln!("SKIP: this git refuses a local submodule");
        return;
    }
    git(&outer, &["commit", "--quiet", "-m", "add submodule"]);

    let nested = write(&outer.join("sub/nested.toml"), DIRTY);

    git(&outer.join("sub"), &["add", "nested.toml"]);

    formatter()
        .current_dir(&outer)
        .args(["--staged", "--list-files"])
        .assert()
        .success()
        .stdout("");

    formatter()
        .current_dir(&outer)
        .args(["--staged", "--recurse-submodules", "--restage"])
        .assert()
        .success();

    assert_eq!(read(&nested), CLEAN);
    assert_eq!(show(&outer.join("sub"), ":nested.toml"), CLEAN);
}

#[test]
fn a_submodule_uses_its_own_index_when_the_hook_names_the_superproject_index() {
    let temp = tempdir().unwrap();
    let inner = temp.path().join("sub");

    fs::create_dir_all(&inner).unwrap();
    if !git_repo(&inner) {
        return;
    }

    let outer = temp.path().join("super");

    fs::create_dir_all(&outer).unwrap();
    if !git_repo(&outer) {
        return;
    }

    let added = StdCommand::new("git")
        .args([
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "--quiet",
            "../sub",
            "sub",
        ])
        .current_dir(&outer)
        .status()
        .unwrap();

    if !added.success() {
        eprintln!("SKIP: this git refuses a local submodule");
        return;
    }
    git(&outer, &["commit", "--quiet", "-m", "add submodule"]);

    let submodule = outer.join("sub");
    let superproject_index = fs::canonicalize(outer.join(".git/index")).unwrap();
    let superproject_file = write(&outer.join("shadow.toml"), DIRTY);

    git(&outer, &["add", "shadow.toml"]);

    let unstaged = write(&submodule.join("shadow.toml"), DIRTY);
    let staged = write(&submodule.join("staged.toml"), DIRTY);

    git(&submodule, &["add", "staged.toml"]);

    let listed = formatter()
        .current_dir(&outer)
        .env("GIT_INDEX_FILE", &superproject_index)
        .args(["--staged", "--recurse-submodules", "--list-files"])
        .output()
        .unwrap();
    let listed = String::from_utf8(listed.stdout).unwrap();

    assert!(listed.contains("staged.toml"), "{listed}");
    assert!(!listed.contains("sub/shadow.toml"), "{listed}");

    formatter()
        .current_dir(&outer)
        .env("GIT_INDEX_FILE", &superproject_index)
        .args(["--staged", "--recurse-submodules", "--restage"])
        .assert()
        .success();

    assert_eq!(read(&superproject_file), CLEAN);
    assert_eq!(read(&unstaged), DIRTY);
    assert_eq!(read(&staged), CLEAN);
    assert_eq!(show(&submodule, ":staged.toml"), CLEAN);
    assert_eq!(show(&outer, ":shadow.toml"), CLEAN);
    assert!(
        !StdCommand::new("git")
            .args(["cat-file", "-e", ":staged.toml"])
            .current_dir(&outer)
            .status()
            .unwrap()
            .success(),
        "the submodule's path was written to the superproject's index"
    );
}

#[test]
fn restage_needs_staged_and_refuses_a_read_only_run() {
    let temp = tempdir().unwrap();

    write(&temp.path().join("a.toml"), DIRTY);

    formatter()
        .current_dir(temp.path())
        .arg("--restage")
        .assert()
        .code(2);
    formatter()
        .current_dir(temp.path())
        .args(["--staged", "--restage", "--check"])
        .assert()
        .code(2);
    formatter()
        .current_dir(temp.path())
        .args(["--staged", "--restage", "--emit", "stdout", "a.toml"])
        .assert()
        .code(2)
        .stderr(predicates::str::contains("--emit stdout"));
}

/// An untracked file differs from every ref, so the ref does not select it; the
/// flag is what says whether that counts as a change.
#[test]
fn no_untracked_drops_the_files_no_ref_can_describe() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    let untracked = write(&temp.path().join("untracked.toml"), DIRTY);

    formatter()
        .current_dir(temp.path())
        .args(["--since", "HEAD", "--no-untracked"])
        .assert()
        .success();

    assert_eq!(read(&untracked), DIRTY);

    formatter()
        .current_dir(temp.path())
        .args(["--since", "HEAD"])
        .assert()
        .success();

    assert_eq!(read(&untracked), CLEAN);
}

#[test]
fn recurse_submodules_needs_a_git_scope_to_narrow() {
    let temp = tempdir().unwrap();

    write(&temp.path().join("a.toml"), DIRTY);

    formatter()
        .current_dir(temp.path())
        .arg("--recurse-submodules")
        .assert()
        .code(2)
        .stderr(predicates::str::contains("--recurse-submodules"));
}

#[test]
fn no_untracked_only_applies_to_since() {
    let temp = tempdir().unwrap();

    formatter()
        .current_dir(temp.path())
        .args(["--staged", "--no-untracked"])
        .assert()
        .code(2);
}

/// A shallow clone has no fork point, so the comparison quietly became one
/// against the ref tip. Saying so is the difference between a narrowed run and
/// a wrong one.
#[test]
fn a_missing_merge_base_is_reported_rather_than_assumed() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    let first = StdCommand::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(temp.path())
        .output()
        .unwrap();
    let first = String::from_utf8(first.stdout).unwrap().trim().to_string();

    git(
        temp.path(),
        &["checkout", "--quiet", "--orphan", "unrelated"],
    );
    git(temp.path(), &["rm", "-q", "-rf", "."]);
    write(&temp.path().join("other.toml"), DIRTY);
    git(temp.path(), &["add", "-A"]);
    git(temp.path(), &["commit", "--quiet", "-m", "unrelated"]);

    formatter()
        .current_dir(temp.path())
        .args(["--since", &first])
        .assert()
        .success()
        .stderr(predicates::str::contains("no merge base"));
}

#[test]
fn list_files_warns_about_a_missing_merge_base_like_a_listing_does() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    let first = StdCommand::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(temp.path())
        .output()
        .unwrap();
    let first = String::from_utf8(first.stdout).unwrap().trim().to_string();

    git(
        temp.path(),
        &["checkout", "--quiet", "--orphan", "unrelated"],
    );
    git(temp.path(), &["rm", "-q", "-rf", "."]);
    write(&temp.path().join("other.toml"), DIRTY);
    git(temp.path(), &["add", "-A"]);
    git(
        temp.path(),
        &[
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "--quiet",
            "-m",
            "unrelated",
        ],
    );

    let warning = |flag: &str| {
        let out = formatter()
            .current_dir(temp.path())
            .args(["--since", &first, flag])
            .output()
            .unwrap();

        String::from_utf8(out.stderr).unwrap()
    };

    let different = warning("-l");
    let files = warning("--list-files");

    assert!(different.contains("no merge base"), "{different}");
    assert_eq!(files, different);

    let json = formatter()
        .current_dir(temp.path())
        .args([
            "--since",
            &first,
            "--list-files",
            "--message-format",
            "json",
        ])
        .assert()
        .success()
        .get_output()
        .clone();

    let envelope: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();

    assert!(
        envelope["warnings"][0]
            .as_str()
            .is_some_and(|text| text.contains("no merge base")),
        "{envelope}"
    );
}

/// `--diff-filter` omitted `T`, so a path that swapped between a symlink and a
/// regular file was never selected.
#[cfg(unix)]
#[test]
fn a_type_change_is_a_change() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }
    write(&temp.path().join("real.toml"), CLEAN);

    let swapped = temp.path().join("swapped.toml");

    std::os::unix::fs::symlink("real.toml", &swapped).unwrap();
    git(temp.path(), &["add", "-A"]);
    git(temp.path(), &["commit", "--quiet", "-m", "link"]);

    fs::remove_file(&swapped).unwrap();
    write(&swapped, DIRTY);
    git(temp.path(), &["add", "swapped.toml"]);

    formatter()
        .current_dir(temp.path())
        .arg("--staged")
        .assert()
        .success();

    assert_eq!(read(&swapped), CLEAN);
}

/// The hazard `--staged` warns about applies to any scope that formats the
/// working tree while something else is staged.
#[test]
fn since_warns_when_a_selected_path_is_partially_staged() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    let drifted = write(&temp.path().join("drifted.toml"), DIRTY);

    git(temp.path(), &["add", "-A"]);
    write(&drifted, &format!("{DIRTY}bar={{path=\"y\"}}\n"));

    formatter()
        .current_dir(temp.path())
        .args(["--since", "HEAD"])
        .assert()
        .success()
        .stderr(predicates::str::contains(
            "has unstaged changes; formatted the working tree",
        ));
}

const CACHEDIR_TAG: &str = "Signature: 8a477f597d28d172789f06886806bc55\n";

struct PrunedLocation {
    name: &'static str,
    file: &'static str,
    fixture: &'static [(&'static str, &'static str)],
    args: &'static [&'static str],
}

const PRUNED_LOCATIONS: [PrunedLocation; 6] = [
    PrunedLocation {
        name: "vendored crate with a checksum",
        file: "third_party/dep/src/data.toml",
        fixture: &[("third_party/dep/.cargo-checksum.json", "{\"files\":{}}\n")],
        args: &[],
    },
    PrunedLocation {
        name: "build directory tagged CACHEDIR.TAG",
        file: "build-out/debug/build/x/out/gen.toml",
        fixture: &[("build-out/CACHEDIR.TAG", CACHEDIR_TAG)],
        args: &[],
    },
    PrunedLocation {
        name: "hidden directory",
        file: ".hidden/a.toml",
        fixture: &[],
        args: &[],
    },
    PrunedLocation {
        name: "--ignore-path match",
        file: "ignored/a.toml",
        fixture: &[("patterns.ignore", "ignored/\n")],
        args: &["--ignore-path", "patterns.ignore"],
    },
    PrunedLocation {
        name: "--exclude match",
        file: "generated/a.toml",
        fixture: &[],
        args: &["--exclude", "generated"],
    },
    PrunedLocation {
        name: "--max-depth bound",
        file: "deep/er/a.toml",
        fixture: &[],
        args: &["--max-depth", "1"],
    },
];

#[derive(Clone, Copy, Debug)]
enum ListedScope {
    Staged,
    Since,
    FilesFrom,
}

fn commit_all(dir: &Path, message: &str) {
    git(dir, &["add", "-A"]);
    git(
        dir,
        &[
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "--quiet",
            "-m",
            message,
        ],
    );
}

#[test]
fn listed_paths_skip_every_location_the_walk_prunes() {
    let mut rewritten = Vec::new();

    for location in &PRUNED_LOCATIONS {
        for scope in [
            ListedScope::Staged,
            ListedScope::Since,
            ListedScope::FilesFrom,
        ] {
            let temp = tempdir().unwrap();
            let lists = tempdir().unwrap();

            if !git_repo(temp.path()) {
                return;
            }
            for (path, body) in location.fixture {
                write(&temp.path().join(path), body);
            }

            let pruned = write(&temp.path().join(location.file), DIRTY);
            let kept = write(&temp.path().join("kept.toml"), DIRTY);

            let mut cmd = formatter();

            cmd.current_dir(temp.path()).args(location.args);
            match scope {
                ListedScope::Staged => {
                    git(temp.path(), &["add", "-A"]);
                    cmd.arg("--staged");
                }
                ListedScope::Since => {
                    commit_all(temp.path(), "change");
                    cmd.args(["--since", "HEAD~1"]);
                }
                ListedScope::FilesFrom => {
                    let list = write(
                        &lists.path().join("list.txt"),
                        &format!("{}\n{}\n", pruned.display(), kept.display()),
                    );

                    cmd.arg("--files-from").arg(list);
                }
            }
            cmd.assert().success();

            assert_eq!(read(&kept), CLEAN, "{} under {scope:?}", location.name);
            if read(&pruned) != DIRTY {
                rewritten.push(format!("{} under {scope:?}", location.name));
            }
        }
    }

    assert!(rewritten.is_empty(), "rewritten: {rewritten:#?}");
}

#[test]
fn a_listed_file_outside_the_working_directory_is_judged_from_its_repository() {
    let temp = tempdir().unwrap();
    let elsewhere = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    let hidden = write(&temp.path().join(".hidden/a.toml"), DIRTY);
    let kept = write(&temp.path().join("kept.toml"), DIRTY);

    let list = write(
        &elsewhere.path().join("list.txt"),
        &format!("{}\n{}\n", hidden.display(), kept.display()),
    );

    formatter()
        .current_dir(elsewhere.path())
        .arg("--files-from")
        .arg(&list)
        .assert()
        .success();

    assert_eq!(read(&kept), CLEAN);
    assert_eq!(read(&hidden), DIRTY);
}

#[test]
fn a_named_file_in_a_pruned_location_is_still_formatted() {
    for location in PRUNED_LOCATIONS
        .iter()
        .filter(|location| location.args.is_empty())
    {
        let temp = tempdir().unwrap();

        for (path, body) in location.fixture {
            write(&temp.path().join(path), body);
        }

        let named = write(&temp.path().join(location.file), DIRTY);

        formatter()
            .current_dir(temp.path())
            .arg(&named)
            .assert()
            .success();

        assert_eq!(read(&named), CLEAN, "{}", location.name);
    }
}

#[test]
fn a_git_scope_narrowed_to_a_pruned_file_still_formats_it() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    let named = write(&temp.path().join(".hidden/a.toml"), DIRTY);
    let sibling = write(&temp.path().join(".hidden/b.toml"), DIRTY);

    git(temp.path(), &["add", "-A"]);

    formatter()
        .current_dir(temp.path())
        .arg("--staged")
        .arg(&named)
        .assert()
        .success();

    assert_eq!(read(&named), CLEAN);
    assert_eq!(read(&sibling), DIRTY);
}

#[test]
fn max_depth_under_a_git_scope_is_measured_from_the_named_directory() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    let shallow = write(&temp.path().join("sub/top.toml"), DIRTY);
    let deep = write(&temp.path().join("sub/one/two.toml"), DIRTY);

    git(temp.path(), &["add", "-A"]);

    formatter()
        .current_dir(temp.path())
        .args(["--staged", "--max-depth", "1", "sub"])
        .assert()
        .success();

    assert_eq!(read(&shallow), CLEAN);
    assert_eq!(read(&deep), DIRTY);
}

// ------------------------------------------------------------ workspace scope

fn workspace(root: &Path) {
    write(
        &root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/a\", \"crates/b\"]\nresolver = \"2\"\n",
    );
    for name in ["a", "b"] {
        let dir = root.join("crates").join(name);

        write(
            &dir.join("Cargo.toml"),
            &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        );
        write(&dir.join("src/lib.rs"), "pub fn f() {}\n");
        write(&dir.join("data.toml"), DIRTY);
        write(&dir.join("src/nested.toml"), DIRTY);
    }
}

/// Naming a directory inside a member rewrote the whole workspace, because the
/// run worked from the manifest the search walked up to rather than the path
/// that was typed.
#[test]
fn a_named_subdirectory_does_not_widen_to_the_workspace() {
    let temp = tempdir().unwrap();

    workspace(temp.path());

    formatter()
        .current_dir(temp.path())
        .args(["--toml-only", "crates/a/src"])
        .assert()
        .success();

    assert_eq!(read(&temp.path().join("crates/a/src/nested.toml")), CLEAN);
    assert_eq!(read(&temp.path().join("crates/a/data.toml")), DIRTY);
    assert_eq!(read(&temp.path().join("crates/b/data.toml")), DIRTY);
}

/// A directory that holds members but is not one itself is still just that
/// directory.
#[test]
fn a_named_directory_above_the_members_covers_only_what_it_holds() {
    let temp = tempdir().unwrap();

    workspace(temp.path());
    write(&temp.path().join("loose.toml"), DIRTY);

    formatter()
        .current_dir(temp.path())
        .args(["--toml-only", "crates"])
        .assert()
        .success();

    assert_eq!(read(&temp.path().join("crates/a/data.toml")), CLEAN);
    assert_eq!(read(&temp.path().join("crates/b/data.toml")), CLEAN);
    assert_eq!(read(&temp.path().join("loose.toml")), DIRTY);
}

/// Two members of one workspace are one cargo target under `--all`, keyed by
/// cargo's workspace root rather than each package directory.
#[test]
fn two_workspace_members_collapse_to_one_target() {
    let temp = tempdir().unwrap();

    workspace(temp.path());

    formatter()
        .current_dir(temp.path())
        .args(["--toml-only", "-v", "crates/a", "crates/b"])
        .assert()
        .success()
        .stderr(predicates::str::contains("target: cargo project").count(1));
}

/// Naming the package itself is what `--all` is about, so that stays wide.
#[test]
fn a_named_package_still_covers_the_workspace_under_all() {
    let temp = tempdir().unwrap();

    workspace(temp.path());

    formatter()
        .current_dir(temp.path())
        .args(["--toml-only", "crates/a"])
        .assert()
        .success();

    assert_eq!(read(&temp.path().join("crates/b/data.toml")), CLEAN);

    let temp = tempdir().unwrap();

    workspace(temp.path());
    formatter()
        .current_dir(temp.path())
        .args(["--toml-only", "--no-all", "crates/a"])
        .assert()
        .success();

    assert_eq!(read(&temp.path().join("crates/b/data.toml")), DIRTY);
}

#[test]
fn list_files_union_of_language_flags_matches_the_default() {
    let temp = tempdir().unwrap();

    workspace(temp.path());

    let listed = |args: &[&str]| {
        let stdout = formatter()
            .current_dir(temp.path())
            .args(args)
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
        let mut lines: Vec<String> = String::from_utf8(stdout)
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect();

        lines.sort();
        lines
    };

    let both = listed(&["--list-files"]);
    let rust = listed(&["--list-files", "--rust-only"]);
    let toml = listed(&["--list-files", "--toml-only"]);
    let mut union = rust.clone();

    union.extend(toml.iter().cloned());
    union.sort();
    union.dedup();

    assert_eq!(both, union);
    assert!(!rust.is_empty(), "{rust:?}");
    assert!(!toml.is_empty(), "{toml:?}");
}

#[test]
fn a_nested_non_member_is_out_of_a_package_run() {
    let temp = tempdir().unwrap();

    workspace(temp.path());

    let nested = temp.path().join("crates/a/nested");

    write(
        &nested.join("Cargo.toml"),
        "[package]\nname = \"nested\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(&nested.join("data.toml"), DIRTY);
    write(&nested.join("src/lib.rs"), "pub fn f(  ){}\n");

    formatter()
        .current_dir(temp.path())
        .args(["--toml-only", "--no-all", "crates/a"])
        .assert()
        .success();

    assert_eq!(read(&temp.path().join("crates/a/data.toml")), CLEAN);
    assert_eq!(read(&nested.join("data.toml")), DIRTY);
}

#[test]
fn all_without_cargo_uses_one_member_scope() {
    let temp = tempdir().unwrap();

    workspace(temp.path());

    let local = temp.path().join("crates").join("local");

    write(
        &local.join("Cargo.toml"),
        "[package]\nname = \"local\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(&local.join("data.toml"), DIRTY);
    write(&local.join("src/lib.rs"), "pub fn f(  ){}\n");
    write(&temp.path().join("crates/b/src/lib.rs"), "pub fn f(  ){}\n");

    let empty = tempdir().unwrap();

    formatter()
        .env("PATH", empty.path())
        .env_remove("RUSTFMT")
        .current_dir(temp.path())
        .args(["--toml-only"])
        .assert()
        .success();

    assert_eq!(read(&temp.path().join("crates/a/data.toml")), CLEAN);
    assert_eq!(read(&temp.path().join("crates/b/data.toml")), CLEAN);
    assert_eq!(read(&local.join("data.toml")), DIRTY);

    if !nightly_available() {
        return;
    }

    let rustfmt = StdCommand::new("rustup")
        .args(["which", "rustfmt", "--toolchain", "nightly"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|text| text.trim().to_owned());
    let Some(rustfmt) = rustfmt else {
        return;
    };
    let bin = empty.path().join("rustfmt");

    #[cfg(unix)]
    std::os::unix::fs::symlink(&rustfmt, &bin).unwrap();
    #[cfg(not(unix))]
    fs::copy(&rustfmt, &bin).unwrap();

    formatter()
        .env("PATH", empty.path())
        .env("RUSTFMT", &bin)
        .current_dir(temp.path())
        .args(["--rust-only"])
        .assert()
        .success();

    assert_eq!(
        read(&temp.path().join("crates/b/src/lib.rs")),
        "pub fn f() {}\n"
    );
    assert_eq!(read(&local.join("src/lib.rs")), "pub fn f(  ){}\n");
}

/// Two members of one workspace are one run: the selection-time dedup cannot
/// see that on its own, because it resolves the workspace differently from the
/// run.
#[test]
fn two_named_members_are_walked_once() {
    let temp = tempdir().unwrap();

    workspace(temp.path());

    formatter()
        .current_dir(temp.path())
        .args(["--toml-only", "crates/a", "crates/b"])
        .assert()
        .success();

    // One target, and every file counted once: a second walk would report the
    // same workspace twice over.
    formatter()
        .current_dir(temp.path())
        .args(["--toml-only", "crates/a", "crates/b"])
        .assert()
        .success()
        .stderr(predicates::str::contains(
            "Already formatted: Cargo project",
        ))
        .stderr(predicates::str::contains("2 targets").not());
}

fn package(root: &Path) {
    write(
        &root.join("Cargo.toml"),
        "[package]\nname = \"p\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(&root.join("src/main.rs"), "fn main() {}\n");
    write(&root.join("src/clean.toml"), CLEAN);
    write(&root.join("tests/dirty.toml"), DIRTY);
}

#[test]
fn two_named_subdirectories_of_one_package_are_both_checked() {
    let temp = tempdir().unwrap();

    package(temp.path());

    for order in [["src", "tests"], ["tests", "src"]] {
        formatter()
            .current_dir(temp.path())
            .args(["--toml-only", "--check"])
            .args(order)
            .assert()
            .code(1);
    }
}

#[test]
fn two_named_subdirectories_of_workspace_members_are_both_formatted() {
    let temp = tempdir().unwrap();

    workspace(temp.path());

    formatter()
        .current_dir(temp.path())
        .args(["--toml-only", "crates/a/src", "crates/b/src"])
        .assert()
        .success();

    assert_eq!(read(&temp.path().join("crates/a/src/nested.toml")), CLEAN);
    assert_eq!(read(&temp.path().join("crates/b/src/nested.toml")), CLEAN);
    assert_eq!(read(&temp.path().join("crates/a/data.toml")), DIRTY);
    assert_eq!(read(&temp.path().join("crates/b/data.toml")), DIRTY);
}

#[test]
fn a_named_package_absorbs_a_named_subdirectory_in_either_order() {
    for order in [["crates/a/src", "crates/a"], ["crates/a", "crates/a/src"]] {
        let temp = tempdir().unwrap();

        workspace(temp.path());

        formatter()
            .current_dir(temp.path())
            .args(["--toml-only", "--no-all", "-v"])
            .args(order)
            .assert()
            .success()
            .stderr(predicates::str::contains("target: cargo project").count(1));

        assert_eq!(read(&temp.path().join("crates/a/data.toml")), CLEAN);
        assert_eq!(read(&temp.path().join("crates/a/src/nested.toml")), CLEAN);
        assert_eq!(read(&temp.path().join("crates/b/data.toml")), DIRTY);
    }
}

// ------------------------------------------------------------ include/exclude

#[test]
fn exclude_drops_a_subtree_and_include_narrows_to_one() {
    let temp = tempdir().unwrap();
    let kept = write(&temp.path().join("src/keep.toml"), DIRTY);
    let dropped = write(&temp.path().join("vendored/drop.toml"), DIRTY);

    formatter()
        .arg(temp.path())
        .arg("--exclude")
        .arg("vendored/**")
        .assert()
        .success();

    assert_eq!(read(&kept), CLEAN);
    assert_eq!(read(&dropped), DIRTY);

    let only = write(&temp.path().join("vendored/drop.toml"), DIRTY);

    formatter()
        .arg(temp.path())
        .arg("--include")
        .arg("vendored/**")
        .assert()
        .success();

    assert_eq!(read(&only), CLEAN);
}

#[test]
fn a_glob_that_matches_nothing_exits_zero_and_says_nothing() {
    let temp = tempdir().unwrap();

    write(&temp.path().join("a.toml"), DIRTY);

    formatter()
        .arg("--check")
        .arg(temp.path())
        .arg("--exclude")
        .arg("**")
        .assert()
        .success()
        .code(0)
        .stderr("");
}

#[test]
fn excluding_a_named_file_selects_nothing_rather_than_failing() {
    let temp = tempdir().unwrap();
    let path = write(&temp.path().join("a.toml"), DIRTY);

    formatter()
        .arg(&path)
        .arg("--exclude")
        .arg("a.toml")
        .assert()
        .success()
        .code(0);

    assert_eq!(read(&path), DIRTY);
}

#[test]
fn an_invalid_glob_is_reported_rather_than_ignored() {
    let temp = tempdir().unwrap();

    write(&temp.path().join("a.toml"), DIRTY);

    formatter()
        .arg(temp.path())
        .arg("--exclude")
        .arg("a[")
        .assert()
        .failure()
        .code(2)
        .stderr(predicates::str::contains("Invalid glob pattern"));
}

// ------------------------------------------------------- language selection

#[test]
fn rust_only_leaves_toml_alone() {
    needs_nightly!();

    let temp = tempdir().unwrap();
    let toml = write(&temp.path().join("a.toml"), DIRTY);
    let rust = write(&temp.path().join("a.rs"), "fn  a() {}\n");

    formatter()
        .arg(temp.path())
        .arg("--rust-only")
        .assert()
        .success();

    assert_eq!(read(&toml), DIRTY);
    assert_eq!(read(&rust), "fn a() {}\n");
}

/// `--toml-only` has to short-circuit the toolchain preflight entirely, or it
/// is useless in an image with no rustup.
#[test]
fn toml_only_never_resolves_a_toolchain() {
    let temp = tempdir().unwrap();
    let toml = write(&temp.path().join("a.toml"), DIRTY);
    let rust = write(&temp.path().join("a.rs"), "fn  a() {}\n");

    formatter()
        .arg(temp.path())
        .arg("--toml-only")
        .arg("--toolchain")
        .arg("no-such-toolchain")
        .assert()
        .success();

    assert_eq!(read(&toml), CLEAN);
    assert_eq!(read(&rust), "fn  a() {}\n");
}

#[test]
fn rust_only_and_toml_only_conflict() {
    formatter()
        .arg("--rust-only")
        .arg("--toml-only")
        .assert()
        .failure()
        .code(2);
}

// ---------------------------------------------------------- walker toggles

#[test]
fn hidden_walks_dot_directories_but_never_git() {
    let temp = tempdir().unwrap();
    let visible = write(&temp.path().join("visible.toml"), DIRTY);
    let hidden = write(&temp.path().join(".secret/a.toml"), DIRTY);
    let in_git = write(&temp.path().join(".git/config.toml"), DIRTY);

    formatter().arg(temp.path()).assert().success();

    assert_eq!(read(&visible), CLEAN);
    assert_eq!(read(&hidden), DIRTY, "hidden dirs are skipped by default");

    formatter()
        .arg(temp.path())
        .arg("--hidden")
        .assert()
        .success();

    assert_eq!(read(&hidden), CLEAN);
    assert_eq!(read(&in_git), DIRTY, ".git stays pruned under --hidden");
}

#[test]
fn no_ignore_reaches_gitignored_files() {
    let temp = tempdir().unwrap();

    write(&temp.path().join(".gitignore"), "ignored.toml\n");

    let ignored = write(&temp.path().join("ignored.toml"), DIRTY);
    let tracked = write(&temp.path().join("tracked.toml"), DIRTY);

    formatter().arg(temp.path()).assert().success();

    assert_eq!(read(&tracked), CLEAN);
    assert_eq!(read(&ignored), DIRTY);

    formatter()
        .arg(temp.path())
        .arg("--no-ignore")
        .assert()
        .success();

    assert_eq!(read(&ignored), CLEAN);
}

#[test]
fn ignore_path_applies_an_extra_pattern_file() {
    let temp = tempdir().unwrap();
    let skipped = write(&temp.path().join("skip.toml"), DIRTY);
    let kept = write(&temp.path().join("keep.toml"), DIRTY);
    let patterns = write(&temp.path().join("patterns"), "skip.toml\n");

    formatter()
        .arg(temp.path())
        .arg("--ignore-path")
        .arg(&patterns)
        .assert()
        .success();

    assert_eq!(read(&skipped), DIRTY);
    assert_eq!(read(&kept), CLEAN);
}

#[test]
fn a_missing_ignore_path_is_a_tool_error() {
    let temp = tempdir().unwrap();

    write(&temp.path().join("a.toml"), DIRTY);

    formatter()
        .arg(temp.path())
        .arg("--ignore-path")
        .arg(temp.path().join("nope"))
        .assert()
        .failure()
        .code(2);
}

#[test]
fn max_depth_bounds_the_walk_below_each_named_directory() {
    let temp = tempdir().unwrap();
    let shallow = write(&temp.path().join("top.toml"), DIRTY);
    let deep = write(&temp.path().join("one/two.toml"), DIRTY);

    formatter()
        .arg(temp.path())
        .arg("--max-depth")
        .arg("1")
        .assert()
        .success();

    assert_eq!(read(&shallow), CLEAN);
    assert_eq!(read(&deep), DIRTY);
}

// -------------------------------------------------------------- toml skips

#[test]
fn the_default_toml_skip_list_can_be_extended_and_cleared() {
    let temp = tempdir().unwrap();
    let clippy = write(&temp.path().join("clippy.toml"), DIRTY);
    let plain = write(&temp.path().join("plain.toml"), DIRTY);

    formatter().arg(temp.path()).assert().success();

    assert_eq!(read(&clippy), DIRTY);
    assert_eq!(read(&plain), CLEAN);

    formatter()
        .arg(temp.path())
        .arg("--no-default-toml-skips")
        .assert()
        .success();

    assert_eq!(read(&clippy), CLEAN);

    let extra = write(&temp.path().join("generated.toml"), DIRTY);

    formatter()
        .arg(temp.path())
        .arg("--skip-toml")
        .arg("generated.toml")
        .assert()
        .success();

    assert_eq!(read(&extra), DIRTY);
}

// --------------------------------------------------- bounded ancestor search

/// A `Cargo.toml` above the repository root belongs to another project; picking
/// it up would drag a whole unrelated workspace into the run.
#[test]
fn the_manifest_search_stops_at_the_repository_root() {
    let temp = tempdir().unwrap();

    write(
        &temp.path().join("Cargo.toml"),
        "[package]\nname = \"outer\"\nversion = \"0.1.0\"\n",
    );

    let inner = temp.path().join("inner");

    fs::create_dir_all(&inner).unwrap();
    if !git_repo(&inner) {
        return;
    }
    write(&inner.join("loose.toml"), DIRTY);

    formatter()
        .arg(&inner)
        .arg("-v")
        .assert()
        .success()
        .stderr(predicates::str::contains("target: loose directory"));
}

#[test]
fn a_manifest_inside_the_repository_is_still_found() {
    needs_nightly!();

    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }
    write(
        &temp.path().join("Cargo.toml"),
        "[package]\nname = \"inner\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(&temp.path().join("src/lib.rs"), "pub fn a() {}\n");

    formatter()
        .arg(temp.path().join("src"))
        .arg("-v")
        .assert()
        .success()
        .stderr(predicates::str::contains("target: cargo project"));
}

// ------------------------------------------------- git scopes and path shapes

#[test]
fn since_leaves_a_file_committed_at_or_before_the_ref_alone() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    let old = write(&temp.path().join("old.toml"), DIRTY);

    commit_all(temp.path(), "old");

    let changed = write(&temp.path().join("changed.toml"), DIRTY);

    commit_all(temp.path(), "changed");

    let untracked = write(&temp.path().join("untracked.toml"), DIRTY);

    formatter()
        .current_dir(temp.path())
        .args(["--since", "HEAD~1"])
        .assert()
        .success();

    assert_eq!(read(&old), DIRTY, "committed at the ref, so not a change");
    assert_eq!(read(&changed), CLEAN);
    assert_eq!(read(&untracked), CLEAN);

    formatter()
        .current_dir(temp.path())
        .args(["--check", "--since", "HEAD"])
        .assert()
        .success();

    assert_eq!(read(&old), DIRTY);
}

#[test]
fn a_staged_rename_is_formatted_under_its_new_name_and_a_staged_delete_is_skipped() {
    for scope in [ListedScope::Staged, ListedScope::Since] {
        let temp = tempdir().unwrap();

        if !git_repo(temp.path()) {
            return;
        }

        let bystander = write(&temp.path().join("bystander.toml"), DIRTY);

        write(&temp.path().join("before.toml"), DIRTY);
        write(&temp.path().join("doomed.toml"), DIRTY);
        commit_all(temp.path(), "base");

        git(temp.path(), &["mv", "before.toml", "after.toml"]);
        git(temp.path(), &["rm", "--quiet", "doomed.toml"]);

        let mut command = formatter();

        command.current_dir(temp.path());
        match scope {
            ListedScope::Staged => command.arg("--staged"),
            _ => command.args(["--since", "HEAD"]),
        };
        command.assert().success();

        assert_eq!(read(&temp.path().join("after.toml")), CLEAN);
        assert!(!temp.path().join("before.toml").exists());
        assert!(!temp.path().join("doomed.toml").exists());
        assert_eq!(read(&bystander), DIRTY);
    }
}

fn unusual_names() -> Vec<&'static str> {
    let mut names = vec!["with space.toml", "caf\u{e9} \u{65e5}\u{672c}.toml"];

    if cfg!(unix) {
        names.push("new\nline.toml");
    }
    names
}

#[test]
fn git_scopes_carry_spaces_non_ascii_and_newlines_in_names() {
    for scope in [ListedScope::Staged, ListedScope::Since] {
        let temp = tempdir().unwrap();

        if !git_repo(temp.path()) {
            return;
        }

        let bystander = write(&temp.path().join("bystander.toml"), DIRTY);

        commit_all(temp.path(), "base");

        let paths: Vec<PathBuf> = unusual_names()
            .into_iter()
            .map(|name| write(&temp.path().join("dir with space").join(name), DIRTY))
            .collect();

        let mut command = formatter();

        command.current_dir(temp.path());
        match scope {
            ListedScope::Staged => {
                git(temp.path(), &["add", "-A"]);
                command.arg("--staged")
            }
            _ => command.args(["--since", "HEAD"]),
        };
        command.assert().success();

        for path in &paths {
            assert_eq!(read(path), CLEAN, "{path:?}");
        }

        assert_eq!(read(&bystander), DIRTY);
    }
}

#[test]
fn a_file_list_with_nul_separators_carries_unusual_names() {
    let temp = tempdir().unwrap();

    let paths: Vec<PathBuf> = unusual_names()
        .into_iter()
        .map(|name| write(&temp.path().join(name), DIRTY))
        .collect();
    let bystander = write(&temp.path().join("bystander.toml"), DIRTY);

    let list = paths
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join("\0");

    formatter()
        .args(["--files-from", "-"])
        .write_stdin(list)
        .assert()
        .success();

    for path in &paths {
        assert_eq!(read(path), CLEAN, "{path:?}");
    }

    assert_eq!(read(&bystander), DIRTY);
}

#[test]
fn relative_file_list_entries_resolve_against_the_working_directory() {
    let temp = tempdir().unwrap();

    let one = write(&temp.path().join("sub/one.toml"), DIRTY);
    let two = write(&temp.path().join("sub/deeper/two.toml"), DIRTY);
    let spaced = write(&temp.path().join("sub/with space.toml"), DIRTY);
    let unlisted = write(&temp.path().join("sub/unlisted.toml"), DIRTY);
    let above = write(&temp.path().join("above.toml"), DIRTY);

    formatter()
        .current_dir(temp.path().join("sub"))
        .args(["--files-from", "-"])
        .write_stdin("one.toml\n./deeper/two.toml\nwith space.toml\n../above.toml\n")
        .assert()
        .success();

    assert_eq!(read(&one), CLEAN);
    assert_eq!(read(&two), CLEAN);
    assert_eq!(read(&spaced), CLEAN);
    assert_eq!(read(&above), CLEAN);
    assert_eq!(read(&unlisted), DIRTY);
}

#[test]
fn relative_file_list_entries_inside_a_repository_are_formatted_from_a_subdirectory() {
    let temp = tempdir().unwrap();

    if !git_repo(temp.path()) {
        return;
    }

    let listed = write(&temp.path().join("pkg/listed.toml"), DIRTY);
    let unlisted = write(&temp.path().join("pkg/unlisted.toml"), DIRTY);

    let list = write(&temp.path().join("list.txt"), "listed.toml\n");

    formatter()
        .current_dir(temp.path().join("pkg"))
        .arg("--files-from")
        .arg(&list)
        .assert()
        .success();

    assert_eq!(read(&listed), CLEAN);
    assert_eq!(read(&unlisted), DIRTY);
}
