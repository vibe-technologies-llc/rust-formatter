# Bugs

Wrong output, lost content, crashes and unsafe behaviour in code that ships. Found by the audit of
2026-12-07 at `dd65393` unless stated otherwise. See [ROADMAP.md](ROADMAP.md) for the entry format.

## TOML output

- [builder] **`--sort-keys` reorders dotted keys inside braces that hold a comment** (medium)
  - Where: `src/toml_sort.rs` (`inline_table_has_comment` misses comments outside the dotted
    entries' own decor, e.g. after the trailing comma or on its own tail line).
  - What goes wrong: `x = {\n    b.c = 1,\n    b.a = 2, # about b.a\n}` under `--sort-keys` comes out
    as `b.a = 2,\n    b.c = 1 # about b.a`, moving the comment onto the other key. A tail comment
    with `--toml-trailing-comma multiline` is not a fixed point either.
  - Fix: count every comment in the braces' body, separators and trailing text included, before
    reordering.
  - Done when: `sorting_leaves_dotted_keys_in_commented_braces_in_place` in
    `tests/property_tests.rs` passes un-ignored and its `avoid_open_bug*` carve-out is deleted.

- [builder] **`--sort-tables --sort-grouped` is not a fixed point when a table's headers span two
  groups** (medium)
  - Where: `src/toml_sort.rs` (grouping of header runs).
  - What goes wrong: `[x.a]\n[dependencies]\n\n[dev-dependencies]\n[x.b]\n` sorts differently on
    the second pass.
  - Done when: `grouped_table_sorting_is_a_fixed_point_with_a_table_split_across_groups` passes
    un-ignored and its carve-out in `avoid_open_bugs` is deleted.

- [architect] **`--sort-tables` moves a table across a frozen region it is split by** (medium)
  - Where: `src/toml_sort.rs` (header runs around a `# fmt: off` region).
  - What goes wrong: `[x.b]\n[b]\n# fmt: off\n[a] # fmt: on\n[x.a]\n[c]\n[dependencies]\n` moves
    another table across the region and is not a fixed point.
  - Done when: `sorting_around_a_region_is_a_fixed_point_with_a_table_split_by_it` passes
    un-ignored and its carve-out is deleted.

- [builder] **Section promotion collapses a single-key table under a dotted group only on the
  second pass** (low)
  - Where: `src/toml_fmt.rs` (promotion, then collapse).
  - What goes wrong: `[a]\na = { aaaa..(30) = "x..(50)", b.y = 1, b.c = { d = true } }` under
    `--toml-inline-tables section` needs two passes.
  - Done when: `promotion_collapses_a_single_key_table_under_a_dotted_group_in_one_pass` passes
    un-ignored and its carve-out is deleted.

- [builder] **Section promotion of braces that interleave dotted keys leaves a line unindented**
  (low)
  - Where: `src/toml_fmt.rs` (promotion with `--toml-indent-entries` / `--toml-indent-tables`).
  - What goes wrong: `[a]\na = { b.a = 1, c.a = "x..(74)", b.c = 2 }` leaves the regrouped line
    unindented until the second pass.
  - Done when: `promotion_indents_a_regrouped_dotted_line_in_one_pass` passes un-ignored and its
    carve-out is deleted.

- [builder] **A header or dotted entry just after a `# fmt: on` still walls off its run** (low)
  - Where: `src/toml_sort.rs` (`Guard::seam` counts only plain `key = value` entries in an
    all-plain run).
  - What goes wrong: when the entry a region's `# fmt: on` sits above is a table header or a dotted
    key, or the run after the region holds a dotted entry, the entries after the region stay in
    written order under the sort flags.
  - Fix: extend the seam handoff to header and dotted entries, carrying their frozen prefix cover
    the way plain entries now do.
  - Done when: a header run and a dotted run after a region are sorted, the region stays
    byte-identical, and the output is a one-pass fixed point.
