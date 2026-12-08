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

- [architect] **The Rust passes have no fuzz or property layer, and the comment oracle is weak**
  (medium)
  - Where: `fuzz/fuzz_targets/` (TOML only); `src/rust_pass/mod.rs:10-22`;
    `tests/support/rust_comments.rs:52-60`, `:95-106`, `:138-143`; `tests/support/snippets.rs:137-159`.
  - What goes wrong: the post-pass is checked only by fixtures, so a statement shape no fixture
    holds is untested. The comment fingerprint strips the `///`/`//!`/`//` marker and punctuation,
    so a doc comment turned into a plain one passes.
  - Fix: keep the marker kind in the fingerprint; add a `rust_pass::apply` fuzz target and proptest
    with idempotence, token-stream-equal-modulo-attribute-order and skip-region-identical oracles.
  - Done when: the new layer finds the `#[rustfmt::skip]` paragraph bug (fixed in `a12d8fe`) when
    that fix is reverted.

- [builder] **The fuzz harness hard-codes the preset count** (low)
  - Where: `fuzz/fuzz_targets/format_toml.rs:37` (`% 7`, `expect("seven presets")`),
    `xtask/src/corpus.rs:18`, `tests/support/styles.rs:73` (`PROFILES: [&str; 7]`).
  - What goes wrong: adding or removing a preset without editing three lists silently skips or
    mis-indexes styles. Only named presets are fuzzed, never style-field combinations, and there is
    no dictionary.
  - Fix: derive the modulus from `profiles().len()`, seed xtask from the same list, and decode style
    fields from fuzz bytes.
  - Done when: one list of presets drives all three.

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
