# Testing

Tests, oracles, generators and fuzzing that would not catch the bugs that matter. Found by the audit
of 2026-12-07 at `dd65393`. Missing regression tests for a specific bug live with that bug in
[BUGS.md](BUGS.md); this file holds what is wrong with the test machinery itself. See
[ROADMAP.md](ROADMAP.md) for the entry format.

## Oracles and generators

- [architect] **The TOML generator cannot produce the shapes where the known bugs live, and its
  oracles are relaxed or anchored to toml_edit** (medium)
  - Where: `tests/support/generator.rs:129-137` (`InlineEntry.key` is one key, never a path),
    `:190-279` (`push_array`, `push_inline`), `:14-29` (`KEY_POOL`), `:63-71` (`COMMENT_POOL`),
    `:947-1005` (`arb_style`; `cargo_conventions` hard-wired off); `tests/support/styles.rs:30-61`
    (`reorders()`); `tests/support/comments.rs:23`, `:40-48`; `tests/property_tests.rs:31`, `:78-104`;
    `tests/corpus_tests.rs:57`, `:123`, `:133`; `fuzz/fuzz_targets/format_toml.rs:54-90`.
  - What goes wrong: none of the comment-loss, re-bracing, width or region bugs in BUGS.md can be
    generated, so proptest passes at any case count and `just test-deep` gives false assurance.
    - The generator writes no comment after a value, after a comma, before `]`/`}` or after a nested
      container's closing bracket. It writes no dotted key inside braces, no cargo table names and no
      non-ASCII whitespace.
    - `reorders()` is true whenever any of eight sort flags is drawn (255 of 256 generated styles),
      which switches the comment and spelling oracles to multisets even when no flag can move
      anything in a generated document.
    - The region oracles compare `regions(baseline)` with the output, where `baseline` is
      toml_edit's regrouped text, so lines moved out of `# fmt: off` by the regroup are invisible.
    - `comments()` uses `str::trim`, so NBSP loss passes, and comments are a flat ordered list with
      no anchor to a key.
    - `--cargo-conventions` is outside every generative and golden check.
  - Fix: add trailing, after-comma and after-close comments, dotted paths inside braces, cargo-shaped
    names and Unicode-whitespace comment bodies. Relax per document, not per flag. Compare regions
    against the source when it has markers. Trim only ASCII whitespace in the comment oracle. Add a
    cargo-conventions property. Add a coverage test that each shape appears in N draws.
  - Done when: run against the code at `dd65393`, the property test finds the comment-loss,
    re-bracing and region bugs from BUGS.md.

- [architect] **The Rust passes have no fuzz or property layer, and the skip and comment oracles are
  weak** (medium)
  - Where: `fuzz/fuzz_targets/` (TOML only); `src/rust_pass/mod.rs:10-22`;
    `tests/fixtures/rust/skip/` (every `#[rustfmt::skip]` is on a `const` or `fn` item);
    `tests/support/rust_comments.rs:52-60`, `:95-106`, `:138-143`, `:411-451` (`item_end` stops
    before `else`); `tests/support/snippets.rs:137-159`.
  - What goes wrong: the paragraph pass editing inside a skipped statement is untested at every
    layer. The comment fingerprint strips the `///`/`//!`/`//` marker and punctuation, so a doc
    comment turned into a plain one passes.
  - Fix: add skip fixtures on statements and expressions (call, method chain, `match`,
    `if`/`else`, loop, macro) with multi-statement bodies; make `item_end` follow `else`; keep the
    marker kind in the fingerprint; add a `rust_pass::apply` fuzz target and proptest with
    idempotence, token-stream-equal-modulo-attribute-order and skip-region-identical oracles.
  - Done when: the new layer finds the `#[rustfmt::skip]` paragraph bug in BUGS.md on the code at
    `dd65393`.

- [builder] **The fuzz harness hard-codes the preset count** (low)
  - Where: `fuzz/fuzz_targets/format_toml.rs:37` (`% 7`, `expect("seven presets")`),
    `xtask/src/corpus.rs:18`, `tests/support/styles.rs:73` (`PROFILES: [&str; 7]`).
  - What goes wrong: adding or removing a preset without editing three lists silently skips or
    mis-indexes styles. Only named presets are fuzzed, never style-field combinations, and there is
    no dictionary.
  - Fix: derive the modulus from `profiles().len()`, seed xtask from the same list, and decode style
    fields from fuzz bytes.
  - Done when: one list of presets drives all three.

## Isolation and silent skips

- [builder] **Skipped tests report as passes** (medium)
  - Where: `tests/support/toolchain.rs:12-56` (`needs_nightly!`/`needs_stable!` print SKIP and
    return), about 130 call sites; `tests/integration_tests.rs:2067-2075` (`available_toolchains()`
    empty means loops that assert nothing); `tests/selection_tests.rs:45-65` (`git_repo` returns
    false when `git commit` fails, for example under `commit.gpgsign`); `tests/watch_tests.rs:36-43`;
    `tests/hook_tests.rs:106-116`; `tests/full_versions_tests.rs:119` (about 30 tests gated on nightly
    though they only read `Cargo.toml`); `tests/encoding_tests.rs:152-155`, `:182-185`;
    `tests/support/golden.rs:8-10` (`UPDATE_EXPECT=false` regenerates goldens);
    `tests/corpus_tests.rs:297-305`.
  - What goes wrong: a nightly without rustfmt, a broken rustup, a global `commit.gpgsign` or a stray
    `Cargo.toml` above `$TMPDIR` turns whole suites green while nothing ran. nextest hides the SKIP
    lines of passing tests.
  - Fix: one environment switch, set by `just all`, that makes every skip panic; commit in fixtures
    with `-c commit.gpgsign=false -c core.hooksPath=/dev/null`; run full-versions tests with
    `--toml-only` and drop their nightly gate; accept only `1`/`true` for `UPDATE_EXPECT`; fail the
    ignored sweeps when they find no files.
  - Done when: `just all` on a machine without nightly rustfmt fails instead of passing.

- [builder] **Tests inherit the developer's environment** (medium)
  - Where: `tests/selection_tests.rs:15-20`, `tests/output_tests.rs:20-25`,
    `tests/integration_tests.rs:2023-2028` and the bare `Command::cargo_bin` calls at
    `tests/integration_tests.rs:1332-2002`; `tests/full_versions_tests.rs:97-107`, `:757-882`;
    `tests/hook_tests.rs:58-67`, `:449-485`; `tests/cli_conflicts_tests.rs:28-98`.
  - What goes wrong:
    - Nothing clears `RUST_FORMATTER_*`, `HOME`, `XDG_*`, `CARGO_HOME`, the lowercase proxy variables
      or `GIT_DIR`/`GIT_INDEX_FILE`/`GIT_WORK_TREE`. A user rustfmt config, an exported setting or an
      `http_proxy` changes results.
    - Seventeen integration tests write the developer's real cache.
    - Run from a git hook, `git add` in a fixture can stage into the real index.
    - The "hook uses its fallback path" test runs whatever `rust-formatter` is on `PATH`.
    - Refusal tests run in the repository root, so a loosened validation would format the repository
      and query the real crates.io.
  - Fix: one helper per suite that does `env_clear()`, re-adds `PATH`, and points `HOME`, `XDG_*`,
    `CARGO_HOME` and the cache variables at a per-test tempdir. Strip `GIT_*`, set
    `GIT_CONFIG_GLOBAL=/dev/null`, give the hook test a minimal `PATH`, and run refusal tests in a
    tempdir with the loopback registry URL.
  - Done when: the suites pass with `RUST_FORMATTER_EXCLUDE='**'`, `http_proxy=http://127.0.0.1:9`
    and a `~/.config/rustfmt/rustfmt.toml` with `max_width = 20` all set.

## Coverage gaps

- [builder] **`--since` is never shown to leave an unchanged file alone** (medium)
  - Where: `tests/selection_tests.rs:282-311` (`--since HEAD~2` includes the "unchanged" commit,
    which is never asserted: `let _ = unchanged;`).
  - What goes wrong: `--since` degrading to "format the whole repository" passes every test.
    There is also no git-scope test with deleted or renamed staged paths, names with spaces,
    non-ASCII or newlines, or relative `--files-from` entries (the shape pre-commit passes).
  - Fix: commit a dirty file at or before the ref and assert it stays dirty; add the path-shape and
    rename/delete cases.
  - Done when: a `--since` that ignores its ref fails the suite.

- [builder] **Settings precedence is tested for single layer pairs only** (medium)
  - Where: `tests/config_tests.rs:24-310`, `:578-610`; `tests/cli_surface_tests.rs:463-490`.
  - What goes wrong: no test covers `unset-config` across layers, a typed `--config edition=` against
    a configured `edition`, the `[config]` map merged key by key, env lists against file lists, a
    valued flag over a file, a CLI `--preset` over a file key, `RUSTUP_TOOLCHAIN` against metadata,
    or any malformed env value. Both precedence bugs in BUGS.md pass untouched.
  - Fix: a table-driven test over (layer A, layer B) pairs for one scalar, one list, one map key and
    one unset, asserting value and provenance through `--print-settings`; env-shape cases for empty,
    bare word, bad number and out of range.
  - Done when: the matrix fails on the code at `dd65393` for the two precedence bugs.

## Tests that cannot fail for their stated reason

- [builder] **Tautological, racy and root-sensitive tests** (low)
  - Where:
    - `tests/exit_codes.rs:197-225`: compares the library with itself, and has a dead `temp`.
    - `tests/cli_surface_tests.rs:1041-1065`: `assert!(store.exists())` is satisfied by the
      following `--check` run.
    - `tests/full_versions_tests.rs:1131-1145` and `tests/cli_conflicts_tests.rs:88-98`: assert only
      failure or exit 2.
    - `tests/full_versions_tests.rs:747-780`: the cleartext guard test cannot tell the guard from a
      network failure.
    - `tests/full_versions_tests.rs:825`: has a dead `let _ = before;`.
    - `tests/watch_tests.rs:111-150`: the negative assertion is racy and stderr is discarded.
    - `tests/integration_tests.rs:1356-1414`: fail-fast counts depend on scheduling.
    - `tests/integration_tests.rs:1121-1151` and `:1738-1777`: `chmod 000` tests fail as root.
  - Fix: assert literal codes and error fragments; assert the guard's own message; wait on a sentinel
    save before the watch negative check and keep stderr; make fail-fast deterministic with a slow
    rustfmt shim; probe readability and skip as root, as `:2311-2314` already does.
  - Done when: each listed test fails when the behaviour it names is removed.
