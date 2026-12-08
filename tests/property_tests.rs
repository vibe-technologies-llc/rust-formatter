mod support;

use proptest::prelude::*;
use rust_formatter::{format_toml, settings};
use support::{
    Profile, arb_style,
    generator::arb_doc,
    parse_spellings, parse_tree,
    presets::{RUST_PRESETS, TOML_PRESETS},
    profiles, proptest_config, regions, regions_survive, regroup_moves_a_region, round_trip,
};

fn check(src: &str, profile: &Profile) -> Result<(), TestCaseError> {
    let baseline = round_trip(src).expect("round trip");
    let left_as_written = profile.style.directives && regroup_moves_a_region(src, &baseline);

    let reference = if left_as_written { src } else { &baseline };

    let once = format_toml(src, &profile.style).map_err(|err| {
        TestCaseError::fail(format!(
            "format failed under {}: {err}\ninput was:\n{src}",
            profile.name
        ))
    })?;

    prop_assert!(
        once.parse::<toml_edit::DocumentMut>().is_ok(),
        "output does not parse under {}:\n{once}\ninput was:\n{src}",
        profile.name
    );

    let before = profile.normalize(&parse_tree(src).expect("input parses"));
    let after = profile.normalize(&parse_tree(&once).expect("output parses"));

    prop_assert_eq!(
        &before,
        &after,
        "value tree changed under {}, input was:\n{}",
        profile.name,
        src
    );

    let before = profile.spelling_view(&parse_spellings(src).expect("input parses"));
    let after = profile.spelling_view(&parse_spellings(&once).expect("output parses"));

    prop_assert_eq!(
        &before,
        &after,
        "value spelling changed under {}, input was:\n{}",
        profile.name,
        src
    );

    let twice = format_toml(&once, &profile.style).expect("output parses, so it formats");

    prop_assert_eq!(
        &once,
        &twice,
        "not idempotent under {}, input was:\n{}",
        profile.name,
        src
    );

    let expected = profile.comment_view(reference);
    let actual = profile.comment_view(&once);

    prop_assert_eq!(
        &expected,
        &actual,
        "comments changed under {}, input was:\n{}",
        profile.name,
        src
    );

    if left_as_written {
        let written = if src.is_empty() || src.ends_with('\n') {
            src.to_owned()
        } else {
            format!("{src}\n")
        };

        prop_assert_eq!(
            &once,
            &written,
            "a regroup across a region was not left as written under {}",
            profile.name
        );
    }

    if profile.style.directives {
        prop_assert!(
            regions_survive(src, &once),
            "directive region changed under {}\nexpected {:?}\n  actual {:?}\ninput was:\n{}",
            profile.name,
            regions(src),
            regions(&once),
            src
        );
    }

    Ok(())
}

proptest! {
    #![proptest_config(proptest_config())]

    /// Guards the generator itself. Without this, a generator that quietly
    /// emitted unparseable documents would make every property below pass
    /// vacuously.
    #[test]
    fn generated_documents_are_valid_toml(doc in arb_doc()) {
        let src = doc.render();
        if let Err(err) = src.parse::<toml_edit::DocumentMut>() {
            prop_assert!(false, "generator emitted invalid TOML: {err}\n---\n{src}\n---");
        }
    }

    /// The seven shipped presets, so the properties cover what `--preset`
    /// actually gives a user.
    #[test]
    fn presets_hold_every_guarantee(doc in arb_doc()) {
        let src = doc.render();
        for profile in profiles() {
            check(&src, &profile)?;
        }
    }

    /// The presets are seven points in a space of several thousand
    /// combinations, and none of them crosses `compact`/`expand` with a narrow
    /// width or a tab indent. Generating the style makes the option surface an
    /// axis of the search rather than a fixed list.
    #[test]
    fn generated_styles_hold_every_guarantee(doc in arb_doc(), profile in arb_style()) {
        check(&doc.render(), &profile)?;
    }
}

#[test]
fn every_builtin_preset_is_swept() {
    let listed: Vec<&str> = TOML_PRESETS.iter().chain(&RUST_PRESETS).copied().collect();

    for name in settings::BUILTIN_PRESETS {
        let resolved = settings::builtin_preset(name);
        let covered = listed
            .iter()
            .any(|listed| settings::builtin_preset(listed) == resolved);

        assert!(
            covered,
            "built-in preset `{name}` is in neither list of tests/support/presets.rs"
        );
    }
}
