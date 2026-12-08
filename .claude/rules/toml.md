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
   on render (and can respell a shared key), so when its round-trip differs from the input the
   regions are re-read off the regrouped text. If any region's text changed, a line moved into,
   out of or within it and no rendering keeps both the region and the grouping, so the document is
   returned as written (newlines normalized, final newline supplied, no version records) with a
   `TomlIssue` on `TomlFormatOutput::issues` naming the first changed region's `# fmt: off` line.
   The runner reports it like a TOML 1.0 lint finding (a warning in text and in the JSON
   `warnings`; a file that reported one is not cached).
2. Parse, then take everything span-based (frozen regions as a `Freeze`/`Guard`, dependency spans,
   `rust-version`) before `into_mut` drops the spans.
3. Normalize keys: a shortened key changes what fits.
4. A probe `Formatter` promotes inline tables to sections, which is width-driven and can change
   which header opens the document, so it runs before the real one reads `leading_header`.
5. Sort (`toml_sort`), after promotion and before layout: sorting decides which header opens the
   document, and `--sort-grouped` reads its groups off the blank lines of the body promotion left,
   so a second pass sees the same groups.
6. The real `Formatter` walks the tree (layout, width budget in `toml_width`, comments, version
   rewrites). Render, then align (`toml_align`) as a text pass when alignment is on.

Every rewrite consults the `Guard` so frozen regions stay untouched.

## Notes

- `toml_edit`'s own regrouping is upstream behaviour. Tests compare comment order and anchors
  against the `toml_edit`-only round trip of the source, so it is not reported as a formatter bug.
  Regions are compared against the source, and where `regroup_moves_a_region` holds
  `support::oracle::check` requires the source back unchanged.
- A dotted chain inside braces is never laid out as a table, so `dotted` is never unset on it.
  `for_each_leaf` walks to each line the chain writes and lays out only the leaf value, at the
  column after the whole path. `inline_decors` reads each line's decor off the path's last key,
  which is where `toml_edit` keeps a dotted line's prefix.
- A single-key inline table collapses to a dotted key (and `--cargo-conventions` turns
  `{ version = "1" }` into `"1"`) only when it writes one line (`{ a.b = 1, a.c = 2 }` writes two
  and keeps its braces) and at most one comment would land on the resulting line:
  one after the sole value, before or after its comma (`below_last_value` reads both halves), after
  each closing brace of the chain, or after the entry. `collapse_carry` counts them, threading the
  count from the enclosing levels down so a nested table decides exactly as its parent assumed, and
  `Ctx::dotted` carries that count through the layout walk. Anything more keeps the braces of the
  outermost table that cannot carry it. A second comment carried onto a line of its own is not a
  fixed point: the next pass reads it as the prefix of whatever follows (a key, a header, the end
  of the document), each of which places it differently. The carried comment's width is reserved
  in the dotted branch before the children lay out.
- Sorting permutes a table's map order, but what a reader sees is two sequences: body lines
  (values and dotted entries, in map order; a dotted entry renders from its leaves, so its decor
  lives one or more levels down) and headers (in `position` order, so permuting the map alone is
  invisible for them). `toml_sort` groups and sorts the two apart (`Placement`). Each keeps
  positional slots: body lines are refilled in map order, and each header subtree is handed a
  contiguous run of the positions its group already held, which keeps blocks in place in the wider
  document and converges in one pass. A slot keeps the leading blank lines of its line, and at the
  head of a run (`Permutation::heads`) the whole detached comment block above it
  (`split_detached`: everything through the last blank line). Without `--sort-grouped` a detached
  block further down moves with its entry, since a boundary drawn by a blank line would vanish
  under `--toml-max-blank-lines 0` and break the fixed point.
- An entry a directive froze is a wall: it ends a run and opens the next in both sequences, since
  sorting past it would carry the region away from the lines it was written against. An entry whose
  only frozen text is the leading prefix of its first line, where a region ends above it, is a seam
  (`Guard::seam`), not a wall. Its first line is the first leaf a body entry renders (through dotted
  tables) or the lowest-positioned header a header entry writes; the path to it must pass through
  nothing else frozen. A seam opens a run, and the prefix through the region's last line is anchored
  to the run's head slot like a detached block. Sorting moves that slot to the first line of
  whichever entry now opens the run, so `reorder` returns `Handoff`s (from the seam's line to the
  receiver's, as key paths) and `walk` applies them through `GuardMut` before descending, so the
  receiver's own subtree already sees the cover: a dotted receiver keeps its first leaf first (a
  wall in its dotted table), a header receiver can hand it on again one level down, and
  `--sort-targets` leaves a receiving array of tables alone, all as the next pass would. A seam
  whose slot would not land on the opener's first line is demoted to a wall and the plan rerun
  (`plan`): header slots are refilled by position, so `header_receiver` compares ranks, and a body
  opener may write no body line at all. Seams are never sought inside a dotted table, so a covered
  leaf there stays a wall.
- A header run only converges if its slots stay between the runs and walls around it: the next pass
  regroups entries by their first header, in position order. `crossing` checks each run's span
  against every header position outside it (walls, pinned entries, other runs). An entry whose own
  headers enclose such a position (`[x.a]` and `[x.b]` on both sides of a group boundary or a frozen
  header) is pinned: a header-only wall, so it neither moves nor closes a body run. A position that
  falls between two entries instead cuts the run there (`Bounds::cuts`, a forced head), so nothing
  moves past a frozen table's later header either. `plan` reruns until no run crosses anything.
- A dotted table's reorder moves the old first leaf's attached comment onto the new first leaf
  before the slots are refilled, so the head slot's detached block lands above it, as written.
- A dotted table inside braces shares its braces' comment check (`walk_value` threads it down): a
  comment after a comma or on the braces' tail line belongs to no dotted entry's decor, yet
  reordering the dotted keys would carry it to another key.
- Comment detection (`decor_has_comment`, `inline_body_has_comment`, ...) lives once in
  `toml_scan`, shared by the sorter and the layout pass.
- Style options live on `toml_style::TomlStyle`; cargo-aware orderings are `PACKAGE_ORDER`,
  `DEP_ORDER` and `TABLE_ORDER` there. `--style-guide` implements the Rust Style Guide's
  `Cargo.toml` chapter in full.
- `toml_lint::toml_1_0_issues` warns about TOML 1.1-only syntax; it never changes output or the exit
  code.
- `Cargo.lock`, `clippy.toml`, `rustfmt.toml` and `.rustfmt.toml` are skipped by default
  (`selection::DEFAULT_TOML_SKIPS`).
