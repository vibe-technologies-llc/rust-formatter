# Bugs

Wrong output, lost content, crashes and unsafe behaviour in code that ships. Found by the audit of
2026-12-07 at `dd65393` unless stated otherwise. See [ROADMAP.md](ROADMAP.md) for the entry format.

## TOML output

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
