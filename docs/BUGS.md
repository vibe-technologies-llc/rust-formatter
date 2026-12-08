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
