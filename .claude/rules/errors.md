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
- A write that would lose something is refused per file, never forced: a file saved by someone else
  during the run (`ChangedDuringRun`), one the user cannot write (`ReadOnly`), one whose
  permissions could not be carried to its replacement (`PermissionsNotKept`). The policy is in
  `rustfmt.md`, under "Writing files".
- A failure after files were already written (a later chunk's rustfmt spawn, the `#[path]` probe
  after the pool) is an entry in the target's errors, never an `Err` that drops the outcomes, counts
  and cache records gathered so far.
- Panics unwind and are caught, never abort: the release profile does not set `panic = "abort"`,
  and both binaries assert `cfg!(panic = "unwind")` at compile time. `pool::catch` is the one
  catch. A panic while formatting one file (a TOML job, or the per-file step of a Rust chunk via
  `runner::guarded`) is that file's `FormatPanicked` (`format-panicked`, path as data), handled
  like any per-file failure. `pool::run` catches every job, so a panic it sees outside a per-file
  catch keeps every worker's state and becomes `ThreadPanicked` (`thread-panicked`), as does one
  escaping the whole run (`lib::run_reporting`, reported in the JSON envelope) or one `--watch`
  iteration. Locks recover from poisoning with `PoisonError::into_inner`, and the pool never holds
  its queue lock while a job runs. The runner's unit tests make a TOML file panic by naming it
  `runner::PANICS_UNDER_TEST`, a check compiled only under `cfg(test)`.
- A selection the caller narrowed (`--staged`, `--since`, `--files-from`, `--include`,
  `--exclude`, `--rust-only`, ...) that matches nothing exits `0` silently; a plain directory with
  nothing formattable exits `2`. A repository's own configured `exclude` does not count as
  narrowing.
- Under `--message-format json` a fatal error is reported inside the envelope with `exit_code: 2`
  and stderr stays empty (`lib::report_fatal`).
