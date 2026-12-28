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
- Integration binaries share `tests/support/` via `mod support;`, or by naming the files they need
  with `#[path = "support/<file>.rs"]` (each binary compiles it, hence its `#![allow(dead_code,
  ...)]`). Rust-driving tests start with `needs_nightly!()` or `needs_stable!()` (import both the
  macro and `nightly_available`/`stable_available`), which prints `SKIP:` and returns when rustup
  has no such rustfmt. `cargo xtask no-toolchain` proves every binary skips rather than fails
  without one. It hides `rustup` and `rustfmt` only: the running `cargo` is linked into its shim
  directory, so the result does not depend on a system-wide cargo in `/usr/bin`.
- `RUST_FORMATTER_REQUIRE_TOOLCHAINS=1` (or `true`) turns every skip into a panic: an unavailable
  rustfmt in `nightly_available`/`stable_available`, and every `toolchain::skip(reason)` (no git, a
  Cargo project above `$TMPDIR`, no filesystem watcher, permissions not enforced). The `Justfile`
  exports it, so `just all` fails on a machine that would otherwise run nothing; `no-toolchain`
  removes it from the test binaries' environment. A new skip goes through `toolchain::skip`, never
  a bare `eprintln!("SKIP")`. The `#[ignore]`d registry sweeps assert that they found files.
- Every spawned binary and every fixture `git` goes through `support/isolation.rs`
  (`isolation::formatter()`, `subcommand_binary()`, `binary(name)`, `git()`, `quiet_git()`,
  `command(program)`). It clears the environment, passes `PATH` and `TMPDIR`, keeps the real
  `RUSTUP_HOME` so rustup still resolves, points `HOME`, `XDG_*` and `CARGO_HOME` at one
  per-process sandbox directory, sets the formatter's cache variables into it, aims
  `RUST_FORMATTER_CRATES_IO_URL` at a closed loopback port so no test reaches the real registry,
  sets `GIT_CONFIG_GLOBAL=/dev/null` and `GIT_CONFIG_NOSYSTEM=1`, and runs in an empty `work`
  directory. A test that needs more sets it on the returned command; a test that needs less (the
  default registry) removes it. Never `Command::cargo_bin` or a bare `Command::new("git")` in a test.
  `--full-versions` tests run with `--toml-only` and need no toolchain.
- Snippet fixtures (`tests/fixtures/rust/**/*.rs.in`) open with `// @key: value` directives
  (`presets`, `config`, `edition`, `style-edition`, `range`, `stdin-filepath`, `assert`), stripped
  before rustfmt sees the file; an unknown key fails the suite. By default a snippet runs under
  every Rust preset and must be a fixed point, keep its comment fingerprint and keep its skip
  regions; `@assert: no-...` opts one out.
- Goldens: inputs are `tests/fixtures/*.toml.in` (and `tests/fixtures/rust/`, `encoding/`),
  expected outputs under `tests/expected/<lang>/<preset>/`. `support::golden::check` compares
  bytes; `UPDATE_EXPECT=1` (or `true`, nothing else) rewrites them. The diff of a regenerated golden is the review.
- `tests/fixtures/encoding/**` and `tests/expected/encoding/**` are `-text` in `.gitattributes`:
  they pin BOM/CRLF/lone-CR bytes, so never let an editor or `eol` rule normalize them.
- `property_tests.rs` checks the TOML guarantees over generated documents (`support::generator`)
  under every preset, random styles (`arb_style`, `--cargo-conventions` included) and a
  `--cargo-conventions` property. `RUST_FORMATTER_PROPTEST_CASES` raises the default 256 cases
  (`support::proptest_config`, shared by every proptest file). Regressions are committed in
  `<suite>.proptest-regressions`.
- `support::oracle::check` is the one statement of the six guarantees; the property, corpus and fuzz
  suites all call it. It formats the source, compares regions against the source and, where
  `regroup_moves_a_region` holds, requires the source back as written. Under `--cargo-conventions`
  both sides go through `collapse_version_tables` first, so only the documented rewrite is forgiven.
- Relaxation is per document, not per flag: `Movement::between` reads off the value trees whether
  keys or array elements actually moved, and only then do the comment and spelling views become
  sorted (spellings stay keyed by path, with array indices erased when arrays moved). On top of
  the comment list, `comments::anchors_survive` ties every comment to the entry it trails or
  introduces and requires a matching output comment on a related path (prefix either way). A
  detached block, a comment that ends its container, a comment on a lone comma line and (with
  directives on) any comment inside a `fmt: off` region are anchored loosely on the source side:
  a region's lines stay where they are while the entries below its `fmt: on` are sorted, and
  `regions_survive` already holds them byte for byte. The region scanner reads raw bytes rather
  than reusing `toml_directive`, so it cannot share the implementation's idea of a marker. The comment oracle trims only spaces and tabs.
- The generator writes comments after a value, after a comma, before a closing bracket and after a
  nested container, dotted keys inside braces, cargo-shaped tables (dependencies with
  `{ version = .. }` entries, `[package]`, `[features]`, `[[bin]]`, ...) and comments with
  Unicode-whitespace edges. `every_bug_shape_appears_in_generated_documents` fails when a shape
  (`generator::Shape`) gets rare. Shapes that hit an open bug are kept out of the default run by an
  `avoid_open_bug*` function (in the generator or in `property_tests.rs`), each paired with an
  `#[ignore]`d regression test; delete both when the bug is fixed.
- `rust_pass_properties.rs` checks `rust_pass::apply` (public for this) over rustfmt-shaped source
  from `support::rust_generator`, every `Pass` setting, and every Rust golden. The oracles live in
  `support::rust_pass_oracle::check`, shared with the `rust_pass` fuzz target: unparseable input
  comes back untouched, the output still parses, the token stream is equal modulo attribute order
  (runs of order-free attributes and the lists of `derive` and lint attributes compare as sets; a
  doc comment, `cfg` or any other attribute is a fixed point), the comment list (marker and body) is
  identical, the `#[rustfmt::skip]` regions are byte-identical, and a second pass changes nothing.
  `check_with` takes any transform, which is how each oracle is shown to bite. Reverting the
  `visit_stmt` override in `paragraphs.rs` fails the property, the goldens test and the fixture
  shapes.
- `support::rust_comments` is written against raw bytes, not rustc's lexer. A comment keeps its
  marker kind (`Marker::Plain`, `OuterDoc`, `InnerDoc`; `////` and `/***` are plain), so the
  fingerprint the snippet suite compares groups consecutive comments of one kind and catches a doc
  comment turned into a plain one, while `/** x */` still fingerprints as `/// x` and a reflowed
  comment as the original. `skip_regions` takes the item after each skip attribute up to its `;`,
  its closing brace (following `else`), or the closing delimiter of the list that holds it.
- `doc_tests.rs` executes every fenced `toml` block in `README.md` and `docs/*.md`. Each fence
  carries `rf:fixed-point [flags]`, `rf:fixed-point-parts [flags]`, `rf:before-after`, or
  `rf:skip <reason>`; an unannotated block fails. It also asserts `docs/ROADMAP.md` exists
  (`the_roadmap_is_kept`).
- `corpus_tests.rs` and the `#[ignore]`d sweeps read `~/.cargo/registry`; `cargo xtask corpus`
  diffs the working tree against a git ref over a registry sample, then checks idempotence. Its
  work tree defaults to `~/.cache/rust-formatter-corpus`, outside any cargo project and off tmpfs.
- `fuzz/` is its own workspace (not a member) so `libfuzzer-sys` and nightly flags stay out of
  ordinary builds; check it with `cargo +nightly clippy --all-targets` inside `fuzz/`. Its targets
  pull the oracles in from `tests/support/` by `#[path]`, declared at the crate root so `super::`
  resolves as it does in the test binaries. `format_toml` takes its style from the first byte
  (`styles::select`: a preset index, or one more value that decodes every style field from the next
  six bytes); `rust_pass` takes its `Pass` from the first byte. `cargo xtask fuzz --target
  format-toml|rust-pass` seeds the corpus (`tests/fixtures/*.toml.in` under every preset, or the
  default-preset Rust goldens under the shipped pass) and passes `fuzz/dictionaries/<target>.dict`.
- The preset lists are `tests/support/presets.rs` (`TOML_PRESETS`, `RUST_PRESETS`), the one source
  for `styles::profiles`, the snippet suite, the fuzz target's modulus and both `cargo xtask corpus`
  and `cargo xtask fuzz` (xtask includes the file by `#[path]`). `every_builtin_preset_is_swept`
  fails when a built-in preset is in neither list. `cargo-conventions` is in no preset on purpose:
  it rewrites `dep = { version = "1" }` as `dep = "1"`, so no value-tree comparison survives it.
- A roadmap entry is done only when its regression test exists and fails on the old code.
