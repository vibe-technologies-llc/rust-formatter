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
