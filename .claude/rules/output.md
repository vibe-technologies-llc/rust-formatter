---
paths:
  - src/lib.rs
  - src/output.rs
  - src/report.rs
  - docs/editors.md
  - tests/output_tests.rs
  - tests/exit_codes.rs
---

# Output

- `output::Streams` separates the product (formatted text, file lists, config dumps) on stdout from
  commentary (notes, warnings, summaries, errors) on stderr. A broken pipe is tolerated, not an
  error. `Streams::discard()` is what the library entry point `lib::format` uses. Every write takes
  a lock for the whole message, because diffs come from worker threads and parallel `-j` runs would
  otherwise interleave line by line.
- The product is never stripped: `Streams::product` writes diffs, paths and config byte for byte,
  whatever the colour. Only when stdout is painted are control characters in diffs and listed paths
  escaped (`report::escape_control`, `paint_diff`). Commentary on stderr is stripped of escapes when
  its colour is off, because the painters always emit them.
- The summary is printed even when per-file errors exist, with their count (`Formatted 2 files, 1
  error`); `--list-files` emits the plan's warnings, in text and in the JSON `warnings`. Every
  stdout write in `cli.rs`, `--print-settings` and the `hook` subcommands included, goes through
  `emit`/`say!`, which tolerate a closed pipe.
- `report.rs` renders the human summary, unified diffs (`DEFAULT_DIFF_CONTEXT` lines) and colour
  via `anstyle`/`anstream`, and the `--message-format json` envelope. `ENVELOPE_VERSION` is bumped
  when the envelope's shape changes; `version`, `mode`, `files`, `errors`, `warnings`, `summary`
  and `exit_code` are always present. `--print-settings` prints its own `{settings, sources, layers,
  config-sources}` object instead of an envelope. Only clap's own parse errors stay plain text on stderr.
- Warnings (TOML 1.1 syntax, version skips, walk notes) never change the exit code.
- Every warning a run raises reaches the JSON `warnings`, none goes to stderr under
  `--message-format json`: `runner::announce` prints a preflight note in text and holds it for
  `FormatResult.warnings` in JSON (the toolchain notes, and the missing-cargo note the
  `MetadataCache` collects); `collect_files` returns its walk warnings through `Plan.warnings`.
  Verbose notes are not warnings and stay on stderr.
- `FileOutcome.note` / the JSON per-file `note` says what a diff cannot (`line endings only`); a
  file carrying one has no diff. Adding the key did not bump `ENVELOPE_VERSION`: it is optional.
- `FormatResult.alerts` are warnings `--quiet` does not hide (a file rustfmt never settled on, which
  the next `--check` will flag). `report_run` prints them whatever `quiet` says and appends them to
  the JSON `warnings`.
- `--stdin` is the editor contract (`docs/editors.md`): buffer in, formatted buffer out, exit `0`.
  `--stdin-filepath` picks the language by extension and the edition from the owning `Cargo.toml`;
  without it the buffer is Rust, located at the working directory. BOM and CRLF survive the round
  trip. `--stdin --check` exits `1` and prints nothing.
- `--emit stdout` previews exactly one file without writing it.
- `lib::run_reporting` is `run` plus `FormatResult::changed_paths`: the files the run rewrote, or under
  `--check` the files that would change. `--watch` does not call it; `watch::run` ends in the same
  `report_run` as a single run.
