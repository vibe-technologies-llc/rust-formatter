#![allow(dead_code, unused_imports, unused_macros)]

use std::{env, process::Command, sync::OnceLock};

pub const REQUIRE_ENV: &str = "RUST_FORMATTER_REQUIRE_TOOLCHAINS";

pub fn required() -> bool {
    env::var_os(REQUIRE_ENV).is_some_and(|value| value == "1" || value == "true")
}

pub fn skip(reason: &str) {
    assert!(
        !required(),
        "{REQUIRE_ENV} is set, so a test may not skip: {reason}"
    );

    eprintln!("SKIP: {reason}");
}

pub fn toolchain_available(toolchain: &str) -> bool {
    Command::new("rustup")
        .args(["which", "rustfmt", "--toolchain", toolchain])
        .output()
        .is_ok_and(|out| out.status.success())
}

fn resolve(toolchain: &str) -> bool {
    let available = toolchain_available(toolchain);

    assert!(
        available || !required(),
        "{REQUIRE_ENV} is set but rustup has no {toolchain} rustfmt"
    );
    available
}

pub fn nightly_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| resolve("nightly"))
}

pub fn stable_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| resolve("stable"))
}

macro_rules! needs_nightly {
    () => {
        if !nightly_available() {
            eprintln!("SKIP: no nightly rustfmt");
            return;
        }
    };
}

macro_rules! needs_stable {
    () => {
        if !stable_available() {
            eprintln!("SKIP: no stable rustfmt");
            return;
        }
    };
}

pub(crate) use needs_nightly;
pub(crate) use needs_stable;
