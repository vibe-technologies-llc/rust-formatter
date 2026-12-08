#![no_main]
#![allow(dead_code)]

use libfuzzer_sys::fuzz_target;
use rust_formatter::rust_pass::Pass;

#[path = "../../tests/support/rust_comments.rs"]
mod rust_comments;
#[path = "../../tests/support/rust_pass_oracle.rs"]
mod rust_pass_oracle;

const BLANK_LINE_CHOICES: u8 = 4;

#[cfg(fuzzing)]
compile_error!(
    "proc-macro2 drops span locations under cfg(fuzzing), which blinds rust_pass; build with \
     `cargo fuzz run --no-cfg-fuzzing rust_pass` (cargo xtask fuzz --target rust-pass does)"
);

fn split(data: &[u8]) -> Option<(Pass, &str)> {
    let (&selector, body) = data.split_first()?;
    let pass = Pass {
        sort_attributes: selector & 1 != 0,
        max_blank_lines: match (selector >> 1) % BLANK_LINE_CHOICES {
            0 => None,
            bound => Some(usize::from(bound)),
        },
    };
    Some((pass, std::str::from_utf8(body).ok()?))
}

fuzz_target!(|data: &[u8]| {
    let Some((pass, source)) = split(data) else {
        return;
    };
    if let Err(broken) = rust_pass_oracle::check(source, pass) {
        panic!("{broken}\nunder {pass:?}, input was:\n{source}");
    }
});
