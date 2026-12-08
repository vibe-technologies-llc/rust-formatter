#[path = "support/isolation.rs"]
mod isolation;
#[path = "support/toolchain.rs"]
mod toolchain;

use std::{fs, path::Path};

use assert_cmd::Command;
use tempfile::{TempDir, tempdir};
use toolchain::{needs_nightly, needs_stable, nightly_available, stable_available};

const NARROW_SOURCE: &str =
    "pub fn combine(first: u32, second: u32, third: u32) -> u32 { first + second + third }\n";

const NARROW_EXPECTED: &str = "pub fn combine(
    first: u32,
    second: u32,
    third: u32,
) -> u32 {
    first + second + third
}
";

const ASYNC_SOURCE: &str = "pub async fn fetch()->u32{let value=async{1}.await;value}\n";

const ASYNC_EXPECTED: &str = "pub async fn fetch() -> u32 {
    let value = async { 1 }.await;
    value
}
";

struct Project {
    root: TempDir,
    store: TempDir,
    toolchain: &'static str,
}

impl Project {
    fn new(toolchain: &'static str) -> Self {
        Self {
            root: tempdir().unwrap(),
            store: tempdir().unwrap(),
            toolchain,
        }
    }

    fn path(&self, relative: &str) -> std::path::PathBuf {
        self.root.path().join(relative)
    }

    fn write(&self, relative: &str, contents: &str) {
        let path = self.path(relative);

        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn formatter(&self, cwd: &Path, store: &Path) -> Command {
        let mut cmd = isolation::formatter();

        cmd.current_dir(cwd)
            .env("RUST_FORMATTER_CACHE_DIR", store)
            .args(["--toolchain", self.toolchain]);
        cmd
    }

    fn assert_runs_agree(
        &self,
        cwd: &Path,
        target: &str,
        file: &str,
        source: &str,
        expected: &str,
    ) {
        let target = self.path(target);
        let file = self.path(file);
        let fresh = tempdir().unwrap();

        self.formatter(cwd, self.store.path())
            .arg("--rust-only")
            .arg(&target)
            .assert()
            .success()
            .code(0);

        assert_eq!(fs::read_to_string(&file).unwrap(), expected);

        self.formatter(cwd, fresh.path())
            .args(["--check", "--rust-only"])
            .arg(&target)
            .assert()
            .success()
            .code(0);
        self.formatter(cwd, self.store.path())
            .args(["--check", "--rust-only"])
            .arg(&target)
            .assert()
            .success()
            .code(0);

        let previewed = self
            .formatter(cwd, fresh.path())
            .args(["--emit", "stdout"])
            .arg(&file)
            .assert()
            .success()
            .code(0)
            .get_output()
            .stdout
            .clone();

        assert_eq!(String::from_utf8(previewed).unwrap(), expected);

        let piped = self
            .formatter(cwd, fresh.path())
            .args(["--stdin", "--stdin-filepath"])
            .arg(&file)
            .write_stdin(source)
            .assert()
            .success()
            .code(0)
            .get_output()
            .stdout
            .clone();

        assert_eq!(String::from_utf8(piped).unwrap(), expected);
    }
}

fn narrow_project(toolchain: &'static str) -> Project {
    let project = Project::new(toolchain);

    project.write(
        "proj/Cargo.toml",
        "[package]\nname = \"narrow\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    project.write("proj/rustfmt.toml", "max_width = 40\n");
    project.write("proj/src/lib.rs", NARROW_SOURCE);
    project
}

fn edition_project() -> Project {
    let project = Project::new("nightly");

    project.write("proj/rustfmt.toml", "edition = \"2021\"\n");
    project.write("proj/lib.rs", ASYNC_SOURCE);
    project
}

#[test]
fn a_nested_rustfmt_toml_holds_on_every_pass_from_a_cwd_with_another_config() {
    needs_nightly!();

    let project = narrow_project("nightly");

    project.write("elsewhere/rustfmt.toml", "max_width = 120\n");
    project.assert_runs_agree(
        &project.path("elsewhere"),
        "proj",
        "proj/src/lib.rs",
        NARROW_SOURCE,
        NARROW_EXPECTED,
    );
}

#[test]
fn a_nested_rustfmt_toml_holds_on_every_pass_from_a_cwd_without_a_config() {
    needs_nightly!();

    let project = narrow_project("nightly");
    let elsewhere = tempdir().unwrap();

    project.assert_runs_agree(
        elsewhere.path(),
        "proj",
        "proj/src/lib.rs",
        NARROW_SOURCE,
        NARROW_EXPECTED,
    );
}

#[test]
fn a_nested_rustfmt_toml_holds_on_every_pass_under_stable_rustfmt() {
    needs_stable!();

    let project = narrow_project("stable");

    project.write("elsewhere/rustfmt.toml", "max_width = 120\n");
    project.assert_runs_agree(
        &project.path("elsewhere"),
        "proj",
        "proj/src/lib.rs",
        NARROW_SOURCE,
        NARROW_EXPECTED,
    );
}

#[test]
fn an_edition_named_only_in_rustfmt_toml_reaches_every_pass() {
    needs_nightly!();

    let project = edition_project();
    let elsewhere = tempdir().unwrap();

    project.assert_runs_agree(
        elsewhere.path(),
        "proj",
        "proj/lib.rs",
        ASYNC_SOURCE,
        ASYNC_EXPECTED,
    );
}

#[cfg(unix)]
fn rustfmt_refusing_stdin(dir: &Path) -> Option<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;

    let found = std::process::Command::new("rustup")
        .args(["which", "rustfmt", "--toolchain", "nightly"])
        .output()
        .ok()
        .filter(|out| out.status.success())?;
    let real = String::from_utf8(found.stdout).unwrap();
    let shim = dir.join("rustfmt");

    fs::write(
        &shim,
        format!(
            "#!/bin/sh\n\
             for arg in \"$@\"; do case \"$arg\" in *.rs) exec '{real}' \"$@\";; esac; done\n\
             case \"$*\" in *'--emit stdout'*) echo 'error: refusing stdin' >&2; exit 1;; esac\n\
             exec '{real}' \"$@\"\n",
            real = real.trim(),
        ),
    )
    .unwrap();
    fs::set_permissions(&shim, fs::Permissions::from_mode(0o755)).unwrap();
    Some(shim)
}

#[cfg(unix)]
#[test]
fn a_failing_later_pass_keeps_the_first_pass_result() {
    needs_nightly!();

    let project = narrow_project("auto");
    let bin = tempdir().unwrap();
    let Some(shim) = rustfmt_refusing_stdin(bin.path()) else {
        return;
    };

    project
        .formatter(project.root.path(), project.store.path())
        .env("RUSTFMT", &shim)
        .arg("--rust-only")
        .arg(project.path("proj"))
        .assert()
        .failure()
        .code(2)
        .stderr(predicates::str::contains("refusing stdin"));

    assert_eq!(
        fs::read_to_string(project.path("proj/src/lib.rs")).unwrap(),
        NARROW_EXPECTED
    );
}
