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
  error. `Streams::discard()` is what the library entry point `lib::format` uses.
- `report.rs` renders the human summary, unified diffs (`DEFAULT_DIFF_CONTEXT` lines) and colour
  via `anstyle`/`anstream`, and the `--message-format json` envelope. `ENVELOPE_VERSION` is bumped
  when the envelope's shape changes; `version`, `mode`, `files`, `errors`, `warnings`, `summary`
  and `exit_code` are always present. `--print-settings` prints its own `{settings, sources}` object
  instead of an envelope. Only clap's own parse errors stay plain text on stderr.
- Warnings (TOML 1.1 syntax, version skips, walk notes) never change the exit code.
- `--stdin` is the editor contract (`docs/editors.md`): buffer in, formatted buffer out, exit `0`.
  `--stdin-filepath` picks the language by extension and the edition from the owning `Cargo.toml`;
  without it the buffer is Rust, located at the working directory. BOM and CRLF survive the round
  trip. `--stdin --check` exits `1` and prints nothing.
- `--emit stdout` previews exactly one file without writing it.
