mod support;

use proptest::prelude::*;
use rust_formatter::rust_pass::Pass;
use support::{
    proptest_config,
    rust_generator::{arb_pass, arb_source},
    rust_pass_oracle::{Broken, canonical_tokens, check, check_with},
};

const EVERYTHING: Pass = Pass {
    sort_attributes: true,
    max_blank_lines: Some(1),
};

proptest! {
    #![proptest_config(proptest_config())]

    #[test]
    fn generated_sources_parse(source in arb_source()) {
        let text = source.render();
        let parsed = syn::parse_file(&text).map(drop);

        proc_macro2::extra::invalidate_current_thread_spans();

        if let Err(err) = parsed {
            prop_assert!(false, "generator emitted unparseable Rust: {err}\n---\n{text}\n---");
        }
    }

    #[test]
    fn the_post_pass_holds_every_oracle(source in arb_source(), pass in arb_pass()) {
        let text = source.render();

        if let Err(broken) = check(&text, pass) {
            prop_assert!(false, "{broken} under {pass:?}\ninput was:\n{text}");
        }
    }
}

#[test]
fn the_token_oracle_ignores_attribute_order_only() {
    let sorted = canonical_tokens("#[derive(Debug, Clone)]\n#[must_use]\n#[inline]\nfn f() {}\n");
    let shuffled = canonical_tokens("#[derive(Clone, Debug)]\n#[inline]\n#[must_use]\nfn f() {}\n");
    let cfg_first = canonical_tokens("#[cfg(test)]\n#[inline]\nfn f() {}\n");
    let cfg_second = canonical_tokens("#[inline]\n#[cfg(test)]\nfn f() {}\n");
    let docs = canonical_tokens("/// a\n/// b\nfn f() {}\n");
    let swapped_docs = canonical_tokens("/// b\n/// a\nfn f() {}\n");
    let condition_first = canonical_tokens("#[cfg_attr(test, inline)]\nfn f() {}\n");
    let condition_second = canonical_tokens("#[cfg_attr(inline, test)]\nfn f() {}\n");

    proc_macro2::extra::invalidate_current_thread_spans();

    assert!(sorted.is_some());
    assert_eq!(sorted, shuffled);
    assert_ne!(cfg_first, cfg_second);
    assert_ne!(docs, swapped_docs);
    assert_ne!(condition_first, condition_second);
}

#[test]
fn each_oracle_catches_its_own_breakage() {
    let skipped = "fn f() {\n    #[rustfmt::skip]\n    run(|| {\n        let a = 1;\n        go(a);\n    });\n}\n";
    let commented = "fn f() {\n    // keep\n    go();\n}\n";
    let ordered = "#[cfg(test)]\n#[inline]\nfn f() {}\n";

    let into_skip = check_with(skipped, |text| text.replace("1;\n", "1;\n\n"));
    let reworded = check_with(commented, |text| text.replace("keep", "lose"));
    let reordered = check_with(ordered, |_| {
        "#[inline]\n#[cfg(test)]\nfn f() {}\n".to_owned()
    });
    let growing = check_with(commented, |text| format!("{text}\n"));
    let edits_broken_source = check_with("fn f( {\n", |text| format!("{text}\n"));
    let breaks_source = check_with(commented, |text| text.replace("go();", "go(;"));

    assert!(
        matches!(into_skip, Err(Broken::SkipRegionsChanged { .. })),
        "{into_skip:?}"
    );
    assert!(
        matches!(reworded, Err(Broken::CommentsChanged { .. })),
        "{reworded:?}"
    );
    assert!(
        matches!(reordered, Err(Broken::TokensChanged { .. })),
        "{reordered:?}"
    );
    assert!(
        matches!(growing, Err(Broken::NotIdempotent { .. })),
        "{growing:?}"
    );
    assert!(
        matches!(edits_broken_source, Err(Broken::UnparseableTouched { .. })),
        "{edits_broken_source:?}"
    );
    assert!(
        matches!(breaks_source, Err(Broken::OutputUnparseable { .. })),
        "{breaks_source:?}"
    );
}

#[test]
fn the_skip_fixture_shapes_hold_every_oracle() {
    let sources = [
        "fn f() {\n    #[rustfmt::skip]\n    xs.iter().for_each(|x| {\n        let a = 1;\n        go(a);\n    });\n}\n",
        "fn f() {\n    #[rustfmt::skip]\n    slot = {\n        let a = 1;\n        go(a);\n        a\n    };\n}\n",
        "fn f() {\n    let x = 1;\n    let t = #[rustfmt::skip] {\n        let a = 1;\n        go(a);\n    };\n}\n",
    ];

    for source in sources {
        if let Err(broken) = check(source, EVERYTHING) {
            panic!("{broken}\ninput was:\n{source}");
        }
    }
}

#[test]
fn the_rust_goldens_hold_every_oracle() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/expected/rust");
    let passes = [
        EVERYTHING,
        Pass {
            sort_attributes: false,
            max_blank_lines: Some(2),
        },
    ];

    let mut checked = 0;
    let mut failures = Vec::new();

    for entry in walkdir::WalkDir::new(&root).sort_by_file_name() {
        let entry = entry.expect("walk the goldens");

        if entry
            .path()
            .extension()
            .is_none_or(|extension| extension != "out")
        {
            continue;
        }

        let text = std::fs::read_to_string(entry.path()).expect("read a golden");

        for pass in passes {
            if let Err(broken) = check(&text, pass) {
                failures.push(format!(
                    "{} under {pass:?}: {broken}",
                    entry.path().display()
                ));
            }
        }

        checked += 1;
    }

    assert!(checked > 0, "no goldens under {}", root.display());
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
