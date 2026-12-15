#[path = "support/isolation.rs"]
mod isolation;
#[path = "support/toolchain.rs"]
mod toolchain;

use std::{env, fs, path::Path, process};

use assert_cmd::Command;
use tempfile::TempDir;

/// The marker the installed hook carries. It is a compatibility promise, so the
/// test names it literally rather than reading it back off the source.
const MARKER: &str = "# rust-formatter-hook:";
const BACKUP: &str = "pre-commit.rust-formatter.bak";
const LEGACY_NOTE: &str = "# Written by `rust-formatter hook install`; remove it with\n\
                           # `rust-formatter hook uninstall`. Editing this file is fine, but the\n\
                           # line above is how it is recognised and upgraded -- keep it.\n";
const FOREIGN: &str = "#!/bin/sh\nexec cargo fmt --check\n";

/// A repository with no template hooks, no user configuration and no identity
/// but its own.
struct Repo {
    dir: TempDir,
}

impl Repo {
    /// `None` when git is unavailable, which is a skip rather than a failure.
    fn new() -> Option<Self> {
        let dir = tempfile::tempdir().unwrap();
        let repo = Self { dir };
        // An empty template, so the stock `*.sample` hooks are absent and a
        // user's `init.templateDir` cannot install one of their own.
        repo.git(&["init", "--quiet", "--template=", "."])?;
        repo.git(&["config", "user.email", "test@example.invalid"])?;
        repo.git(&["config", "user.name", "Test"])?;
        repo.git(&["config", "commit.gpgsign", "false"])?;
        Some(repo)
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    /// `None` when git could not be run at all, or reported a failure.
    fn git(&self, args: &[&str]) -> Option<String> {
        let output = git_command(self.path(), args).output().ok()?;
        output.status.success().then(|| stdout(&output))
    }

    fn formatter(&self) -> Command {
        formatter_in(self.path())
    }

    fn hook(&self) -> std::path::PathBuf {
        self.path().join(".git/hooks/pre-commit")
    }

    /// `git init --template=` leaves no `hooks` directory at all, so a test
    /// that plants a hook has to make one -- exactly as `install` does.
    fn plant(&self, body: &str) {
        let hook = self.hook();

        fs::create_dir_all(hook.parent().unwrap()).unwrap();
        fs::write(hook, body).unwrap();
    }
}

fn git_command(cwd: &Path, args: &[&str]) -> process::Command {
    let mut command = isolation::git();

    command.current_dir(cwd).args(args);
    command
}

fn formatter_in(cwd: &Path) -> Command {
    let mut cmd = isolation::formatter();

    cmd.current_dir(cwd);
    cmd
}

fn stdout(output: &process::Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Every test opens with this: without git there is nothing to install into.
macro_rules! repo {
    () => {
        match Repo::new() {
            Some(repo) => repo,
            None => {
                toolchain::skip("git is unavailable");
                return;
            }
        }
    };
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    fs::metadata(path).unwrap().permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_path: &Path) -> bool {
    true
}

#[test]
fn install_writes_an_executable_hook() {
    let repo = repo!();

    repo.formatter()
        .args(["hook", "install"])
        .assert()
        .success();

    let hook = repo.hook();
    let body = fs::read_to_string(&hook).unwrap();

    assert!(body.contains(MARKER), "{body}");
    assert!(body.contains("mode=restage"), "{body}");
    assert!(body.contains("--staged --restage"), "{body}");
    assert!(body.starts_with("#!/bin/sh\n"), "{body}");
    assert!(is_executable(&hook), "the hook has to be executable");
}

#[test]
fn install_check_writes_the_other_mode() {
    let repo = repo!();

    repo.formatter()
        .args(["hook", "install", "--check"])
        .assert()
        .success();

    let body = fs::read_to_string(repo.hook()).unwrap();

    assert!(body.contains("mode=check"), "{body}");
    assert!(body.contains("--staged --check"), "{body}");
}

/// Re-installing has to be an upgrade, not a refusal: that is what makes the
/// marker a compatibility promise rather than decoration.
#[test]
fn installing_twice_leaves_the_same_bytes() {
    let repo = repo!();

    repo.formatter()
        .args(["hook", "install"])
        .assert()
        .success();

    let first = fs::read(repo.hook()).unwrap();

    let assert = repo
        .formatter()
        .args(["hook", "install"])
        .assert()
        .success();
    let said = String::from_utf8_lossy(&assert.get_output().stdout).into_owned();

    assert!(said.contains("already installed"), "{said}");
    assert_eq!(fs::read(repo.hook()).unwrap(), first);
}

#[test]
fn an_older_hook_is_upgraded_in_place() {
    let repo = repo!();

    repo.formatter()
        .args(["hook", "install"])
        .assert()
        .success();

    let current = fs::read_to_string(repo.hook()).unwrap();
    let note_start = current.find("# Written by").unwrap();
    let note_end = current.find("set -eu").unwrap();
    let mut stale = current.clone();

    stale.replace_range(note_start..note_end, LEGACY_NOTE);

    let stale = stale.replace("version=2", "version=1");

    fs::write(repo.hook(), &stale).unwrap();

    let assert = repo
        .formatter()
        .args(["hook", "install"])
        .assert()
        .success();
    let said = String::from_utf8_lossy(&assert.get_output().stdout).into_owned();

    assert!(said.contains("upgraded"), "{said}");
    assert_eq!(fs::read_to_string(repo.hook()).unwrap(), current);
}

/// Somebody else's hook is their only copy of it.
#[test]
fn a_foreign_hook_is_not_clobbered() {
    let repo = repo!();

    repo.plant(FOREIGN);

    let assert = repo
        .formatter()
        .args(["hook", "install"])
        .assert()
        .failure()
        .code(2);
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr).into_owned();

    assert!(stderr.starts_with("error: "), "{stderr}");
    assert!(stderr.contains("--staged --restage"), "{stderr}");
    assert!(stderr.contains("--force"), "{stderr}");
    assert_eq!(fs::read_to_string(repo.hook()).unwrap(), FOREIGN);
}

#[test]
fn force_saves_the_foreign_hook_but_never_a_backup() {
    let repo = repo!();

    repo.plant(FOREIGN);

    repo.formatter()
        .args(["hook", "install", "--force"])
        .assert()
        .success();

    let backup = repo.path().join(".git/hooks").join(BACKUP);

    assert_eq!(fs::read_to_string(&backup).unwrap(), FOREIGN);
    assert!(fs::read_to_string(repo.hook()).unwrap().contains(MARKER));

    // A second forced install over another foreign hook would destroy the only
    // copy of the first one.
    repo.plant("#!/bin/sh\nexit 0\n");

    let assert = repo
        .formatter()
        .args(["hook", "install", "--force"])
        .assert()
        .failure()
        .code(2);
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr).into_owned();

    assert!(stderr.contains(BACKUP), "{stderr}");
    assert_eq!(fs::read_to_string(&backup).unwrap(), FOREIGN);
}

#[test]
fn uninstall_removes_only_our_hook() {
    let repo = repo!();

    repo.formatter()
        .args(["hook", "uninstall"])
        .assert()
        .success();

    repo.plant(FOREIGN);
    repo.formatter()
        .args(["hook", "uninstall"])
        .assert()
        .failure()
        .code(2);

    assert_eq!(fs::read_to_string(repo.hook()).unwrap(), FOREIGN);

    fs::remove_file(repo.hook()).unwrap();
    repo.formatter()
        .args(["hook", "install"])
        .assert()
        .success();
    repo.formatter()
        .args(["hook", "uninstall"])
        .assert()
        .success();

    assert!(!repo.hook().exists());
}

#[test]
fn uninstall_puts_back_what_force_moved_aside() {
    let repo = repo!();

    repo.plant(FOREIGN);
    repo.formatter()
        .args(["hook", "install", "--force"])
        .assert()
        .success();
    repo.formatter()
        .args(["hook", "uninstall"])
        .assert()
        .success();

    assert_eq!(fs::read_to_string(repo.hook()).unwrap(), FOREIGN);
    assert!(!repo.path().join(".git/hooks").join(BACKUP).exists());
}

/// `1` is "the state you asked about is not the one you want", so
/// `hook status >/dev/null || hook install` is a one-liner.
#[test]
fn status_reports_each_state() {
    let repo = repo!();

    let assert = repo
        .formatter()
        .args(["hook", "status"])
        .assert()
        .failure()
        .code(1);
    let said = String::from_utf8_lossy(&assert.get_output().stdout).into_owned();

    assert!(said.contains("hooks-dir:"), "{said}");
    assert!(said.contains("absent"), "{said}");

    repo.formatter()
        .args(["hook", "install"])
        .assert()
        .success();

    let assert = repo.formatter().args(["hook", "status"]).assert().success();
    let said = String::from_utf8_lossy(&assert.get_output().stdout).into_owned();

    assert!(said.contains("mode restage"), "{said}");

    repo.plant(FOREIGN);

    let assert = repo
        .formatter()
        .args(["hook", "status"])
        .assert()
        .failure()
        .code(1);
    let said = String::from_utf8_lossy(&assert.get_output().stdout).into_owned();

    assert!(said.contains("not installed by rust-formatter"), "{said}");
}

#[test]
fn the_hooks_directory_honours_core_hookspath() {
    let repo = repo!();

    repo.git(&["config", "core.hooksPath", "myhooks"]).unwrap();

    repo.formatter()
        .args(["hook", "install"])
        .assert()
        .success();

    let hook = repo.path().join("myhooks/pre-commit");

    assert!(hook.is_file(), "install has to create the directory too");
    assert!(fs::read_to_string(&hook).unwrap().contains(MARKER));
    assert!(!repo.hook().exists());
}

/// `rev-parse --git-path` answers relative to the directory git ran in, so a
/// run from a subdirectory is the regression test for resolving it against the
/// wrong base.
#[test]
fn a_subdirectory_resolves_the_same_hooks_directory() {
    let repo = repo!();
    let nested = repo.path().join("src/deep");

    fs::create_dir_all(&nested).unwrap();

    formatter_in(&nested)
        .args(["hook", "install"])
        .assert()
        .success();

    assert!(fs::read_to_string(repo.hook()).unwrap().contains(MARKER));

    let assert = formatter_in(&nested)
        .args(["hook", "status"])
        .assert()
        .success();
    let said = String::from_utf8_lossy(&assert.get_output().stdout).into_owned();

    assert!(!said.contains("src/deep"), "{said}");
}

/// A linked worktree has a git directory of its own, but hooks live in the
/// common one -- which is why `--git-path` is the right question to ask.
#[test]
fn a_linked_worktree_shares_the_hooks_directory() {
    let repo = repo!();

    fs::write(repo.path().join("a.toml"), "a = 1\n").unwrap();

    if repo.git(&["add", "a.toml"]).is_none() || repo.git(&["commit", "-qm", "one"]).is_none() {
        toolchain::skip("git could not make a commit");
        return;
    }

    let tree = repo.path().join("linked");

    if repo
        .git(&["worktree", "add", "--quiet", "linked"])
        .is_none()
    {
        toolchain::skip("git worktree is unavailable");
        return;
    }

    formatter_in(&tree)
        .args(["hook", "install"])
        .assert()
        .success();

    assert!(
        fs::read_to_string(repo.hook()).unwrap().contains(MARKER),
        "a worktree's hooks are the repository's hooks"
    );
    assert!(!tree.join(".git/hooks/pre-commit").exists());
}

#[test]
fn outside_a_repository_it_says_so() {
    let _repo = repo!();
    let outside = tempfile::tempdir().unwrap();

    let assert = formatter_in(outside.path())
        .args(["hook", "status"])
        .assert()
        .failure()
        .code(2);
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr).into_owned();

    assert!(stderr.starts_with("error: "), "{stderr}");
}

/// The whole point, end to end: the hook is what git runs, and the commit
/// carries formatted bytes. TOML only, so no rustfmt is needed -- and
/// `rust-formatter` is deliberately *not* on the hook's PATH, so this also
/// proves the recorded fallback path works.
fn link_from_path(name: &str, dir: &Path) {
    let found = env::split_paths(&env::var_os("PATH").unwrap())
        .map(|directory| directory.join(name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| panic!("{name} is not on PATH"));

    #[cfg(unix)]
    std::os::unix::fs::symlink(&found, dir.join(name)).unwrap();
    #[cfg(not(unix))]
    fs::copy(&found, dir.join(name)).unwrap();
}

#[test]
fn the_installed_hook_formats_the_commit() {
    let repo = repo!();

    repo.formatter()
        .args(["hook", "install"])
        .assert()
        .success();

    fs::write(repo.path().join("a.toml"), "foo={path=\"x\"}\n").unwrap();

    if repo.git(&["add", "a.toml"]).is_none() {
        toolchain::skip("git could not stage");
        return;
    }

    let bin = tempfile::tempdir().unwrap();

    link_from_path("git", bin.path());

    let output = git_command(repo.path(), &["commit", "-qm", "formatted"])
        .env("PATH", bin.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "the commit failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let committed = repo.git(&["show", "HEAD:a.toml"]).unwrap();

    assert_eq!(committed, "foo.path = \"x\"\n");
    assert_eq!(
        fs::read_to_string(repo.path().join("a.toml")).unwrap(),
        "foo.path = \"x\"\n"
    );
}

#[test]
fn the_checking_hook_aborts_the_commit() {
    let repo = repo!();

    repo.formatter()
        .args(["hook", "install", "--check"])
        .assert()
        .success();

    let unformatted = "foo={path=\"x\"}\n";

    fs::write(repo.path().join("a.toml"), unformatted).unwrap();

    if repo.git(&["add", "a.toml"]).is_none() {
        toolchain::skip("git could not stage");
        return;
    }

    let bin = tempfile::tempdir().unwrap();

    link_from_path("git", bin.path());

    let output = git_command(repo.path(), &["commit", "-qm", "refused"])
        .env("PATH", bin.path())
        .output()
        .unwrap();

    assert!(
        !output.status.success(),
        "the commit should have been refused"
    );

    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(stderr.contains("--staged --restage"), "{stderr}");
    assert_eq!(
        fs::read_to_string(repo.path().join("a.toml")).unwrap(),
        unformatted,
        "a checking hook must not rewrite anything"
    );
}

const EDITED_LINE: &str = "echo reviewed by hand\n";

fn plant_edited(repo: &Repo, check: bool) -> String {
    let mut install = repo.formatter();

    install.args(["hook", "install"]);

    if check {
        install.arg("--check");
    }

    install.assert().success();

    let mut edited = fs::read_to_string(repo.hook()).unwrap();

    edited.push_str(EDITED_LINE);
    fs::write(repo.hook(), &edited).unwrap();
    edited
}

#[test]
fn install_refuses_an_edited_hook() {
    let repo = repo!();
    let edited = plant_edited(&repo, false);

    let assert = repo
        .formatter()
        .args(["hook", "install"])
        .assert()
        .failure()
        .code(2);
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr).into_owned();

    assert!(stderr.contains("edited"), "{stderr}");
    assert!(stderr.contains("--force"), "{stderr}");
    assert_eq!(fs::read_to_string(repo.hook()).unwrap(), edited);
    assert!(!repo.path().join(".git/hooks").join(BACKUP).exists());
}

#[test]
fn install_refuses_an_edited_hook_in_another_mode_too() {
    let repo = repo!();
    let edited = plant_edited(&repo, true);

    repo.formatter()
        .args(["hook", "install"])
        .assert()
        .failure()
        .code(2);

    assert_eq!(fs::read_to_string(repo.hook()).unwrap(), edited);
}

#[test]
fn force_saves_an_edited_hook_before_replacing_it() {
    let repo = repo!();
    let edited = plant_edited(&repo, false);

    repo.formatter()
        .args(["hook", "install", "--force"])
        .assert()
        .success();

    let backup = repo.path().join(".git/hooks").join(BACKUP);
    let replaced = fs::read_to_string(repo.hook()).unwrap();

    assert_eq!(fs::read_to_string(&backup).unwrap(), edited);
    assert!(!replaced.contains(EDITED_LINE), "{replaced}");
    assert!(replaced.contains(MARKER), "{replaced}");

    repo.formatter()
        .args(["hook", "uninstall"])
        .assert()
        .success();

    assert_eq!(fs::read_to_string(repo.hook()).unwrap(), edited);
}

#[test]
fn uninstall_leaves_an_edited_hook_alone() {
    let repo = repo!();
    let edited = plant_edited(&repo, false);

    let assert = repo
        .formatter()
        .args(["hook", "uninstall"])
        .assert()
        .failure()
        .code(2);
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr).into_owned();

    assert!(stderr.contains("edited"), "{stderr}");
    assert_eq!(fs::read_to_string(repo.hook()).unwrap(), edited);
}

#[test]
fn status_reports_an_edited_hook() {
    let repo = repo!();

    plant_edited(&repo, false);

    let assert = repo
        .formatter()
        .args(["hook", "status"])
        .assert()
        .failure()
        .code(1);
    let said = String::from_utf8_lossy(&assert.get_output().stdout).into_owned();

    assert!(said.contains("edited"), "{said}");
}

#[test]
fn a_hook_installed_from_another_binary_path_is_still_ours() {
    let repo = repo!();

    repo.formatter()
        .args(["hook", "install"])
        .assert()
        .success();

    let moved = fs::read_to_string(repo.hook()).unwrap().replace(
        &std::env::current_exe().unwrap().display().to_string(),
        "/x",
    );

    fs::write(repo.hook(), &moved).unwrap();

    let assert = repo.formatter().args(["hook", "status"]).assert();
    let said = String::from_utf8_lossy(&assert.get_output().stdout).into_owned();

    assert!(said.contains("installed by rust-formatter"), "{said}");
    assert!(!said.contains("edited"), "{said}");
}

#[test]
fn a_hooks_directory_outside_the_repository_is_announced() {
    let repo = repo!();
    let shared = tempfile::tempdir().unwrap();

    repo.git(&[
        "config",
        "core.hooksPath",
        &shared.path().display().to_string(),
    ])
    .unwrap();

    let assert = repo
        .formatter()
        .args(["hook", "install"])
        .assert()
        .success();
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr).into_owned();

    assert!(stderr.starts_with("note: "), "{stderr}");
    assert!(
        stderr.contains(&shared.path().display().to_string()),
        "{stderr}"
    );
    assert!(stderr.contains("shared by other repositories"), "{stderr}");
    assert!(shared.path().join("pre-commit").is_file());
}

#[test]
fn a_hooks_directory_inside_the_work_tree_is_announced_without_calling_it_shared() {
    let repo = repo!();

    repo.git(&["config", "core.hooksPath", "myhooks"]).unwrap();

    let assert = repo
        .formatter()
        .args(["hook", "install"])
        .assert()
        .success();
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr).into_owned();

    assert!(stderr.starts_with("note: "), "{stderr}");
    assert!(stderr.contains("myhooks"), "{stderr}");
    assert!(!stderr.contains("shared"), "{stderr}");
}

#[test]
fn the_default_hooks_directory_is_not_announced() {
    let repo = repo!();

    repo.formatter()
        .args(["hook", "install"])
        .assert()
        .success()
        .stderr("");
}
