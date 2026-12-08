#[path = "support/toolchain.rs"]
mod toolchain;

use std::{fs, path::Path};

use assert_cmd::Command;
use tempfile::{TempDir, tempdir};
use toolchain::{needs_nightly, nightly_available};

fn formatter() -> Command {
    let mut cmd = Command::cargo_bin("rust-formatter").unwrap();

    cmd.env("RUST_FORMATTER_CACHE_DIR", cache_dir());
    cmd
}

/// Every suite gets one cache directory of its own, so a run can never read an
/// answer another test wrote and the developer's real cache is left alone.
fn cache_dir() -> &'static std::path::Path {
    static DIR: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    DIR.get_or_init(|| tempfile::tempdir().unwrap()).path()
}

/// A workspace with one member, both able to carry a metadata table. Every
/// configuration test runs against a real manifest, because the metadata tables
/// are the source the walk has to find on its own.
fn workspace(root_metadata: &str, member_metadata: &str) -> TempDir {
    let temp = tempdir().unwrap();
    let member = temp.path().join("member");

    fs::create_dir_all(member.join("src")).unwrap();
    fs::write(
        temp.path().join("Cargo.toml"),
        format!("[workspace]\nmembers = [\"member\"]\n{root_metadata}"),
    )
    .unwrap();
    fs::write(
        member.join("Cargo.toml"),
        format!(
            "[package]\nname = \"member\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\
             {member_metadata}\n[dependencies]\nzzz = \"1\"\naaa = \"1\"\n"
        ),
    )
    .unwrap();
    fs::write(member.join("src").join("lib.rs"), "pub fn f() {}\n").unwrap();
    temp
}

/// The settings a run resolves to, as the lines `--print-settings` prints
/// without its provenance comments.
fn settings(dir: &Path, args: &[&str]) -> String {
    let assert = formatter()
        .env_remove("RUSTUP_TOOLCHAIN")
        .env_remove("RUSTUP_TOOLCHAIN_SOURCE")
        .current_dir(dir)
        .args(["--print-settings", "--toml-only", "."])
        .args(args)
        .assert()
        .success();
    String::from_utf8(assert.get_output().stdout.clone()).unwrap()
}

fn formatted(dir: &Path, file: &str, args: &[&str]) -> String {
    let assert = formatter()
        .current_dir(dir)
        .args(["--toml-only", "--emit", "stdout", file])
        .args(args)
        .assert()
        .success();
    String::from_utf8(assert.get_output().stdout.clone()).unwrap()
}

fn value(rendered: &str, key: &str) -> Option<String> {
    rendered
        .lines()
        .find(|line| line.starts_with(&format!("{key} = ")))
        .map(|line| line[key.len() + 3..].to_string())
}

#[test]
fn a_workspace_metadata_table_reaches_every_member() {
    let temp = workspace(
        "\n[workspace.metadata.rust-formatter]\nsort-deps = true\n",
        "",
    );
    let rendered = settings(&temp.path().join("member"), &[]);

    assert_eq!(value(&rendered, "sort-deps").as_deref(), Some("true"));

    let out = formatted(&temp.path().join("member"), "Cargo.toml", &[]);
    let deps: Vec<&str> = out
        .lines()
        .skip_while(|line| !line.starts_with("[dependencies]"))
        .skip(1)
        .take(2)
        .collect();

    assert_eq!(deps, vec!["aaa = \"1\"", "zzz = \"1\""]);
}

#[test]
fn an_inline_metadata_table_is_read_like_a_standard_one() {
    let temp = workspace(
        "\n[workspace.metadata]\nrust-formatter = { toml-max-width = 80 }\n",
        "\n[package.metadata]\nrust-formatter.sort-deps = true\n",
    );
    let rendered = settings(&temp.path().join("member"), &[]);

    assert_eq!(value(&rendered, "toml-max-width").as_deref(), Some("80"));
    assert_eq!(value(&rendered, "sort-deps").as_deref(), Some("true"));
}

#[test]
fn an_empty_environment_variable_is_unset_and_a_bare_word_is_a_list() {
    let temp = workspace("", "");
    let home = tempdir().unwrap();

    let assert = formatter()
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .env("CARGO_HOME", home.path())
        .env("RUST_FORMATTER_CACHE_DIR", cache_dir())
        .env("RUST_FORMATTER_CACHE", "")
        .env("RUST_FORMATTER_PRESET", "cargo")
        .env("RUST_FORMATTER_EXCLUDE", "vendor/**")
        .current_dir(temp.path().join("member"))
        .args(["--print-settings", "--toml-only", "."])
        .assert()
        .success();
    let rendered = String::from_utf8(assert.get_output().stdout.clone()).unwrap();

    assert_eq!(value(&rendered, "cache"), None);
    assert_eq!(
        value(&rendered, "exclude").as_deref(),
        Some(r#"["vendor/**"]"#)
    );
    assert_eq!(value(&rendered, "preset").as_deref(), Some(r#"["cargo"]"#));
}

#[test]
fn a_package_table_layers_over_the_workspace_one() {
    let temp = workspace(
        "\n[workspace.metadata.rust-formatter]\ntoml-max-width = 80\nexclude = [\"vendor/**\"]\n",
        "\n[package.metadata.rust-formatter]\ntoml-max-width = 120\nexclude = [\"generated/**\"]\n",
    );
    let rendered = settings(&temp.path().join("member"), &[]);

    assert_eq!(value(&rendered, "toml-max-width").as_deref(), Some("120"));
    assert_eq!(
        value(&rendered, "exclude").as_deref(),
        Some(r#"["vendor/**", "generated/**"]"#)
    );
}

#[test]
fn a_discovered_file_outranks_the_manifest_and_a_named_one_outranks_it() {
    let temp = workspace(
        "",
        "\n[package.metadata.rust-formatter]\ntoml-max-width = 80\n",
    );
    let member = temp.path().join("member");

    fs::write(member.join("rust-formatter.toml"), "toml-max-width = 70\n").unwrap();

    assert_eq!(
        value(&settings(&member, &[]), "toml-max-width").as_deref(),
        Some("70")
    );

    fs::write(member.join("named.toml"), "toml-max-width = 60\n").unwrap();

    assert_eq!(
        value(
            &settings(&member, &["--config-file", "named.toml"]),
            "toml-max-width"
        )
        .as_deref(),
        Some("60")
    );
}

#[test]
fn a_dotted_file_name_is_found_too() {
    let temp = workspace("", "");
    let member = temp.path().join("member");

    fs::write(member.join(".rust-formatter.toml"), "toml-max-width = 70\n").unwrap();

    assert_eq!(
        value(&settings(&member, &[]), "toml-max-width").as_deref(),
        Some("70")
    );
}

#[test]
fn no_config_ignores_every_file_source() {
    let temp = workspace(
        "\n[workspace.metadata.rust-formatter]\nsort-deps = true\n",
        "",
    );
    let member = temp.path().join("member");

    fs::write(member.join("rust-formatter.toml"), "toml-max-width = 70\n").unwrap();

    let rendered = settings(&member, &["--no-config"]);

    assert_eq!(value(&rendered, "sort-deps"), None);
    assert_eq!(value(&rendered, "toml-max-width"), None);
}

#[test]
fn a_named_config_file_cannot_be_combined_with_no_config() {
    formatter()
        .args(["--config-file", "x.toml", "--no-config", "."])
        .assert()
        .failure();
}

#[test]
fn the_environment_outranks_a_file_and_loses_to_a_flag() {
    let temp = workspace("", "");
    let member = temp.path().join("member");

    fs::write(member.join("rust-formatter.toml"), "toml-max-width = 70\n").unwrap();

    let assert = formatter()
        .current_dir(&member)
        .env("RUST_FORMATTER_TOML_MAX_WIDTH", "55")
        .args(["--print-settings", "--toml-only", "."])
        .assert()
        .success();
    let rendered = String::from_utf8(assert.get_output().stdout.clone()).unwrap();

    assert_eq!(value(&rendered, "toml-max-width").as_deref(), Some("55"));
    assert!(
        rendered.contains("# from: $RUST_FORMATTER_TOML_MAX_WIDTH"),
        "{rendered}"
    );

    let assert = formatter()
        .current_dir(&member)
        .env("RUST_FORMATTER_TOML_MAX_WIDTH", "55")
        .args([
            "--print-settings",
            "--toml-only",
            "--toml-max-width",
            "44",
            ".",
        ])
        .assert()
        .success();
    let rendered = String::from_utf8(assert.get_output().stdout.clone()).unwrap();

    assert_eq!(value(&rendered, "toml-max-width").as_deref(), Some("44"));
}

/// Once a repository can turn a rewrite on, one run has to be able to turn it
/// off again -- in both spellings.
#[test]
fn a_flag_can_switch_off_what_a_file_switched_on() {
    let temp = workspace(
        "\n[workspace.metadata.rust-formatter]\nsort-deps = true\n",
        "",
    );
    let member = temp.path().join("member");

    for args in [
        vec!["--sort-deps=false"],
        vec!["--no-sort-deps"],
        vec!["--sort-deps=0"],
        vec!["--sort-deps", "--no-sort-deps"],
    ] {
        let out = formatted(&member, "Cargo.toml", &args);

        assert!(
            out.contains("zzz = \"1\"\naaa = \"1\""),
            "{args:?} did not switch sorting off:\n{out}"
        );
    }

    // The last spelling on the line wins, so a wrapper may append either.
    let out = formatted(&member, "Cargo.toml", &["--no-sort-deps", "--sort-deps"]);

    assert!(out.contains("aaa = \"1\"\nzzz = \"1\""), "{out}");
}

#[test]
fn an_environment_variable_can_switch_off_what_a_file_switched_on() {
    let temp = workspace(
        "\n[workspace.metadata.rust-formatter]\nsort-deps = true\n",
        "",
    );
    let assert = formatter()
        .current_dir(temp.path().join("member"))
        .env("RUST_FORMATTER_SORT_DEPS", "off")
        .args(["--toml-only", "--emit", "stdout", "Cargo.toml"])
        .assert()
        .success();
    let out = String::from_utf8(assert.get_output().stdout.clone()).unwrap();

    assert!(out.contains("zzz = \"1\"\naaa = \"1\""), "{out}");
}

#[test]
fn a_preset_fills_in_under_the_layer_that_named_it() {
    let temp = workspace("", "");
    let member = temp.path().join("member");

    fs::write(
        member.join("rust-formatter.toml"),
        "preset = [\"cargo\"]\ntoml-max-width = 70\n",
    )
    .unwrap();

    let rendered = settings(&member, &[]);

    assert_eq!(value(&rendered, "toml-max-width").as_deref(), Some("70"));
    assert_eq!(value(&rendered, "sort-keys").as_deref(), Some("true"));
    assert!(rendered.contains("# from: preset cargo"), "{rendered}");
}

#[test]
fn style_guide_and_the_cargo_preset_are_the_same_settings() {
    let temp = workspace("", "");
    let member = temp.path().join("member");
    let strip = |text: String| {
        text.lines()
            .filter(|line| !line.starts_with('#') && !line.starts_with("preset = "))
            .collect::<Vec<_>>()
            .join("\n")
    };

    assert_eq!(
        strip(settings(&member, &["--style-guide"])),
        strip(settings(&member, &["--preset", "cargo"]))
    );
}

#[test]
fn a_file_may_define_a_preset_of_its_own() {
    let temp = workspace("", "");
    let member = temp.path().join("member");

    fs::write(
        member.join("rust-formatter.toml"),
        "[presets.house]\nsort-keys = true\ntoml-align-entries = true\n",
    )
    .unwrap();

    let rendered = settings(&member, &["--preset", "house"]);

    assert_eq!(value(&rendered, "sort-keys").as_deref(), Some("true"));
    assert_eq!(
        value(&rendered, "toml-align-entries").as_deref(),
        Some("true")
    );
}

#[test]
fn presets_layer_in_the_order_they_are_named() {
    let temp = workspace("", "");
    let member = temp.path().join("member");
    let rendered = settings(&member, &["--preset", "narrow-tabs", "--preset", "cargo"]);

    assert_eq!(value(&rendered, "toml-max-width").as_deref(), Some("100"));

    let rendered = settings(&member, &["--preset", "cargo", "--preset", "narrow-tabs"]);

    assert_eq!(value(&rendered, "toml-max-width").as_deref(), Some("60"));
}

#[test]
fn a_misspelled_setting_names_the_one_it_meant_and_exits_two() {
    let temp = workspace("", "");
    let member = temp.path().join("member");

    fs::write(member.join("rust-formatter.toml"), "sort_deps = true\n").unwrap();

    let assert = formatter()
        .current_dir(&member)
        .args(["--toml-only", "."])
        .assert()
        .code(2);
    let err = String::from_utf8(assert.get_output().stderr.clone()).unwrap();

    assert!(err.contains("did you mean `sort-deps`"), "{err}");
    assert!(err.contains("rust-formatter.toml"), "{err}");
}

#[test]
fn a_misspelled_setting_in_a_manifest_names_its_table() {
    let temp = workspace(
        "\n[workspace.metadata.rust-formatter]\ntoml-maxwidth = 90\n",
        "",
    );
    let assert = formatter()
        .current_dir(temp.path().join("member"))
        .args(["--toml-only", "."])
        .assert()
        .code(2);
    let err = String::from_utf8(assert.get_output().stderr.clone()).unwrap();

    assert!(err.contains("[workspace.metadata.rust-formatter]"), "{err}");
    assert!(err.contains("did you mean `toml-max-width`"), "{err}");
}

#[test]
fn an_unknown_preset_exits_two_and_lists_the_ones_there_are() {
    let temp = workspace("", "");
    let assert = formatter()
        .current_dir(temp.path().join("member"))
        .args(["--toml-only", "--preset", "nope", "."])
        .assert()
        .code(2);
    let err = String::from_utf8(assert.get_output().stderr.clone()).unwrap();

    assert!(err.contains("unknown preset `nope`"), "{err}");
    assert!(err.contains("aligned-indented"), "{err}");
}

#[test]
fn a_flag_combination_a_file_asked_for_is_refused_the_same_way_a_typed_one_is() {
    let temp = workspace("", "");
    let member = temp.path().join("member");

    fs::write(
        member.join("rust-formatter.toml"),
        "sort-grouped = true\ntoml-max-blank-lines = 0\n",
    )
    .unwrap();

    let assert = formatter()
        .current_dir(&member)
        .args(["--toml-only", "."])
        .assert()
        .code(2);
    let err = String::from_utf8(assert.get_output().stderr.clone()).unwrap();

    assert!(err.contains("--sort-grouped"), "{err}");
}

/// The settings dump has to work on a configuration that would not run, because
/// that is exactly when it is needed.
#[test]
fn the_settings_dump_still_prints_a_configuration_that_would_be_refused() {
    let temp = workspace("", "");
    let member = temp.path().join("member");

    fs::write(
        member.join("rust-formatter.toml"),
        "sort-grouped = true\ntoml-max-blank-lines = 0\n",
    )
    .unwrap();

    let rendered = settings(&member, &[]);

    assert_eq!(value(&rendered, "sort-grouped").as_deref(), Some("true"));
}

#[test]
fn the_settings_dump_has_a_machine_readable_form() {
    let temp = workspace(
        "\n[workspace.metadata.rust-formatter]\ntoml-max-width = 80\n",
        "",
    );
    let assert = formatter()
        .current_dir(temp.path().join("member"))
        .args([
            "--print-settings",
            "--message-format",
            "json",
            "--toml-only",
            ".",
        ])
        .assert()
        .success();
    let text = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();

    assert_eq!(parsed["settings"]["toml-max-width"], 80);
    assert!(
        parsed["sources"]["toml-max-width"]
            .as_str()
            .unwrap()
            .contains("workspace.metadata"),
        "{text}"
    );
}

/// A repository's own excludes describe its tree, not this run, so they must not
/// turn "there is nothing formattable here" into a silent success -- which is
/// what a typed `--exclude` does mean.
#[test]
fn a_configured_exclude_does_not_make_an_empty_run_a_no_op() {
    needs_nightly!();

    let temp = tempdir().unwrap();
    let empty = temp.path().join("empty");

    fs::create_dir_all(&empty).unwrap();
    fs::write(
        temp.path().join("rust-formatter.toml"),
        "exclude = [\"nothing/**\"]\n",
    )
    .unwrap();
    fs::write(empty.join("skip-me.txt"), "not formattable\n").unwrap();

    formatter().current_dir(&empty).arg(".").assert().code(2);

    formatter()
        .current_dir(&empty)
        .args(["--exclude", "nothing/**", "."])
        .assert()
        .success();
}

#[test]
fn widening_the_toml_skips_does_not_make_an_empty_run_a_no_op() {
    let temp = tempdir().unwrap();
    let empty = temp.path().join("empty");

    fs::create_dir_all(&empty).unwrap();

    formatter()
        .current_dir(temp.path())
        .arg("empty")
        .assert()
        .code(2);

    formatter()
        .current_dir(temp.path())
        .args(["--no-default-toml-skips", "empty"])
        .assert()
        .code(2);

    formatter()
        .current_dir(temp.path())
        .args(["--skip-toml", "nothing.toml", "empty"])
        .assert()
        .success();
}

/// The rustfmt options a repository names reach rustfmt, and the ones it
/// misspells are dropped with a warning rather than failing everyone's run.
#[test]
fn a_rustfmt_option_from_a_file_reaches_the_command_line() {
    let temp = workspace("", "");
    let member = temp.path().join("member");

    fs::write(
        member.join("rust-formatter.toml"),
        "[config]\nmax_width = 120\n",
    )
    .unwrap();

    let rendered = settings(&member, &[]);

    assert!(rendered.contains("max_width = 120"), "{rendered}");
}

#[test]
fn a_setting_reaches_the_formatter_through_every_source() {
    let temp = workspace("", "");
    let member = temp.path().join("member");
    let unsorted = "zzz = \"1\"\naaa = \"1\"";
    let sorted = "aaa = \"1\"\nzzz = \"1\"";

    assert!(formatted(&member, "Cargo.toml", &[]).contains(unsorted));

    fs::write(member.join("rust-formatter.toml"), "sort-deps = true\n").unwrap();

    assert!(formatted(&member, "Cargo.toml", &[]).contains(sorted));

    fs::remove_file(member.join("rust-formatter.toml")).unwrap();

    assert!(formatted(&member, "Cargo.toml", &["--preset", "cargo"]).contains(sorted));
}

/// A rustfmt option a repository names is read by everyone who checks it out, on
/// whatever rustfmt they have, so an option this one lacks is dropped with a
/// warning. The same option typed on the command line is still a typo, and fatal.
#[test]
fn an_unknown_rustfmt_option_is_fatal_only_when_it_was_typed() {
    needs_nightly!();

    let temp = workspace("", "");
    let member = temp.path().join("member");

    fs::write(
        member.join("rust-formatter.toml"),
        "[config]\nno_such_rustfmt_option = true\n",
    )
    .unwrap();

    let assert = formatter()
        .current_dir(&member)
        .args(["--check", "."])
        .assert()
        .success();
    let err = String::from_utf8(assert.get_output().stderr.clone()).unwrap();

    assert!(err.contains("no_such_rustfmt_option"), "{err}");
    assert!(err.contains("formatting without it"), "{err}");

    fs::remove_file(member.join("rust-formatter.toml")).unwrap();
    formatter()
        .current_dir(&member)
        .args(["--check", "--config", "no_such_rustfmt_option=true", "."])
        .assert()
        .code(2);
}

/// An edition a configuration source names describes a tree rather than a run,
/// so it ranks below each package's own `edition` and below the project's
/// `rustfmt.toml` -- where a typed `--edition` outranks both.
#[test]
fn a_configured_edition_ranks_below_the_manifest_and_the_project_config() {
    needs_nightly!();

    let temp = workspace("", "");
    let member = temp.path().join("member");

    fs::write(member.join("rust-formatter.toml"), "edition = \"2015\"\n").unwrap();

    let assert = formatter()
        .current_dir(&member)
        .args(["-v", "--check", "."])
        .assert();
    let err = String::from_utf8(assert.get_output().stderr.clone()).unwrap();

    assert!(err.contains("edition: 2015"), "{err}");

    // `package.edition` is more specific, so the file only replaces the built-in
    // default: a `.rs` file that needs 2021 still formats.
    fs::write(
        member.join("src").join("lib.rs"),
        "pub async fn f() {\n    let dyn_ = 1;\n    let _ = dyn_;\n}\n",
    )
    .unwrap();
    formatter().current_dir(&member).arg(".").assert().success();

    let assert = formatter()
        .current_dir(&member)
        .args(["-v", "--check", "--edition", "2021", "."])
        .assert();
    let err = String::from_utf8(assert.get_output().stderr.clone()).unwrap();

    assert!(err.contains("edition: 2021"), "{err}");
}

// ------------------------------------------------------------ toolchain pins

/// rustup and cargo both read `rust-toolchain.toml`, so a repository that
/// carries one has already said which toolchain its tooling should use.
#[test]
fn a_rust_toolchain_file_sets_the_toolchain() {
    let temp = workspace("", "");
    let member = temp.path().join("member");

    fs::write(
        temp.path().join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"nightly-2026-06-01\"\ncomponents = [\"rustfmt\"]\n",
    )
    .unwrap();

    let rendered = settings(&member, &[]);

    assert_eq!(
        value(&rendered, "toolchain").as_deref(),
        Some("\"nightly-2026-06-01\"")
    );
    assert!(rendered.contains("rust-toolchain.toml"), "{rendered}");
}

fn pinned_monorepo(repository: bool) -> (TempDir, std::path::PathBuf) {
    let temp = tempdir().unwrap();
    let rust = temp.path().join("rust");
    let member = rust.join("sub");

    fs::create_dir_all(member.join("src")).unwrap();
    fs::write(
        temp.path().join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"nightly-2026-06-01\"\n",
    )
    .unwrap();
    fs::write(
        rust.join("Cargo.toml"),
        "[workspace]\nmembers = [\"sub\"]\n",
    )
    .unwrap();
    fs::write(
        member.join("Cargo.toml"),
        "[package]\nname = \"sub\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(member.join("src").join("lib.rs"), "pub fn f() {}\n").unwrap();

    if repository {
        fs::create_dir(temp.path().join(".git")).unwrap();
    }

    (temp, member)
}

#[test]
fn a_pin_above_the_workspace_is_read_inside_a_repository() {
    let (_temp, member) = pinned_monorepo(true);

    assert_eq!(
        value(&settings(&member, &[]), "toolchain").as_deref(),
        Some("\"nightly-2026-06-01\"")
    );
}

#[test]
fn a_pin_above_the_workspace_is_not_read_without_a_repository() {
    let (_temp, member) = pinned_monorepo(false);

    assert_eq!(value(&settings(&member, &[]), "toolchain"), None);
}

#[test]
fn a_settings_file_in_a_shared_parent_directory_is_ignored() {
    let temp = tempdir().unwrap();
    let scratch = temp.path().join("scratch");

    fs::create_dir_all(&scratch).unwrap();
    fs::write(
        temp.path().join("rust-formatter.toml"),
        "toml-max-width = 33\n",
    )
    .unwrap();
    fs::write(
        temp.path().join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"nightly\"\n",
    )
    .unwrap();
    fs::write(scratch.join("a.toml"), "a = 1\n").unwrap();

    let rendered = settings(&scratch, &[]);

    assert_eq!(value(&rendered, "toml-max-width"), None);
    assert_eq!(value(&rendered, "toolchain"), None);
}

/// The legacy spelling is a bare channel name and is still what many
/// repositories carry.
#[test]
fn a_legacy_rust_toolchain_file_is_read_too() {
    let temp = workspace("", "");
    let member = temp.path().join("member");

    fs::write(temp.path().join("rust-toolchain"), "stable\n").unwrap();

    assert_eq!(
        value(&settings(&member, &[]), "toolchain").as_deref(),
        Some("\"stable\"")
    );
}

/// The pin is the lowest layer of the chain: it outranks the built-in default
/// and loses to every source this tool owns.
#[test]
fn every_configuration_source_outranks_the_toolchain_file() {
    let temp = workspace(
        "",
        "\n[package.metadata.rust-formatter]\ntoolchain = \"beta\"\n",
    );
    let member = temp.path().join("member");

    fs::write(
        temp.path().join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"stable\"\n",
    )
    .unwrap();

    assert_eq!(
        value(&settings(&member, &[]), "toolchain").as_deref(),
        Some("\"beta\"")
    );

    fs::write(
        member.join("rust-formatter.toml"),
        "toolchain = \"nightly\"\n",
    )
    .unwrap();

    assert_eq!(
        value(&settings(&member, &[]), "toolchain").as_deref(),
        Some("\"nightly\"")
    );

    assert_eq!(
        value(&settings(&member, &["--toolchain", "auto"]), "toolchain").as_deref(),
        Some("\"auto\"")
    );
}

#[test]
fn a_toolchain_chosen_with_a_rustup_plus_outranks_the_toolchain_file() {
    let temp = workspace("", "");
    let member = temp.path().join("member");

    fs::write(
        temp.path().join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"stable\"\n",
    )
    .unwrap();

    let assert = formatter()
        .env("RUSTUP_TOOLCHAIN", "nightly-2026-06-01")
        .env("RUSTUP_TOOLCHAIN_SOURCE", "cli")
        .current_dir(&member)
        .args(["--print-settings", "--toml-only", "."])
        .assert()
        .success();
    let rendered = String::from_utf8(assert.get_output().stdout.clone()).unwrap();

    assert_eq!(
        value(&rendered, "toolchain").as_deref(),
        Some("\"nightly-2026-06-01\"")
    );
    assert!(rendered.contains("# from: $RUSTUP_TOOLCHAIN"), "{rendered}");
}

/// `--no-config` names the file sources, and the pin is one of them.
#[test]
fn no_config_ignores_the_toolchain_file() {
    let temp = workspace("", "");
    let member = temp.path().join("member");

    fs::write(
        temp.path().join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"stable\"\n",
    )
    .unwrap();
    // Nothing set it, so nothing is rendered: the built-in default applies.
    assert_eq!(
        value(&settings(&member, &["--no-config"]), "toolchain"),
        None
    );
}

/// A file rustup would report on itself is not a second failure here.
#[test]
fn a_toolchain_file_with_no_channel_is_ignored() {
    let temp = workspace("", "");
    let member = temp.path().join("member");
    for body in ["[toolchain]\ncomponents = [\"rustfmt\"]\n", "= = =\n", "\n"] {
        fs::write(temp.path().join("rust-toolchain.toml"), body).unwrap();

        assert_eq!(value(&settings(&member, &[]), "toolchain"), None, "{body}");
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layer {
    WorkspaceMetadata,
    PackageMetadata,
    File,
    ConfigFile,
    Environment,
    CommandLine,
}

const LAYERS: [Layer; 6] = [
    Layer::WorkspaceMetadata,
    Layer::PackageMetadata,
    Layer::File,
    Layer::ConfigFile,
    Layer::Environment,
    Layer::CommandLine,
];

#[derive(Clone, Copy, Debug)]
enum Entry {
    MaxWidth(u16),
    Exclude(&'static str),
    Config(&'static str, &'static str),
    Unset(&'static str),
    Edition(&'static str),
}

#[derive(Default)]
struct Spelled {
    max_width: Option<u16>,
    excludes: Vec<&'static str>,
    config: Vec<(&'static str, &'static str)>,
    unsets: Vec<&'static str>,
    edition: Option<&'static str>,
}

impl Spelled {
    fn of(entries: &[Entry]) -> Self {
        let mut spelled = Self::default();

        for entry in entries {
            match *entry {
                Entry::MaxWidth(width) => spelled.max_width = Some(width),
                Entry::Exclude(pattern) => spelled.excludes.push(pattern),
                Entry::Config(key, value) => spelled.config.push((key, value)),
                Entry::Unset(key) => spelled.unsets.push(key),
                Entry::Edition(edition) => spelled.edition = Some(edition),
            }
        }
        spelled
    }

    fn array(items: &[&str]) -> String {
        let quoted: Vec<String> = items.iter().map(|item| format!("\"{item}\"")).collect();

        format!("[{}]", quoted.join(", "))
    }

    fn inline_config(&self) -> String {
        let pairs: Vec<String> = self
            .config
            .iter()
            .map(|(key, value)| format!("{key} = \"{value}\""))
            .collect();

        format!("{{ {} }}", pairs.join(", "))
    }

    fn table(&self) -> String {
        let mut lines = Vec::new();

        if let Some(width) = self.max_width {
            lines.push(format!("toml-max-width = {width}\n"));
        }
        if !self.excludes.is_empty() {
            lines.push(format!("exclude = {}\n", Self::array(&self.excludes)));
        }
        if !self.unsets.is_empty() {
            lines.push(format!("unset-config = {}\n", Self::array(&self.unsets)));
        }
        if let Some(edition) = self.edition {
            lines.push(format!("edition = \"{edition}\"\n"));
        }
        if !self.config.is_empty() {
            lines.push(format!("config = {}\n", self.inline_config()));
        }
        lines.concat()
    }

    fn variables(&self) -> Vec<(&'static str, String)> {
        let mut variables = Vec::new();

        if let Some(width) = self.max_width {
            variables.push(("RUST_FORMATTER_TOML_MAX_WIDTH", width.to_string()));
        }
        if !self.excludes.is_empty() {
            variables.push(("RUST_FORMATTER_EXCLUDE", Self::array(&self.excludes)));
        }
        if !self.unsets.is_empty() {
            variables.push(("RUST_FORMATTER_UNSET_CONFIG", Self::array(&self.unsets)));
        }
        if let Some(edition) = self.edition {
            variables.push(("RUST_FORMATTER_EDITION", edition.to_string()));
        }
        if !self.config.is_empty() {
            variables.push(("RUST_FORMATTER_CONFIG", self.inline_config()));
        }
        variables
    }

    fn args(&self) -> Vec<String> {
        let mut args = Vec::new();

        if let Some(width) = self.max_width {
            args.push(format!("--toml-max-width={width}"));
        }
        args.extend(
            self.excludes
                .iter()
                .map(|pattern| format!("--exclude={pattern}")),
        );
        args.extend(
            self.unsets
                .iter()
                .map(|key| format!("--unset-config={key}")),
        );
        if let Some(edition) = self.edition {
            args.push(format!("--edition={edition}"));
        }
        args.extend(
            self.config
                .iter()
                .map(|(key, value)| format!("--config={key}={value}")),
        );
        args
    }
}

struct Layered {
    root: TempDir,
    home: TempDir,
    variables: Vec<(&'static str, String)>,
    args: Vec<String>,
}

impl Layered {
    fn new(layers: &[(Layer, &[Entry])]) -> Self {
        let root = tempdir().unwrap();
        let home = tempdir().unwrap();
        let member = root.path().join("member");

        let mut workspace_table = String::new();
        let mut package_table = String::new();
        let mut variables = Vec::new();
        let mut args = Vec::new();

        fs::create_dir_all(&member).unwrap();
        fs::write(member.join("loose.toml"), "key = 1\n").unwrap();
        for (layer, entries) in layers {
            let spelled = Spelled::of(entries);

            match layer {
                Layer::WorkspaceMetadata => {
                    workspace_table =
                        format!("\n[workspace.metadata.rust-formatter]\n{}", spelled.table());
                }
                Layer::PackageMetadata => {
                    package_table =
                        format!("\n[package.metadata.rust-formatter]\n{}", spelled.table());
                }
                Layer::File => {
                    fs::write(member.join("rust-formatter.toml"), spelled.table()).unwrap();
                }
                Layer::ConfigFile => {
                    let path = root.path().join("override.toml");

                    fs::write(&path, spelled.table()).unwrap();
                    args.push(format!("--config-file={}", path.display()));
                }
                Layer::Environment => variables = spelled.variables(),
                Layer::CommandLine => args.extend(spelled.args()),
            }
        }
        fs::write(
            root.path().join("Cargo.toml"),
            format!("[workspace]\nmembers = [\"member\"]\n{workspace_table}"),
        )
        .unwrap();
        fs::write(
            member.join("Cargo.toml"),
            format!("[package]\nname = \"member\"\nversion = \"0.1.0\"\n{package_table}"),
        )
        .unwrap();

        Self {
            root,
            home,
            variables,
            args,
        }
    }

    fn root(&self) -> std::path::PathBuf {
        fs::canonicalize(self.root.path()).unwrap()
    }

    fn member(&self) -> std::path::PathBuf {
        self.root().join("member")
    }

    fn command(&self, run: &[&str]) -> std::process::Output {
        let home = self.home.path();
        let mut cmd = Command::cargo_bin("rust-formatter").unwrap();

        cmd.env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("CARGO_HOME", home.join("cargo"))
            .env("RUST_FORMATTER_CACHE_DIR", cache_dir())
            .envs(self.variables.iter().map(|(name, value)| (*name, value)))
            .current_dir(self.member())
            .args(run)
            .args(&self.args)
            .arg("loose.toml");
        cmd.output().unwrap()
    }

    fn print_settings(&self) -> serde_json::Value {
        let output = self.command(&["--print-settings", "--message-format=json", "--toml-only"]);
        let stdout = String::from_utf8(output.stdout).unwrap();

        assert_eq!(
            output.status.code(),
            Some(0),
            "{stdout}{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_str(&stdout).unwrap()
    }

    fn verbose_line(&self, label: &str) -> String {
        let output = self.command(&["-v", "--check", "--toml-only"]);
        let stderr = String::from_utf8(output.stderr).unwrap();
        let prefix = format!("{label}: ");

        assert!(matches!(output.status.code(), Some(0 | 1)), "{stderr}");
        stderr
            .lines()
            .find_map(|line| line.strip_prefix(&prefix))
            .unwrap_or_else(|| panic!("no `{label}` line in {stderr}"))
            .to_string()
    }

    fn label(&self, layer: Layer, variable: &str) -> String {
        match layer {
            Layer::WorkspaceMetadata => format!(
                "[workspace.metadata.rust-formatter] in {}",
                self.root().join("Cargo.toml").display()
            ),
            Layer::PackageMetadata => format!(
                "[package.metadata.rust-formatter] in {}",
                self.member().join("Cargo.toml").display()
            ),
            Layer::File => self
                .member()
                .join("rust-formatter.toml")
                .display()
                .to_string(),
            Layer::ConfigFile => self.root().join("override.toml").display().to_string(),
            Layer::Environment => format!("${variable}"),
            Layer::CommandLine => "command line".to_string(),
        }
    }
}

fn layer_pairs() -> impl Iterator<Item = (Layer, Layer)> {
    LAYERS.iter().enumerate().flat_map(|(index, lower)| {
        LAYERS[index + 1..]
            .iter()
            .map(move |upper| (*lower, *upper))
    })
}

const LOWER: &[Entry] = &[
    Entry::MaxWidth(70),
    Entry::Exclude("lower/**"),
    Entry::Config("imports_granularity", "Item"),
    Entry::Config("imports_layout", "Vertical"),
    Entry::Config("group_imports", "One"),
    Entry::Unset("hex_literal_case"),
];

const UPPER: &[Entry] = &[
    Entry::MaxWidth(90),
    Entry::Exclude("upper/**"),
    Entry::Config("imports_granularity", "Module"),
    Entry::Config("hex_literal_case", "Upper"),
    Entry::Unset("group_imports"),
];

#[test]
fn every_layer_pair_ranks_a_scalar_a_list_and_a_map_key_with_their_sources() {
    for (lower, upper) in layer_pairs() {
        let layered = Layered::new(&[(lower, LOWER), (upper, UPPER)]);
        let pair = format!("{lower:?} under {upper:?}");

        let printed = layered.print_settings();
        let settings = &printed["settings"];
        let layers = &printed["layers"];
        let config_sources = &printed["config-sources"];

        assert_eq!(settings["toml-max-width"], 90, "{pair}");
        assert_eq!(
            printed["sources"]["toml-max-width"],
            layered.label(upper, "RUST_FORMATTER_TOML_MAX_WIDTH"),
            "{pair}"
        );

        assert_eq!(
            settings["exclude"],
            serde_json::json!(["lower/**", "upper/**"]),
            "{pair}"
        );
        assert_eq!(
            layers["exclude"],
            serde_json::json!([
                layered.label(lower, "RUST_FORMATTER_EXCLUDE"),
                layered.label(upper, "RUST_FORMATTER_EXCLUDE"),
            ]),
            "{pair}"
        );

        assert_eq!(
            settings["config"]["imports_granularity"], "Module",
            "{pair}"
        );
        assert_eq!(settings["config"]["imports_layout"], "Vertical", "{pair}");
        assert_eq!(
            config_sources["imports_granularity"],
            layered.label(upper, "RUST_FORMATTER_CONFIG"),
            "{pair}"
        );
        assert_eq!(
            config_sources["imports_layout"],
            layered.label(lower, "RUST_FORMATTER_CONFIG"),
            "{pair}"
        );
    }
}

#[test]
fn every_layer_pair_lets_an_unset_drop_only_what_ranks_at_or_below_it() {
    for (lower, upper) in layer_pairs() {
        let layered = Layered::new(&[(lower, LOWER), (upper, UPPER)]);

        assert_eq!(
            layered.verbose_line("config"),
            "hex_literal_case=Upper,imports_granularity=Module,imports_layout=Vertical",
            "{lower:?} under {upper:?}"
        );
    }
}

#[test]
fn every_layer_pair_ranks_the_two_edition_spellings() {
    for (lower, upper) in layer_pairs() {
        let pair = format!("{lower:?} under {upper:?}");

        let config_over_top_level = Layered::new(&[
            (lower, &[Entry::Edition("2018")]),
            (upper, &[Entry::Config("edition", "2015")]),
        ]);
        let top_level_over_config = Layered::new(&[
            (lower, &[Entry::Config("edition", "2015")]),
            (upper, &[Entry::Edition("2018")]),
        ]);

        assert_eq!(
            config_over_top_level.verbose_line("edition"),
            "2015",
            "{pair}"
        );
        assert_eq!(
            top_level_over_config.verbose_line("edition"),
            "2018",
            "{pair}"
        );
    }
}

#[test]
fn an_unset_drops_what_its_own_layer_set() {
    for layer in LAYERS {
        let layered = Layered::new(&[(
            layer,
            &[
                Entry::Config("group_imports", "One"),
                Entry::Unset("group_imports"),
            ],
        )]);

        assert_eq!(
            layered.verbose_line("config"),
            "imports_granularity=Crate",
            "{layer:?}"
        );
    }
}

#[test]
fn both_edition_spellings_from_one_file_apply_the_top_level_one() {
    let layered = Layered::new(&[(
        Layer::File,
        &[Entry::Edition("2018"), Entry::Config("edition", "2015")],
    )]);

    assert_eq!(layered.verbose_line("edition"), "2018");
}

#[test]
fn a_typed_preset_outranks_a_file_and_a_metadata_toolchain_outranks_rustup() {
    let layered = Layered::new(&[(Layer::File, &[Entry::MaxWidth(70)])]);
    let output = layered.command(&[
        "--print-settings",
        "--message-format=json",
        "--preset=narrow-tabs",
    ]);
    let printed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();

    assert_eq!(printed["settings"]["toml-max-width"], 60);
    assert_eq!(printed["sources"]["toml-max-width"], "preset narrow-tabs");

    let temp = workspace(
        "",
        "\n[package.metadata.rust-formatter]\ntoolchain = \"beta\"\n",
    );
    let member = temp.path().join("member");

    fs::write(
        temp.path().join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"stable\"\n",
    )
    .unwrap();

    let assert = formatter()
        .env("RUSTUP_TOOLCHAIN", "nightly-2026-06-01")
        .env("RUSTUP_TOOLCHAIN_SOURCE", "cli")
        .current_dir(&member)
        .args(["--print-settings", "--toml-only", "."])
        .assert()
        .success();
    let rendered = String::from_utf8(assert.get_output().stdout.clone()).unwrap();

    assert_eq!(value(&rendered, "toolchain").as_deref(), Some("\"beta\""));
}

#[test]
fn a_typed_array_option_is_printed_as_an_array() {
    let layered = Layered::new(&[(Layer::CommandLine, &[])]);
    let output = layered.command(&[
        "--print-settings",
        "--message-format=json",
        "--config=ignore=[\"generated/**\", \"vendor/**\"]",
    ]);
    let printed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();

    assert_eq!(
        printed["settings"]["config"]["ignore"],
        serde_json::json!(["generated/**", "vendor/**"])
    );
}
