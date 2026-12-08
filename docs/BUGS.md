# Bugs

Wrong output, lost content, crashes and unsafe behaviour in code that ships. Found by the audit of
2026-12-07 at `dd65393` unless stated otherwise. See [ROADMAP.md](ROADMAP.md) for the entry format.

## TOML output

- [builder] **`aligned-indented` re-aligns a dotted key on the second pass** (medium)
  - Where: `src/toml_align.rs` / the dotted-key layout in `src/toml_fmt.rs`; found by the ignored
    sweep `registry_corpus_is_idempotent_and_lossless` (`just test-ignored`).
  - What goes wrong: `basic-toml-0.1.10/tests/valid/dotted-keys.toml` under the `aligned-indented`
    preset is not a fixed point: line 7 goes from `in.type.name = "cat"` to
    `in.type.name  = "cat"` on the second pass.
  - Fix: find which alignment group the dotted key joins on each pass and make the first pass
    measure it the same way.
  - Done when: a golden or unit test built from that file is a one-pass fixed point under
    `aligned-indented`, and the ignored sweep passes.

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
