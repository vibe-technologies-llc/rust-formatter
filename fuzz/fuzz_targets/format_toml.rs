#![no_main]
#![allow(dead_code)]

use libfuzzer_sys::fuzz_target;

#[path = "../../tests/support/comments.rs"]
mod comments;
#[path = "../../tests/support/directives.rs"]
mod directives;
#[path = "../../tests/support/oracle.rs"]
mod oracle;
#[path = "../../tests/support/presets.rs"]
mod presets;
#[path = "../../tests/support/spellings.rs"]
mod spellings;
#[path = "../../tests/support/styles.rs"]
mod styles;
#[path = "../../tests/support/toml_tree.rs"]
mod toml_tree;

fuzz_target!(|data: &[u8]| {
    let Some((profile, body)) = styles::select(data) else {
        return;
    };
    let Ok(source) = std::str::from_utf8(body) else {
        return;
    };

    if let Err(violation) = oracle::check(source, &profile) {
        panic!("{violation}\nunder {}\n{source}", profile.name);
    }
});
