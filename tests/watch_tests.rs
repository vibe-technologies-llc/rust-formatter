//! `--watch`, through the real binary and a real filesystem watcher.
//!
//! Almost everything about watch mode -- which directories it watches, which
//! events wake it, how the loop settles -- is asserted as unit tests in
//! `src/watch.rs`, where there is no watcher and no timing to be flaky about.
//! What is left here are the two things those cannot prove: that a watcher can
//! actually be installed and delivers a save, and that a watch which can never
//! start says so and exits.

#[path = "support/isolation.rs"]
mod isolation;
#[path = "support/toolchain.rs"]
mod toolchain;

use std::{
    fs,
    path::{Path, PathBuf},
    process, thread,
    time::{Duration, Instant},
};

use tempfile::{TempDir, tempdir};

/// Long enough that a loaded machine is not mistaken for a broken watcher.
const DEADLINE: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(25);

/// Whether this machine can start a filesystem watcher at all.
///
/// Skipping rather than failing, for the same reason the suites gate on a
/// rustfmt: an exhausted inotify limit, or a sandbox without inotify, says
/// nothing about the code under test.
fn watcher_available() -> bool {
    static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AVAILABLE.get_or_init(rust_formatter::watch::available)
}

macro_rules! needs_watcher {
    () => {
        if !watcher_available() {
            toolchain::skip("no filesystem watcher is available");
            return;
        }
    };
}

struct Watcher {
    child: process::Child,
    log: PathBuf,
    _logs: TempDir,
}

impl Watcher {
    fn stderr(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }

    fn reports(&self, fragment: &str, times: usize) -> bool {
        self.stderr().matches(fragment).count() >= times
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn spawn(dir: &Path, cache: &Path, extra: &[&str]) -> Watcher {
    let logs = tempdir().unwrap();
    let log = logs.path().join("stderr.log");

    let child = isolation::binary("rust-formatter")
        .args(["--watch", "--toml-only"])
        .args(extra)
        .arg(dir)
        .env("RUST_FORMATTER_CACHE_DIR", cache)
        .stdin(process::Stdio::null())
        .stdout(process::Stdio::null())
        .stderr(fs::File::create(&log).unwrap())
        .spawn()
        .expect("spawn the watcher");

    Watcher {
        child,
        log,
        _logs: logs,
    }
}

fn becomes(path: &PathBuf, expected: &str) -> bool {
    let deadline = Instant::now() + DEADLINE;

    while Instant::now() < deadline {
        if fs::read_to_string(path).is_ok_and(|body| body == expected) {
            return true;
        }

        thread::sleep(POLL);
    }
    false
}

fn eventually(mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + DEADLINE;

    while Instant::now() < deadline {
        if condition() {
            return true;
        }

        thread::sleep(POLL);
    }
    false
}

#[test]
fn a_save_is_reformatted() {
    needs_watcher!();

    let dir = tempdir().unwrap();
    let cache = tempdir().unwrap();

    let existing = dir.path().join("before.toml");

    fs::write(&existing, "a={b=\"c\"}\n").unwrap();

    let watcher = spawn(dir.path(), cache.path(), &["-q"]);

    assert!(
        becomes(&existing, "a.b = \"c\"\n"),
        "the first pass did not format an existing file:\n{}",
        watcher.stderr()
    );

    let saved = dir.path().join("after.toml");

    fs::write(&saved, "d={e=\"f\"}\n").unwrap();

    assert!(
        becomes(&saved, "d.e = \"f\"\n"),
        "a file written while watching was not formatted:\n{}",
        watcher.stderr()
    );
}

#[test]
fn an_excluded_save_is_left_alone() {
    needs_watcher!();

    let dir = tempdir().unwrap();
    let cache = tempdir().unwrap();

    let watched = dir.path().join("watched.toml");
    let generated = dir.path().join("gen/x.toml");

    fs::write(&watched, "a={b=\"c\"}\n").unwrap();
    fs::create_dir_all(generated.parent().unwrap()).unwrap();

    let running = spawn(dir.path(), cache.path(), &["--exclude", "gen/**"]);

    assert!(
        eventually(|| running.reports("Formatted ", 1)),
        "the first pass did not finish:\n{}",
        running.stderr()
    );

    let untouched = "g={h=\"i\"}\n";

    fs::write(&generated, untouched).unwrap();
    fs::write(&watched, "j={k=\"l\"}\n").unwrap();

    assert!(
        eventually(|| running.reports("Formatted ", 2)),
        "the later save was not formatted:\n{}",
        running.stderr()
    );
    assert_eq!(
        fs::read_to_string(&watched).unwrap(),
        "j.k = \"l\"\n",
        "the later save ran"
    );
    assert_eq!(
        fs::read_to_string(&generated).unwrap(),
        untouched,
        "an excluded file must not be rewritten:\n{}",
        running.stderr()
    );
    assert!(
        !running.stderr().contains("gen/x.toml"),
        "an excluded file must not be reported:\n{}",
        running.stderr()
    );
}

/// A watch that could never start reports it and exits, rather than sitting
/// there watching nothing. This one terminates, so a blocking assert is safe.
#[test]
fn a_missing_path_exits_two() {
    let dir = tempdir().unwrap();
    let missing = dir.path().join("nowhere");

    let assert = isolation::formatter()
        .arg("--watch")
        .arg(&missing)
        .assert()
        .failure()
        .code(2);
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr).into_owned();

    assert!(stderr.contains("does not exist"), "{stderr}");
    assert!(
        assert.get_output().stdout.is_empty(),
        "stdout is the product stream and must stay empty"
    );
}
