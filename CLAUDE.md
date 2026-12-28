# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

`rust-formatter` formats Rust and TOML. Rust goes through a `rustfmt` it resolves and drives with
`--config` flags (never a written `rustfmt.toml`, never a toolchain change), followed by its own
post-pass over the output. TOML is formatted in-process on `toml_edit`, with no toolchain at all.
Opt-in `--full-versions` completes `Cargo.toml` requirements from the crates.io sparse index.

One package (`src/lib.rs` + two thin binaries: `rust-formatter` and `cargo-rust-formatter`), a
workspace member `xtask/`, and `fuzz/` as its own separate workspace. Edition 2024,
`unsafe_code = "forbid"`, clippy `pedantic` at deny. Not published on crates.io.

## Commands

`just all` is what has to pass before a change goes in. It needs `just` and `cargo-nextest`.
`.github/workflows/ci.yml` runs it on every push to `master` and every pull request, followed by
`just test-no-toolchain`, and lints `fuzz/` in a second job. Its actions are pinned to commit SHAs.

| Task | Command |
| --- | --- |
| Tests (no doctests) | `cargo nextest run --locked` |
| Doctests | `cargo test --locked --doc` |
| One test | `cargo nextest run --locked -E 'test(name_substring)'` or `--test toml_style_tests name` |
| Lint | `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` |
| Format check on its own tree | `cargo run --locked -- --check .` (`just check-self`) |
| Regenerate goldens | `just update-expect` (`UPDATE_EXPECT=1 cargo nextest run --locked`), then read the diff |
| Registry sweeps (`#[ignore]`d) | `just test-ignored` |
| Deep proptest | `just test-deep 20000` |
| Prove suites skip without rustfmt | `just test-no-toolchain` (`cargo xtask no-toolchain`) |
| Differential corpus sweep vs a git ref | `just corpus` / `just corpus-toml` (`cargo xtask corpus --help`) |
| Fuzz | `just fuzz 300` or `just fuzz 300 rust-pass` (cargo-fuzz + nightly) |
| Benches | `cargo bench --locked` |

Tests that drive Rust formatting need a nightly rustfmt (`rustup toolchain install nightly
--component rustfmt`); without it they print `SKIP:` and pass, except under
`RUST_FORMATTER_REQUIRE_TOOLCHAINS=1`, which every `just` recipe sets and which turns each skip into
a failure.

## Architecture

The binary is `cli::main` → `lib::run`. The pipeline, by module:

1. **`cli.rs`** parses flags (clap derive) and overlays them on **`settings.rs`**, which resolves
   the layered configuration (defaults, `rust-toolchain.toml`, `[workspace|package.metadata.
   rust-formatter]`, `rust-formatter.toml`, `--config-file`, `RUST_FORMATTER_*`, flags) into a
   `runner::FormatterOptions`. Subcommands (`completions`, `man`, `hook`) read no settings.
2. **`selection.rs`** turns paths, `--files-from`, or a **`git.rs`** scope (`--staged`, `--since`)
   into a `Plan` of `detector::TargetKind`s (workspace, crate, directory, loose file), filtered by
   `Selector` (include/exclude globs, gitignore, TOML skips, languages). **`staged.rs`** takes the
   paths whose working copy drifted from the index out of a `--staged --check`/`--restage` plan
   and judges or re-indexes their staged blob instead.
3. **`runner.rs`** owns the run: resolves rustfmt once via **`toolchain.rs`** /
   **`toolchain_file.rs`** and probes its capabilities, builds jobs for **`pool.rs`** (one queue
   for both languages, heaviest first), consults **`cache.rs`**, drives rustfmt in argv-budgeted
   chunks to a fixed point, then applies **`rust_pass/`** (attribute ordering, statement
   paragraphs). TOML files go to **`toml_fmt.rs`**. `config.rs` builds the rustfmt `--config`
   string; `rustfmt_config.rs` discovers and materializes a project's own `rustfmt.toml`.
4. **`toml_fmt.rs`** with its helpers `toml_directive` (`# fmt: off` regions), `toml_sort`,
   `toml_width`, `toml_align`, `toml_scan`, `version_sort`, styled by `toml_style::TomlStyle`;
   `toml_lint.rs` reports TOML-1.1-only syntax. `versions.rs` / `registry.rs` /
   `registry_http.rs` / `semver.rs` / `cargo_config.rs` serve `--full-versions`.
5. **`report.rs`** renders the human summary, diffs and the JSON envelope; **`output.rs`**
   (`Streams`) separates the product (stdout) from commentary (stderr). **`error.rs`** is the one
   `Error` enum. **`watch.rs`** re-runs the whole run on debounced events; **`hook.rs`** writes
   the git pre-commit hook.

Exit codes everywhere: `0` clean or formatted, `1` `--check`/`--list-different` found work, `2`
an error. A selection the caller narrowed that matches nothing is `0`.

## Rules

The design lives in `.claude/rules/`, each file loaded when its code is in play.

| File | Covers |
| --- | --- |
| [errors.md](.claude/rules/errors.md) | The `Error` enum, diagnostic codes, exit codes |
| [settings.md](.claude/rules/settings.md) | Layered configuration, presets, adding a setting, the cache key |
| [rustfmt.md](.claude/rules/rustfmt.md) | Toolchain resolution, how rustfmt is driven, the Rust post-pass |
| [toml.md](.claude/rules/toml.md) | The TOML formatter's guarantees and pass order |
| [selection.md](.claude/rules/selection.md) | Target detection, walking, git scopes, watch |
| [versions.md](.claude/rules/versions.md) | `--full-versions`, the registry client, network behaviour |
| [output.md](.claude/rules/output.md) | Streams, reports, the JSON envelope, stdin and editors |
| [testing.md](.claude/rules/testing.md) | Test suites, goldens, doc-example checks, xtask, fuzz |
| [docs.md](.claude/rules/docs.md) | `README.md`, `docs/` and the roadmap |

User-facing reference lives in `README.md` and `docs/` (`configuration.md`, `toml-style.md`,
`versions.md`, `editors.md`). Open work lives in `docs/ROADMAP.md` and the files it indexes
(one per kind of work, listed there); read it before starting new work.
