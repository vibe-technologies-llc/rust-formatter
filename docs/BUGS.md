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

- [builder] **Reordering a dotted dependency's fields puts its attached comment above a detached
  one** (low)
  - Where: `src/toml_sort.rs` (the dotted-table reorder that moves the first leaf's leading
    comment onto the new first leaf).
  - What goes wrong: `[dependencies]` / `aaa = "1"` / `# detached` / blank / `# attached` /
    `zzz.features = []` / `zzz.version = "1"` under `--sort-dep-fields` comes out with `# attached`
    above `# detached`: the whole prefix moves as one block and the blank-line split is lost.
  - Fix: move only the attached part (after the last blank line) to the new first leaf, and leave
    the detached block where it was.
  - Done when: that input keeps `# detached`, the blank line and `# attached` in order, as a one-pass
    fixed point.
