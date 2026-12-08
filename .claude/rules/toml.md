---
paths:
  - src/toml_*.rs
  - src/version_sort.rs
  - docs/toml-style.md
  - tests/toml_style_tests.rs
  - tests/property_tests.rs
  - tests/corpus_tests.rs
  - tests/encoding_tests.rs
  - tests/fixtures/**
  - tests/expected/toml/**
  - fuzz/**
---

# TOML formatting

## Guarantees

`docs/toml-style.md` states six guarantees for any document that parses, under any option
combination, and the property, corpus, encoding and fuzz suites check all six under every preset:

1. formatting succeeds and the output parses;
2. the value tree is unchanged (`[a] b = 1`, `a.b = 1` and `a = { b = 1 }` are interchangeable;
   only `--sort-arrays`, `--sort-targets`, `--cargo-conventions` and `--full-versions` may change
   it, and only as documented);
3. a second pass changes nothing;
4. no comment is lost, and comments move only where a documented rule moves them;
5. value spellings survive verbatim (string quoting, `1.50`, `0x1F`, dates, multiline strings);
6. a `# fmt: off` ... `# fmt: on` region comes out byte for byte (`--toml-directives off` disables
   the markers themselves).

A change that weakens any of them is a bug, not a trade-off.

## Pass order (`toml_fmt::format_regions`)

1. Scan directive regions (`toml_directive::Regions`). `toml_edit` regroups interleaved dotted keys
   on render, so when that moves lines the regions are re-read off the regrouped text.
2. Parse, then take everything span-based (frozen regions as a `Freeze`/`Guard`, dependency spans,
   `rust-version`) before `into_mut` drops the spans.
3. Sort (`toml_sort`) and normalize keys, both before layout: sorting decides which header opens
   the document and a shortened key changes what fits.
4. A probe `Formatter` promotes inline tables to sections, which is width-driven; then the real
   `Formatter` walks the tree (layout, width budget in `toml_width`, comments, version rewrites).
5. Render, then align (`toml_align`) as a text pass when alignment is on.

Every rewrite consults the `Guard` so frozen regions stay untouched.

## Notes

- `toml_edit`'s own regrouping is upstream behaviour. Tests compare position-sensitive properties
  against `tests/support::round_trip`, the `toml_edit`-only baseline, so it is not reported as a
  formatter bug.
- Style options live on `toml_style::TomlStyle`; cargo-aware orderings are `PACKAGE_ORDER`,
  `DEP_ORDER` and `TABLE_ORDER` there. `--style-guide` implements the Rust Style Guide's
  `Cargo.toml` chapter in full.
- `toml_lint::toml_1_0_issues` warns about TOML 1.1-only syntax; it never changes output or the exit
  code.
- `Cargo.lock`, `clippy.toml`, `rustfmt.toml` and `.rustfmt.toml` are skipped by default
  (`selection::DEFAULT_TOML_SKIPS`).
