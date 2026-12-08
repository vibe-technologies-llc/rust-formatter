# Bugs

Wrong output, lost content, crashes and unsafe behaviour in code that ships. Found by the audit of
2026-12-07 at `dd65393` unless stated otherwise. See [ROADMAP.md](ROADMAP.md) for the entry format.

## TOML output

- [architect] **A toml_edit regroup moves lines out of `# fmt: off` regions** (medium)
  - Where: `src/toml_fmt.rs:83-104`, `:171`.
  - What goes wrong (reproduced): `Document::parse(..).to_string()` regroups interleaved dotted keys
    before the regions are scanned. In `[dependencies]`, `# fmt: off` / `serde.version  = "1"` /
    `tokio          = "1"` / `# fmt: on` / `serde.features = [..]` comes out with `tokio` moved
    below the region and its padding gone. This breaks guarantee 6 (frozen "byte for byte"). Outside
    regions, comments above `a.y` travel with it.
  - Fix: detect when the regroup would move a line and keep the original order, or at least never
    move a line into or out of a frozen region. Document what the regroup does.
  - Done when: a fixture with markers around interleaved dotted keys keeps the region byte-identical,
    and the property and fuzz oracles compare regions against the source, not the round-trip (see
    TESTING.md).

- [architect] **A dotted key inside a wrapped inline table is turned into braces, and the output
  is not a fixed point** (medium)
  - Where: `src/toml_fmt.rs:690-705`, `:644-676`, `:1079-1109` (`set_dotted(false)` at `:1089`),
    `:925-945`.
  - What goes wrong (reproduced): `x = {\n  # n\n  a.b = 1\n}` formats to an `a = { .. }` table
    nested inside `x`, and a second pass changes it again to `x.a = { .. }`.
    `x = { a.b.c = 1, # n\n}` needs three passes. Width alone also re-braces. `docs/toml-style.md:254` says a dotted key the author wrote
    is never expanded back into a table.
  - Fix: never unset `dotted` on a dotted child of a wrapped table. Lay out only its leaf, carrying
    the column, as `decorate_dotted_leaf` already does for decor.
  - Done when: these inputs format to a fixed point in one pass with the dotted spelling kept, and
    the generator can produce dotted keys inside braces (TESTING.md).

- [builder] **Entries just after a `# fmt: on` are not sorted** (low)
  - Where: `src/toml_sort.rs` (how `Guard`/walls split a table body into sortable runs).
  - What goes wrong: with `# fmt: on` directly above `zzz = 1` / `aaa = 2`, `--sort-deps` leaves
    the two entries after the region in their written order, though nothing frozen sits between
    them.
  - Fix: start a new sortable run after a region ends instead of treating the entry the marker
    sits on as walled.
  - Done when: entries after a region are sorted and the region itself stays byte-identical.

## Runs, errors and panics

- [builder] **A caught panic still prints Rust's default message on stderr** (low)
  - Where: `src/main.rs`, `src/bin/cargo-rust-formatter.rs` (no panic hook); `pool::catch`.
  - What goes wrong: a panic is now caught and reported per file (`format-panicked`), but the
    default hook has already written `thread '..' panicked at ..` to stderr, so
    `--message-format json` breaks its "stderr stays empty" promise and text mode shows the panic
    twice.
  - Fix: install a panic hook in both binaries that records the message and location for the catch
    site to report, and prints nothing itself (or only under `RUST_BACKTRACE`).
  - Done when: a binary-level JSON run that panics leaves stderr empty.

## Selection and git

- [architect] **`unset-config` from any layer beats a typed `--config`** (medium)
  - Where: `src/cli.rs:1640-1652`, `src/settings.rs:408-413`.
  - What goes wrong: a repository's `unset-config = ["imports_granularity"]` silently drops
    `--config imports_granularity=Item` from the command line, with no warning. A user cannot
    override a file's unset from the CLI or the environment.
  - Fix: record the layer of each config key and each unset, and let an unset drop only entries from
    the same or lower layers.
  - Done when: a precedence test (TESTING.md) covers file unset against CLI set, and the reverse.

- [builder] **A typed `--config edition=` loses to a configured top-level `edition`** (medium)
  - Where: `src/cli.rs:1667-1693`, `:1439-1448`, `:1868-1869`; `docs/configuration.md:331-333`.
  - What goes wrong: `rust-formatter.toml` with `edition = "2021"` plus `--config edition=2018` runs
    2021 with no warning, while the reverse (`--edition` against a file's `[config] edition`) is an
    `EditionConflict` error.
  - Fix: compare the layer rank of the two spellings, and treat a CLI `--config edition=` as typed in
    `reconcile`, or document that the top-level key always wins.
  - Done when: both cross-layer cases are tested.

- [builder] **`--print-settings` names only the last layer for merged values** (low)
  - Where: `src/settings.rs:386-413`, `:1022-1062`, `src/cli.rs:1467-1475`.
  - What goes wrong: an `exclude` list built from workspace and package metadata reports
    "from: package metadata", and `--config ignore=["a"]` renders as a string, not an array.
  - Fix: record provenance per element or key, or label merged fields as such.
  - Done when: a test with a list set in two layers shows both.

- [builder] **A stray manifest in a shared parent still supplies metadata settings** (low)
  - Where: `src/detector.rs` `find_cargo_manifest`, `Boundary::project`.
  - What goes wrong: settings discovery no longer climbs past the start directory without a
    repository or workspace boundary, but the manifest search still does. A `/tmp/Cargo.toml`
    planted by another local user becomes the project of `/tmp/scratch`, and its
    `[package.metadata.rust-formatter]` applies.
  - Fix: apply the same boundary to the manifest search when no `.git` is found (stop at the start
    directory, or at a directory owned by another user).
  - Done when: a test with a `Cargo.toml` in a non-repository parent does not pick it up.

## Dependency versions and the registry

- [builder] **The index cache is keyed by host only** (medium)
  - Where: `src/registry.rs:156-161`, `:455-466` (drops port and path), `:470-498`
    (`local_index_dir` picks the newest `<host>-*` directory by the directory's own mtime).
  - What goes wrong: two registries on one host (`/api/cargo/a/index` and `/b/index`, or two ports)
    share cache entries, and a stale cargo index directory can win. Offline or 304 runs then write a
    version the target registry never published.
  - Fix: key the cache by a hash of the full normalised base URL, and pick the cargo index directory
    by an exact hash match or the newest `.cache` contents.
  - Done when: two mock registries on different ports with different data each get their own
    answers, and two index directories with different mtimes resolve correctly.

- [builder] **The index cache ignores `--no-cache` and is written under `--check`** (low)
  - Where: `src/registry.rs:160`, `:244-246`, `:507-509`, `src/runner.rs:232-241`.
  - Fix: pass the run's cache flag into `RegistryOptions`.
  - Done when: the registry cache directory is empty after `--no-cache` and after `--check`.

## Output

- [builder] **`--check` diffs show a phantom blank line for files with no final newline** (medium)
  - Where: `src/runner.rs:2831`, `:2853` (`apply_mismatches` splices rustfmt's `expected` verbatim),
    `src/report.rs:506`; claim at `README.md:1003`.
  - What goes wrong (reproduced): `fn  main() {}` with no newline gives `@@ -1 +1,2 @@` with a
    trailing `+`. The write path produces the right bytes, so the diff promises output that is never
    written, and it cannot be fed to `patch`.
  - Fix: when the source lacks a final newline, drop one from `expected`, or build the displayed
    text from the bytes the write path would produce.
  - Done when: a golden diff for a no-final-newline file applies cleanly with `git apply`.

- [builder] **A change of line endings only fails `--check` with an empty diff** (medium)
  - Where: `src/runner.rs:2523`, `:2569`, `:3945` (`decode_source`), `src/report.rs:506`.
  - What goes wrong (reproduced): `--check --config newline_style=Windows` on an LF file exits 1
    with no diff and no mention of line endings; JSON carries `"diff": ""`.
  - Fix: when the bytes differ but the text diff is empty, say "line endings only" and name the
    target style.
  - Done when: a test asserts that note in text and JSON output.

- [builder] **Warnings bypass the JSON envelope** (medium)
  - Where: `src/runner.rs:776`, `:2884`, `:4231`, `:4380` (`note_line` with no `message_format`
    check); claim at `README.md:375`.
  - What goes wrong: `--toolchain stable --check --message-format json` returns `"warnings": []`
    and prints the warning on stderr. "rustfmt did not settle" never reaches a JSON consumer.
  - Fix: collect these notes into `FormatResult.warnings`, or give `Streams` a JSON-aware note sink.
  - Done when: a JSON test asserts the toolchain and "did not settle" warnings in the envelope.

- [builder] **Non-UTF-8 file names are lossy and crash rustfmt** (low)
  - Where: `src/report.rs:309`, `:376`, `:408`, `src/lib.rs:188`, `:284`.
  - What goes wrong: `bad\xff.rs` is listed with U+FFFD, a name with a newline is ambiguous in
    `--list-different | xargs`, and `--check` hands rustfmt a non-UTF-8 argument, so rustfmt panics.
    The result is a `tool-failed` error with no path, and a `rustc-ice-*.txt` file is left in the
    user's working directory.
  - Fix: report non-UTF-8 paths per file as an error with the lossy name, set `RUSTC_ICE=0` on the
    spawned rustfmt, and offer NUL-separated listings or document the limit.
  - Done when: a test with a non-UTF-8 file name gets a per-file error and leaves no ICE file.
