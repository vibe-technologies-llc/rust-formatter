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

- [builder] **Entries just after a `# fmt: on` are not sorted** (low)
  - Where: `src/toml_sort.rs` (how `Guard`/walls split a table body into sortable runs).
  - What goes wrong: with `# fmt: on` directly above `zzz = 1` / `aaa = 2`, `--sort-deps` leaves
    the two entries after the region in their written order, though nothing frozen sits between
    them.
  - Fix: start a new sortable run after a region ends instead of treating the entry the marker
    sits on as walled.
  - Done when: entries after a region are sorted and the region itself stays byte-identical.

- [builder] **A document whose regroup would move a frozen region is left unformatted silently**
  (low)
  - Where: `src/toml_fmt.rs` `format_toml_inner` (the regroup fallback).
  - What goes wrong: when toml_edit's regroup would move a line into, out of or within a
    `# fmt: off` region, the whole document is returned as written (line endings normalised), so
    nothing else in it is formatted and `--full-versions` makes no changes, with no message.
  - Fix: report a per-file warning naming the region (in text and in the JSON `warnings`), or
    format the rest of the document around the frozen lines.
  - Done when: a run over the `fmt_off_dotted_interleave` fixture prints the warning, in both output
    formats.
