#![allow(dead_code, unused_imports, unused_macros)]

use std::{
    env,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

use tempfile::TempDir;

const LOOPBACK_REGISTRY: &str = "http://127.0.0.1:9/index";
const PASSED_THROUGH: [&str; 2] = ["PATH", "TMPDIR"];

struct Sandbox {
    root: TempDir,
    rustup_home: Option<PathBuf>,
}

fn sandbox() -> &'static Sandbox {
    static SANDBOX: OnceLock<Sandbox> = OnceLock::new();

    SANDBOX.get_or_init(|| {
        let root = tempfile::tempdir().expect("sandbox directory");

        for name in ["home", "config", "cache", "data", "state", "cargo", "work"] {
            fs::create_dir_all(root.path().join(name)).expect("sandbox subdirectory");
        }

        let rustup_home = env::var_os("RUSTUP_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".rustup")));

        Sandbox { root, rustup_home }
    })
}

pub fn home() -> PathBuf {
    sandbox().root.path().join("home")
}

pub fn work_dir() -> PathBuf {
    sandbox().root.path().join("work")
}

pub fn cargo_home() -> PathBuf {
    sandbox().root.path().join("cargo")
}

pub fn cache_dir() -> PathBuf {
    sandbox().root.path().join("cache").join("rust-formatter")
}

pub fn registry_cache_dir() -> PathBuf {
    sandbox().root.path().join("cache").join("registry")
}

pub fn isolate(command: &mut Command) -> &mut Command {
    let root = sandbox().root.path();

    command.env_clear();

    for name in PASSED_THROUGH {
        if let Some(value) = env::var_os(name) {
            command.env(name, value);
        }
    }

    if let Some(rustup_home) = &sandbox().rustup_home {
        command.env("RUSTUP_HOME", rustup_home);
    }

    command
        .env("HOME", root.join("home"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_CACHE_HOME", root.join("cache"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_STATE_HOME", root.join("state"))
        .env("CARGO_HOME", root.join("cargo"))
        .env("RUST_FORMATTER_CACHE_DIR", cache_dir())
        .env("RUST_FORMATTER_REGISTRY_CACHE_DIR", registry_cache_dir())
        .env("RUST_FORMATTER_CRATES_IO_URL", LOOPBACK_REGISTRY)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
}

pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);

    isolate(&mut command);
    command
}

pub fn binary(name: &str) -> Command {
    let mut command = command(assert_cmd::cargo::cargo_bin(name));

    command.current_dir(work_dir());
    command
}

pub fn formatter() -> assert_cmd::Command {
    assert_cmd::Command::from_std(binary("rust-formatter"))
}

pub fn subcommand_binary() -> assert_cmd::Command {
    assert_cmd::Command::from_std(binary("cargo-rust-formatter"))
}

pub fn git() -> Command {
    command("git")
}

pub fn quiet_git() -> Command {
    let mut git = git();

    git.args([
        "-c",
        "commit.gpgsign=false",
        "-c",
        "core.hooksPath=/dev/null",
    ]);
    git
}

pub fn isolated_dir(name: &str) -> PathBuf {
    sandbox().root.path().join(name)
}
