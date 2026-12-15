mod support;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
};

use rust_formatter::{
    FormatterOptions, TargetKind, TomlStyle, detect_target, format_toml, run_format,
};
use support::{
    Profile,
    corpus::{self, corpus_files},
    golden, oracle, profiles,
};
use toml_edit::DocumentMut;

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn expected_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/expected/toml")
}

/// Every `<name>.toml.in` directly under `tests/fixtures`, sorted. The
/// subdirectories hold fixtures for other suites: `rust/` needs a toolchain and
/// `encoding/` is not valid UTF-8 text by design.
fn fixture_files() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(fixtures_dir())
        .expect("fixtures directory")
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "in"))
        .collect();

    files.sort();
    files
}

#[derive(Debug)]
struct Failure {
    path: PathBuf,
    profile: String,
    kind: &'static str,
    detail: String,
    source: String,
}

fn check_all(path: &Path, profiles: &[Profile]) -> Option<Vec<Failure>> {
    let source = fs::read_to_string(path).ok()?;

    source.parse::<DocumentMut>().ok()?;

    let failures: Vec<Failure> = profiles
        .iter()
        .filter_map(|profile| {
            let violation = oracle::check(&source, profile).err()?;

            Some(Failure {
                path: path.to_owned(),
                profile: profile.name.clone(),
                kind: violation.kind(),
                detail: violation.to_string(),
                source: source.clone(),
            })
        })
        .collect();
    (!failures.is_empty()).then_some(failures)
}

fn report(failures: &[Failure]) {
    let mut by_kind: BTreeMap<(&str, &str), usize> = BTreeMap::new();

    for failure in failures {
        *by_kind
            .entry((failure.profile.as_str(), failure.kind))
            .or_default() += 1;
    }

    eprintln!("\n{} failing files:", failures.len());

    for ((profile, kind), count) in &by_kind {
        eprintln!("  {count:>5}  [{profile}] {kind}");
    }

    for failure in failures.iter().take(20) {
        eprintln!(
            "\n=== {} [{}] ===\n{}\n{}",
            failure.path.display(),
            failure.profile,
            failure.kind,
            failure.detail
        );
    }

    if failures.len() > 20 {
        eprintln!("\n... and {} more", failures.len() - 20);
    }

    let mut written = BTreeSet::new();

    for failure in failures {
        match corpus::record_failure(&failure.source, &failure.profile, failure.kind) {
            Ok(path) => {
                written.insert(path);
            }

            Err(err) => eprintln!("could not record {}: {err}", failure.path.display()),
        }
    }

    if !written.is_empty() {
        eprintln!(
            "\n{} inputs written to {}\npromote the interesting ones into tests/fixtures/ so they \
             are pinned independently of this machine's registry",
            written.len(),
            corpus::failure_dir().display(),
        );
    }
}

/// `check_all` skips a file that does not parse, because the formatter makes no
/// promise about one and a registry is full of them. A *committed* fixture is
/// different: we wrote it, so one that does not parse is exercising nothing at
/// all and the skip hides that.
#[test]
fn every_committed_fixture_parses() {
    let broken: Vec<String> = fixture_files()
        .iter()
        .filter_map(|path| {
            let source = fs::read_to_string(path).ok()?;
            let err = source.parse::<DocumentMut>().err()?;
            Some(format!("{}: {err}", path.display()))
        })
        .collect();

    assert!(
        broken.is_empty(),
        "committed fixtures that do not parse are checked by nothing:\n{}",
        broken.join("\n")
    );
}

/// A small adversarial set committed to the repo, so the guarantees are checked
/// on a machine whose registry is empty.
#[test]
fn committed_fixtures_are_idempotent_and_lossless() {
    let profiles = profiles();
    let files = fixture_files();

    assert!(
        files.len() >= 10,
        "expected a real fixture set, found {}",
        files.len()
    );

    let failures: Vec<Failure> = files
        .iter()
        .filter_map(|path| check_all(path, &profiles))
        .flatten()
        .collect();

    if !failures.is_empty() {
        report(&failures);
        panic!("{} fixtures failed", failures.len());
    }
}

/// The invariants above are all shape-preserving: a change that alters the
/// output while staying idempotent and lossless passes every one of them. Only
/// a byte comparison sees it.
///
/// Regenerate with `UPDATE_EXPECT=1 cargo test --test corpus_tests`, and read
/// the resulting diff -- it is the whole point of the file.
#[test]
fn committed_fixtures_match_their_goldens() {
    let profiles = profiles();
    let root = expected_dir();
    let mut produced = BTreeSet::new();
    let mut failures = Vec::new();

    for path in fixture_files() {
        let source = fs::read_to_string(&path).expect("fixture is UTF-8");
        let stem = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".toml.in"))
            .expect("fixture is <name>.toml.in");

        for profile in &profiles {
            // `.out`, never `.toml`: the repo's own `--check .` step formats
            // every `.toml` it finds with the *default* style, which would
            // rewrite the golden of every other profile.
            let expected = root.join(&profile.name).join(format!("{stem}.out"));
            let formatted = format_toml(&source, &profile.style).expect("fixture formats");

            if let Some(detail) = golden::check(&expected, formatted.as_bytes()) {
                failures.push(format!("{} [{}]\n{detail}", path.display(), profile.name));
            }

            produced.insert(expected);
        }
    }

    if !failures.is_empty() {
        for failure in &failures {
            eprintln!("\n{failure}");
        }

        panic!(
            "{} goldens differ; rerun with UPDATE_EXPECT=1 to accept",
            failures.len()
        );
    }

    golden::assert_no_orphans(&root, &produced);
}

#[test]
#[ignore = "sweeps the local crate registry; run with --ignored"]
fn registry_corpus_is_idempotent_and_lossless() {
    let files = corpus_files();

    assert!(
        !files.is_empty(),
        "no crate registry found; set RUST_FORMATTER_CORPUS_DIR"
    );

    let profiles = profiles();

    eprintln!(
        "corpus: {} files x {} profiles",
        files.len(),
        profiles.len()
    );

    let failures: Vec<Failure> = corpus::map_parallel(&files, |path| check_all(path, &profiles))
        .into_iter()
        .flatten()
        .collect();

    if !failures.is_empty() {
        report(&failures);
        panic!("{} corpus files failed", failures.len());
    }
}

mod the_oracles_can_fail {
    use toml_edit::DocumentMut;

    use super::{
        Profile, oracle,
        oracle::{Movement, collapse_version_tables},
        profiles,
        support::{
            comments::{anchors_survive, anchors_survive_around, comments as comment_bodies},
            directives::region_spans,
            parse_spellings, parse_tree, tree_of,
        },
    };

    const KEYS_MOVED: Movement = Movement {
        keys: true,
        arrays: false,
    };
    const ARRAYS_MOVED: Movement = Movement {
        keys: false,
        arrays: true,
    };

    fn profile(name: &str) -> Profile {
        profiles()
            .into_iter()
            .find(|profile| profile.name == name)
            .expect("preset exists")
    }

    #[test]
    fn the_value_tree_sees_a_key_swap() {
        let one = parse_tree("[t]\na = 1\nb = 2\n").unwrap();
        let other = parse_tree("[t]\nb = 2\na = 1\n").unwrap();

        assert_ne!(one, other, "key order is erased");

        let default = profile("default");

        assert_ne!(default.normalize(&one), default.normalize(&other));
    }

    #[test]
    fn a_sorting_profile_forgives_a_key_swap() {
        let one = parse_tree("[t]\na = 1\nb = 2\n").unwrap();
        let other = parse_tree("[t]\nb = 2\na = 1\n").unwrap();
        let sorting = profile("everything");

        assert!(sorting.reorders());
        assert_eq!(sorting.normalize(&one), sorting.normalize(&other));
    }

    #[test]
    fn the_value_tree_does_not_see_a_legal_respelling() {
        let section = parse_tree("[a]\nb = 1\n").unwrap();
        let dotted = parse_tree("a.b = 1\n").unwrap();
        let inline = parse_tree("a = { b = 1 }\n").unwrap();

        assert_eq!(section, dotted);
        assert_eq!(section, inline);
    }

    #[test]
    fn movement_is_read_off_the_document_not_the_flags() {
        let one = parse_tree("[t]\na = 1\nb = [2, 1]\n").unwrap();
        let keys = parse_tree("[t]\nb = [2, 1]\na = 1\n").unwrap();
        let arrays = parse_tree("[t]\na = 1\nb = [1, 2]\n").unwrap();

        assert_eq!(Movement::between(&one, &one), Movement::NONE);
        assert_eq!(Movement::between(&one, &keys), KEYS_MOVED);
        assert_eq!(Movement::between(&one, &arrays), ARRAYS_MOVED);
    }

    #[test]
    fn a_sorting_profile_that_moves_nothing_keeps_the_strict_comment_view() {
        let sorting = profile("everything");
        let source = "# one\na = 1\n# two\nb = 2\n";

        let once = rust_formatter::format_toml(source, &sorting.style).unwrap();

        assert!(sorting.reorders());
        assert_eq!(
            oracle::movement(source, &once, &sorting),
            Some(Movement::NONE)
        );
    }

    #[test]
    fn the_comment_view_sees_a_permutation() {
        assert_ne!(
            Movement::NONE.comment_view("# one\na = 1\n# two\nb = 2\n"),
            Movement::NONE.comment_view("# two\na = 1\n# one\nb = 2\n"),
        );
    }

    #[test]
    fn moved_keys_forgive_a_comment_permutation() {
        assert_eq!(
            KEYS_MOVED.comment_view("# one\na = 1\n# two\nb = 2\n"),
            KEYS_MOVED.comment_view("# two\na = 1\n# one\nb = 2\n"),
        );
    }

    #[test]
    fn every_view_sees_a_lost_comment() {
        for movement in [Movement::NONE, KEYS_MOVED, ARRAYS_MOVED] {
            assert_ne!(
                movement.comment_view("# one\na = 1\n"),
                movement.comment_view("a = 1\n"),
                "{movement:?}"
            );
        }
    }

    #[test]
    fn the_comment_view_sees_unicode_whitespace_trimmed_from_an_edge() {
        for (kept, trimmed) in [
            ("#\u{a0}note\u{a0}\n", "# note\n"),
            ("# \u{3000}note\n", "# note\n"),
            ("# note\u{2003}\n", "# note\n"),
        ] {
            assert_ne!(
                Movement::NONE.comment_view(kept),
                Movement::NONE.comment_view(trimmed),
                "{kept:?}"
            );
        }
    }

    #[test]
    fn the_anchors_see_a_comment_handed_to_a_sibling() {
        let source = concat!(
            "[dependencies]\n",
            "dep = {\n",
            "    features = [\"a\"], # about features\n",
            "    version = \"1\", # about version\n",
            "    path = \"p\" # about path\n",
            "}\n",
        );
        let shifted = concat!(
            "[dependencies]\n",
            "dep = { # about features\n",
            "    version = \"1\", # about version\n",
            "    path = \"p\", # about path\n",
            "    features = [\"a\"]\n",
            "}\n",
        );
        let carried = concat!(
            "[dependencies]\n",
            "dep = {\n",
            "    version = \"1\", # about version\n",
            "    path = \"p\", # about path\n",
            "    features = [\"a\"] # about features\n",
            "}\n",
        );

        assert_eq!(
            KEYS_MOVED.comment_view(source),
            KEYS_MOVED.comment_view(shifted)
        );
        assert!(anchors_survive(source, shifted, false).is_err());
        assert!(anchors_survive(source, carried, false).is_ok());
    }

    #[test]
    fn the_anchors_forgive_a_collapse_and_a_comment_block_moving_with_its_entry() {
        assert!(anchors_survive("a = { b = 1 } # c\n", "a.b = 1 # c\n", false).is_ok());
        assert!(anchors_survive("a = {\n    b = 1 # c\n}\n", "a.b = 1 # c\n", false).is_ok());
        assert!(
            anchors_survive(
                "[d]\n# about b\nb = 1\na = 2\n",
                "[d]\na = 2\n# about b\nb = 1\n",
                false
            )
            .is_ok()
        );
        assert!(
            anchors_survive(
                "[d]\n# about b\nb = 1\na = 2\n",
                "[d]\n# about b\na = 2\nb = 1\n",
                false
            )
            .is_err()
        );
    }

    #[test]
    fn a_detached_comment_block_is_not_anchored() {
        assert!(
            anchors_survive(
                "# licence\n\n[b]\nx = 1\n[a]\ny = 2\n",
                "# licence\n\n[a]\ny = 2\n[b]\nx = 1\n",
                false
            )
            .is_ok()
        );
    }

    #[test]
    fn comments_inside_a_region_stay_where_the_region_put_them() {
        let source = "# fmt: off\n[features]\n# note\n# fmt: on\nx16 = []\ndefault = []\n";
        let sorted = "# fmt: off\n[features]\n# note\n# fmt: on\ndefault = []\nx16 = []\n";

        assert!(anchors_survive(source, sorted, false).is_err());
        assert!(anchors_survive_around(source, sorted, false, &region_spans(source)).is_ok());
    }

    #[test]
    fn moved_arrays_erase_element_indices_from_anchors() {
        let source = "[[bin]]\nname = \"b\" # about b\n[[bin]]\nname = \"a\"\n";
        let sorted = "[[bin]]\nname = \"a\"\n[[bin]]\nname = \"b\" # about b\n";

        assert!(anchors_survive(source, sorted, false).is_err());
        assert!(anchors_survive(source, sorted, true).is_ok());
    }

    #[test]
    fn the_spelling_view_sees_a_respelling_the_value_tree_cannot() {
        for (before, after) in [
            ("a = 0x1F\n", "a = 31\n"),
            ("a = 1.50\n", "a = 1.5\n"),
            ("a = 1e0\n", "a = 1.0\n"),
            ("a = 1_000\n", "a = 1000\n"),
            ("a = 0o17\n", "a = 15\n"),
            ("a = 0b101\n", "a = 5\n"),
            ("a = 'win\\path'\n", "a = \"win\\\\path\"\n"),
        ] {
            assert_eq!(
                parse_tree(before).unwrap(),
                parse_tree(after).unwrap(),
                "the value tree was expected to canonicalise {before:?}"
            );

            for movement in [Movement::NONE, KEYS_MOVED, ARRAYS_MOVED] {
                assert_ne!(
                    movement.spelling_view(&parse_spellings(before).unwrap()),
                    movement.spelling_view(&parse_spellings(after).unwrap()),
                    "{movement:?}: {before:?} vs {after:?}"
                );
            }
        }
    }

    #[test]
    fn moved_keys_keep_spellings_on_their_paths() {
        let one = parse_spellings("a = 0x1\nb = 0x2\n").unwrap();
        let swapped = parse_spellings("a = 0x2\nb = 0x1\n").unwrap();

        assert_ne!(
            KEYS_MOVED.spelling_view(&one),
            KEYS_MOVED.spelling_view(&swapped)
        );
    }

    #[test]
    fn the_spelling_view_does_not_see_a_legal_respelling() {
        let section = parse_spellings("[a]\nb = 0x1F\n").unwrap();
        let dotted = parse_spellings("a.b = 0x1F\n").unwrap();
        let inline = parse_spellings("a = { b = 0x1F }\n").unwrap();

        assert_eq!(
            Movement::NONE.spelling_view(&section),
            Movement::NONE.spelling_view(&dotted)
        );
        assert_eq!(
            Movement::NONE.spelling_view(&section),
            Movement::NONE.spelling_view(&inline)
        );
    }

    #[test]
    fn the_comment_view_forgives_padding_but_not_the_marker() {
        let view = |src| Movement::NONE.comment_view(src);

        assert_eq!(view("#note\n"), view("#   note\n"));
        assert_eq!(view("##note\n"), view("## note\n"));
        assert_ne!(view("#note\n"), view("##note\n"));
        assert_ne!(view("# note\n"), view("# other\n"));
    }

    #[test]
    fn a_hash_inside_a_string_is_not_a_comment() {
        assert_eq!(
            comment_bodies("a = \"not # a comment\"\n"),
            Vec::<String>::new()
        );
        assert_eq!(
            comment_bodies("a = 'not # a comment'\n"),
            Vec::<String>::new()
        );
        assert_eq!(
            comment_bodies("a = \"\"\"not # a comment\"\"\"\n"),
            Vec::<String>::new()
        );
        assert_eq!(
            comment_bodies("a = \"x\" # real\n"),
            vec!["real".to_owned()]
        );
    }

    #[test]
    fn cargo_conventions_are_forgiven_only_in_dependency_tables() {
        let tree = |src: &str| {
            let mut doc = src.parse::<DocumentMut>().unwrap();

            collapse_version_tables(&mut doc);
            tree_of(&doc)
        };

        assert_eq!(
            tree("[dependencies]\nserde = { version = \"1\" }\n"),
            tree("[dependencies]\nserde = \"1\"\n")
        );
        assert_eq!(
            tree("[target.'cfg(unix)'.dev-dependencies]\nserde = { version = \"1\" }\n"),
            tree("[target.'cfg(unix)'.dev-dependencies]\nserde = \"1\"\n")
        );
        assert_ne!(
            tree("[dependencies]\nserde = { version = \"1\", path = \"p\" }\n"),
            tree("[dependencies]\nserde = \"1\"\n")
        );
        assert_ne!(
            tree("[other]\nserde = { version = \"1\" }\n"),
            tree("[other]\nserde = \"1\"\n")
        );
    }
}

/// `--check` claims a file needs formatting; a write run rewrites it. Those two
/// answers are decided from the same text comparison, but only the write path
/// runs the result back through the BOM/CRLF encoder, so they can still diverge
/// on bytes. Assert set equality over a real tree.
#[test]
#[ignore = "copies the crate registry into a tempdir; run with --ignored"]
fn check_reports_exactly_what_a_write_would_change() {
    let files = corpus_files();

    assert!(
        !files.is_empty(),
        "no crate registry found; set RUST_FORMATTER_CORPUS_DIR"
    );

    let parseable: Vec<PathBuf> = corpus::map_parallel(&files, |path| {
        let source = fs::read_to_string(path).ok()?;

        source.parse::<DocumentMut>().ok()?;
        Some(path.clone())
    });

    eprintln!("{} of {} files parse", parseable.len(), files.len());

    let temp = tempfile::tempdir().expect("tempdir");
    let mapping = corpus::flat_copy(&parseable, temp.path());
    let origin: HashMap<PathBuf, PathBuf> = mapping
        .iter()
        .map(|(source, dest)| (dest.clone(), source.clone()))
        .collect();

    let target = detect_target(temp.path()).expect("temp dir is formattable");

    if !matches!(target, TargetKind::LooseDirectory { .. }) {
        support::toolchain::skip(
            "temp dir was detected as a Cargo project; set TMPDIR somewhere clean",
        );
        return;
    }

    let base = FormatterOptions {
        quiet: true,
        toml_style: TomlStyle::default(),
        ..FormatterOptions::for_path(temp.path())
    };

    let checked = run_format(
        detect_target(temp.path()).unwrap(),
        &FormatterOptions {
            check: true,
            ..base.clone()
        },
    )
    .expect("check run");

    assert!(
        checked.file_errors.is_empty(),
        "unexpected file errors: {:?}",
        checked.file_errors
    );

    let reported: BTreeSet<PathBuf> = checked.mismatched_toml().map(Path::to_path_buf).collect();

    assert_eq!(checked.exit_code, i32::from(!reported.is_empty()));

    let before = read_tree(temp.path());
    let written = run_format(detect_target(temp.path()).unwrap(), &base).expect("write run");

    assert!(written.file_errors.is_empty());
    assert_eq!(written.exit_code, 0, "a write run must never exit 1");

    let after = read_tree(temp.path());

    let changed: BTreeSet<PathBuf> = before
        .iter()
        .filter(|(path, bytes)| after.get(*path).is_some_and(|new| new != *bytes))
        .map(|(path, _)| path.clone())
        .collect();

    let name = |path: &PathBuf| {
        origin
            .get(path)
            .map_or_else(|| path.display().to_string(), |o| o.display().to_string())
    };
    let stale: Vec<String> = reported.difference(&changed).map(name).collect();
    let silent: Vec<String> = changed.difference(&reported).map(name).collect();

    assert!(
        stale.is_empty() && silent.is_empty(),
        "--check disagrees with a write run\n\
         reported but unchanged ({}): {:?}\n\
         changed but unreported ({}): {:?}",
        stale.len(),
        &stale[..stale.len().min(10)],
        silent.len(),
        &silent[..silent.len().min(10)],
    );

    let recheck = run_format(
        detect_target(temp.path()).unwrap(),
        &FormatterOptions {
            check: true,
            ..base
        },
    )
    .expect("recheck run");

    assert!(
        recheck.mismatched_toml().next().is_none(),
        "{} files still need formatting after a write run",
        recheck.mismatched_toml().count()
    );
    assert_eq!(recheck.exit_code, 0);
}

fn read_tree(dir: &Path) -> HashMap<PathBuf, Vec<u8>> {
    walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_map(std::result::Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .filter_map(|entry| {
            let bytes = fs::read(entry.path()).ok()?;
            Some((entry.into_path(), bytes))
        })
        .collect()
}
