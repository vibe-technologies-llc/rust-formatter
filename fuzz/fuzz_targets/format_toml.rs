#![no_main]
#![allow(dead_code)]

use libfuzzer_sys::fuzz_target;
use toml_edit::DocumentMut;

#[path = "../../tests/support/comments.rs"]
mod comments;
#[path = "../../tests/support/directives.rs"]
mod directives;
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
    let Ok(parsed) = source.parse::<DocumentMut>() else {
        return;
    };
    let baseline = parsed.to_string();

    let once = rust_formatter::format_toml(&baseline, &profile.style)
        .expect("a document that parses has to format");

    let after = once
        .parse::<DocumentMut>()
        .expect("the output of a successful format has to parse");

    assert_eq!(
        profile.normalize(&toml_tree::tree_of(&parsed)),
        profile.normalize(&toml_tree::tree_of(&after)),
        "value tree changed under {}\n{baseline}",
        profile.name
    );

    assert_eq!(
        profile.spelling_view(&spellings::spellings(&parsed)),
        profile.spelling_view(&spellings::spellings(&after)),
        "value spelling changed under {}\n{baseline}",
        profile.name
    );

    assert_eq!(
        profile.comment_view(&baseline),
        profile.comment_view(&once),
        "comments changed under {}\n{baseline}",
        profile.name
    );

    if profile.style.directives {
        assert!(
            directives::regions_survive(&baseline, &once),
            "directive region changed under {}\n{baseline}",
            profile.name
        );
    }

    let twice = rust_formatter::format_toml(&once, &profile.style)
        .expect("the output of a successful format has to format");
    assert_eq!(
        once, twice,
        "not idempotent under {}\n{baseline}",
        profile.name
    );
});
