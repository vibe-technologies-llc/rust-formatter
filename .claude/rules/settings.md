---
paths:
  - src/settings.rs
  - src/cli.rs
  - src/cache.rs
  - src/runner.rs
  - src/toml_style.rs
  - docs/configuration.md
  - tests/config_tests.rs
  - tests/cli_*.rs
---

# Settings

## Precedence

Lowest first: built-in defaults; `rust-toolchain.toml` (sets `toolchain` only); the workspace
manifest's `[workspace.metadata.rust-formatter]`; the package manifest's
`[package.metadata.rust-formatter]`; a discovered `rust-formatter.toml` / `.rust-formatter.toml`;
`--config-file`; `RUST_FORMATTER_*`; typed flags. `settings::resolve` builds it and records a
`Provenance`, which `--print-settings` shows: an `Origin` (source and `Rank`) per scalar, per run
of list elements and per `[config]` key. Each merged layer, preset included, takes the next
`Rank`, so ranks order layers exactly as they applied; `Provenance::sources` lists every layer a
merged value came from.

- `unset-config` is ranked per element: `cli::layered_config` drops a rustfmt option only when
  the value in force (from `config`, `rust-style` or `DEFAULT_CONFIGS`, which rank lowest) has a
  rank at or below the unset's.
- The two edition spellings (`edition` and `config.edition`, likewise `style-edition`) are
  reconciled by rank in `cli::reconcile`: the higher layer wins, and the top-level key wins
  within a layer, except that on the command line a disagreement is `EditionConflict`.
- A preset applies immediately below the layer that named it, so it never discards that layer's own
  keys. Presets accumulate across layers; a higher layer's `[presets]` definition of the same name
  replaces the lower one whole. Built-ins are in `settings::builtin_preset` / `BUILTIN_PRESETS`.
- Scalars replace, tables (`config`) merge key by key, filter lists (`include`, `exclude`,
  `ignore-path`, `skip-toml`, `unset-config`, `rust-style`) accumulate.
- An explicit `cargo +toolchain` (`RUSTUP_TOOLCHAIN` with source `cli`/`env`) outranks the
  `rust-toolchain.toml` pin.
- Keys are kebab-case with `deny_unknown_fields`; an unknown key is refused with a "did you mean"
  suggestion and the file it came from. Numeric ranges (`TOML_MAX_WIDTH`, ...) are checked for
  every layer, environment included.
- An environment value is tried as TOML, then as a bare string, then as the one element of a list;
  an empty or blank value is unset. Metadata tables are read whether written as a standard, an
  inline or a dotted table.
- What an invocation does is never configurable: `--check`, `--emit`, `--stdin`, `--range`,
  `--watch`, `--staged`, `--since`, `--files-from`, `--full-versions`, `--print-*`, paths and the
  trailing rustfmt args stay command-line only. `--watch` in particular, so a checked-in file
  cannot make `rust-formatter .` never exit.
- Discovery of `rust-formatter.toml` and of the `rust-toolchain` pin goes through
  `detector::discovery_ancestors`: the settings file stops at the workspace root, the pin goes past
  it to the repository boundary, and with no repository both fall back to the workspace root, else
  to the start directory alone, so a file in a shared parent (`/tmp`) is never picked up.
- A flag conflict is checked on the resolved settings, so it is refused the same way whether typed
  or configured.

## Adding a setting

1. Add the field to the `settings!` invocation in `src/settings.rs`. The macro generates the merge,
   the `RUST_FORMATTER_<FIELD>` variable and the provenance entry; nothing else in that file needs
   a per-field list.
2. Add the flag to `Cli` in `src/cli.rs` (with its hidden `--no-` spelling for a toggle) and map it
   in `into_options` onto `FormatterOptions` (or `TomlStyle` for a TOML style option).
3. `runner::cache_identity` destructures `FormatterOptions` without `..`, so the compiler forces a
   decision: a field that changes output goes into the cache key, one that cannot is bound to `_`.
   A setting that escapes the key lets a stale cache entry hide a file that needs formatting.
4. Document it in `docs/configuration.md` (and `docs/toml-style.md` for TOML style), and decide
   whether any built-in preset sets it.
