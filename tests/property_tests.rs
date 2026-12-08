mod support;

use std::collections::BTreeMap;

use proptest::{prelude::*, strategy::ValueTree, test_runner::TestRunner};
use rust_formatter::{InlineTableStyle, TrailingComma, format_toml, settings};
use support::{
    Profile, arb_style,
    generator::{GenDoc, Shape, arb_cargo_conventions_style, arb_doc},
    oracle,
    presets::{RUST_PRESETS, TOML_PRESETS},
    profiles, proptest_config, regions,
};

const COVERAGE_DRAWS: usize = 256;
const MIN_DRAWS_PER_SHAPE: usize = 16;

fn avoid_open_bugs(doc: &GenDoc, mut profile: Profile) -> Profile {
    if doc.interleaves_headers() {
        profile.style.sort_grouped = false;
    }
    if doc.interleaves_headers() && !regions(&doc.render()).is_empty() {
        let style = &mut profile.style;

        style.sort_tables = false;
        style.sort_keys = false;
        style.sort_deps = false;
        style.sort_package = false;
        style.sort_features = false;
        style.sort_targets = false;
    }
    if doc.interleaves_dotted_keys_in_braces()
        && profile.style.inline_tables == InlineTableStyle::Section
    {
        profile.style.inline_tables = InlineTableStyle::Auto;
    }
    profile
}

fn check_generated(doc: &GenDoc, profile: Profile) -> Result<(), TestCaseError> {
    check(&doc.render(), &avoid_open_bugs(doc, profile))
}

fn check(src: &str, profile: &Profile) -> Result<(), TestCaseError> {
    oracle::check(src, profile).map_err(|violation| {
        TestCaseError::fail(format!(
            "{violation}\nunder {}\ninput was:\n{src}",
            profile.name
        ))
    })
}

fn draw<T: std::fmt::Debug>(strategy: &impl Strategy<Value = T>, count: usize) -> Vec<T> {
    let mut runner = TestRunner::deterministic();

    (0..count)
        .map(|_| {
            strategy
                .new_tree(&mut runner)
                .expect("strategy draws")
                .current()
        })
        .collect()
}

proptest! {
    #![proptest_config(proptest_config())]

    #[test]
    fn generated_documents_are_valid_toml(doc in arb_doc()) {
        let src = doc.render();
        if let Err(err) = src.parse::<toml_edit::DocumentMut>() {
            prop_assert!(false, "generator emitted invalid TOML: {err}\n---\n{src}\n---");
        }
    }

    #[test]
    fn presets_hold_every_guarantee(doc in arb_doc()) {
        for profile in profiles() {
            check_generated(&doc, profile)?;
        }
    }

    #[test]
    fn generated_styles_hold_every_guarantee(doc in arb_doc(), profile in arb_style()) {
        check_generated(&doc, profile)?;
    }

    #[test]
    fn cargo_conventions_hold_every_other_guarantee(
        doc in arb_doc(),
        profile in arb_cargo_conventions_style(),
    ) {
        check_generated(&doc, profile)?;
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

#[test]
fn every_bug_shape_appears_in_generated_documents() {
    let docs: Vec<GenDoc> = draw(&arb_doc(), COVERAGE_DRAWS);
    let mut seen: BTreeMap<Shape, usize> = Shape::ALL.iter().map(|shape| (*shape, 0)).collect();

    for doc in &docs {
        for shape in doc.shapes() {
            *seen.entry(shape).or_default() += 1;
        }
    }

    let rare: Vec<(Shape, usize)> = seen
        .into_iter()
        .filter(|(_, count)| *count < MIN_DRAWS_PER_SHAPE)
        .collect();

    assert!(
        rare.is_empty(),
        "shapes drawn fewer than {MIN_DRAWS_PER_SHAPE} times in {COVERAGE_DRAWS} documents: {rare:?}"
    );
}

#[test]
fn generated_styles_mostly_compare_comments_in_order() {
    let cases = draw(&(arb_doc(), arb_style()), COVERAGE_DRAWS);

    let strict = cases
        .iter()
        .filter(|(doc, profile)| {
            let src = doc.render();
            let Ok(once) = format_toml(&src, &profile.style) else {
                return false;
            };

            oracle::movement(&src, &once, profile).is_some_and(|movement| !movement.any())
        })
        .count();

    assert!(
        strict * 2 > COVERAGE_DRAWS,
        "only {strict} of {COVERAGE_DRAWS} generated cases compare comments in order"
    );
}

#[test]
#[ignore = "open bug: sorting reorders the dotted keys inside braces that hold a comment outside the dotted entries' own decor"]
fn sorting_leaves_dotted_keys_in_commented_braces_in_place() {
    let mut profile = default_profile();

    profile.style.sort_keys = true;
    profile.style.trailing_comma = TrailingComma::Multiline;

    for source in [
        "[t]\nx = {\n    b.c = 1,\n    b.a = 2, # about b.a\n}\n",
        "[t]\nx = {\n    b.c = 1,\n    b.a = 2\n    # tail\n}\n",
        "[t]\nx = {\n    b.c = 1,\n    b.a = 2 # about b.a\n    ,\n    z = 0\n}\n",
    ] {
        holds(source, &profile);
    }
}

#[test]
#[ignore = "open bug: --sort-tables --sort-grouped is not a fixed point when one table's headers sit in two groups"]
fn grouped_table_sorting_is_a_fixed_point_with_a_table_split_across_groups() {
    let mut profile = default_profile();

    profile.style.sort_tables = true;
    profile.style.sort_grouped = true;

    holds(
        "[x.a]\n[dependencies]\n\n[dev-dependencies]\n[x.b]\n",
        &profile,
    );
}

#[test]
#[ignore = "open bug: a single-key table under a dotted group from promoted braces collapses only on the second pass"]
fn promotion_collapses_a_single_key_table_under_a_dotted_group_in_one_pass() {
    let mut profile = default_profile();

    profile.style.inline_tables = InlineTableStyle::Section;

    holds(
        concat!(
            "[a]\n",
            "a = { aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa = \"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\", ",
            "b.y = 1, b.c = { d = true } }\n",
        ),
        &profile,
    );
}

#[test]
#[ignore = "open bug: promoting braces that interleave dotted keys leaves the regrouped line unindented until the second pass"]
fn promotion_indents_a_regrouped_dotted_line_in_one_pass() {
    let mut profile = default_profile();

    profile.style.inline_tables = InlineTableStyle::Section;
    profile.style.indent_entries = true;

    holds(
        concat!(
            "[a]\n",
            "a = { b.a = 1, c.a = \"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\", ",
            "b.c = 2 }\n",
        ),
        &profile,
    );
}

#[test]
#[ignore = "open bug: sorting a table split by a frozen region moves another table across the region and is not a fixed point"]
fn sorting_around_a_region_is_a_fixed_point_with_a_table_split_by_it() {
    let mut profile = default_profile();

    profile.style.sort_tables = true;

    holds(
        "[x.b]\n[b]\n# fmt: off\n[a] # fmt: on\n[x.a]\n[c]\n[dependencies]\n",
        &profile,
    );
}

fn holds(source: &str, profile: &Profile) {
    if let Err(violation) = oracle::check(source, profile) {
        panic!("{violation}\ninput was:\n{source}");
    }
}

fn default_profile() -> Profile {
    profiles()
        .into_iter()
        .find(|profile| profile.name == "default")
        .expect("default preset")
}
