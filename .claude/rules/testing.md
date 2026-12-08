---
paths:
  - tests/**
  - xtask/**
  - fuzz/**
  - benches/**
  - Justfile
---

# Testing

- Tests run under cargo-nextest, one process per test: no test may rely on state another left. Doc
  tests run separately with `cargo test --doc`.
- Integration binaries share `tests/support/` via `mod support;` (each binary compiles it, hence
  its `#![allow(dead_code, ...)]`). Rust-driving tests start with `needs_nightly!()` or
  `needs_stable!()` (import both the macro and `nightly_available`/`stable_available`), which prints
  `SKIP:` and returns when rustup has no such rustfmt. `cargo xtask no-toolchain` proves every
  binary skips rather than fails without one.
- Goldens: inputs are `tests/fixtures/*.toml.in` (and `tests/fixtures/rust/`, `encoding/`),
  expected outputs under `tests/expected/<lang>/<preset>/`. `support::golden::check` compares
  bytes; `UPDATE_EXPECT=1` rewrites them. The diff of a regenerated golden is the review.
- `tests/fixtures/encoding/**` and `tests/expected/encoding/**` are `-text` in `.gitattributes`:
  they pin BOM/CRLF/lone-CR bytes, so never let an editor or `eol` rule normalize them.
- `property_tests.rs` checks the TOML guarantees over generated documents (`support::generator`)
  under every preset and random styles (`arb_style`). `RUST_FORMATTER_PROPTEST_CASES` raises the
  default 256 cases. Regressions are committed in `property_tests.proptest-regressions`.
- `doc_tests.rs` executes every fenced `toml` block in `README.md` and `docs/*.md`. Each fence
  carries `rf:fixed-point [flags]`, `rf:fixed-point-parts [flags]`, `rf:before-after`, or
  `rf:skip <reason>`; an unannotated block fails. It also asserts `docs/ROADMAP.md` exists
  (`the_roadmap_is_kept`).
- `corpus_tests.rs` and the `#[ignore]`d sweeps read `~/.cargo/registry`; `cargo xtask corpus`
  diffs the working tree against a git ref over a registry sample, then checks idempotence. Its
  work tree defaults to `~/.cache/rust-formatter-corpus`, outside any cargo project and off tmpfs.
- `fuzz/` is its own workspace (not a member) so `libfuzzer-sys` and nightly flags stay out of
  ordinary builds; `cargo xtask fuzz` seeds it from `tests/fixtures`.
- A roadmap entry is done only when its regression test exists and fails on the old code.
