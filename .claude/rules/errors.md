# Errors and exit codes

- Every failure in the library is a variant of `error::Error` (`thiserror`, `#[non_exhaustive]`),
  with the typed data that describes it. A new failure mode gets a new variant. CLI misuse is
  `error::Usage`. `xtask` has its own `xtask/src/error.rs` with its own exit codes.
- `Error::diagnostic()` projects every variant onto a `Diagnostic` with a stable kebab-case `code`
  (`rustfmt-unresolved`, `path-not-found`, ...). Every arm is written out, never defaulted, so a new
  variant must name its code there. The codes are part of the JSON output and are not renamed.
- `Error::toml_parse` takes the exact text handed to the parser (decoded, newline-normalized), since
  the span is a byte offset into that buffer.
- Exit codes: `0` nothing to do or everything written; `1` `--check`, `--list-different` or
  `hook status` found work or absence; `2` an error. A file that cannot be read, parsed or written
  does not stop the rest of the tree (unless `--fail-fast`); the run finishes and exits `2`.
- A selection the caller narrowed (`--staged`, `--since`, `--files-from`, `--include`,
  `--exclude`, `--rust-only`, ...) that matches nothing exits `0` silently; a plain directory with
  nothing formattable exits `2`. A repository's own configured `exclude` does not count as
  narrowing.
- Under `--message-format json` a fatal error is reported inside the envelope with `exit_code: 2`
  and stderr stays empty (`lib::report_fatal`).
