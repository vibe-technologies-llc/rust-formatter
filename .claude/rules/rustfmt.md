---
paths:
  - src/runner.rs
  - src/pool.rs
  - src/toolchain.rs
  - src/toolchain_file.rs
  - src/config.rs
  - src/rustfmt_config.rs
  - src/rust_pass/**
  - tests/rust_pass_tests.rs
  - tests/integration_tests.rs
  - tests/snippet_tests.rs
---

# Driving rustfmt

## Toolchain

- `--toolchain auto` tries `$RUSTFMT`, rustup's `nightly`, rustup's active toolchain, then a
  `rustfmt` on `PATH`; rustup is not required. A named toolchain or a `rust-toolchain.toml` pin asks
  rustup for that one. The project's toolchain files are read, never written.
- A toolchain name comes from a repository's pin, the environment or a flag, so it is checked
  once the settings are merged (`toolchain::validate`, again in `toolchain::resolve`): non-empty,
  no leading `-`, no path separator, no control character, else `Error::InvalidToolchain`. Without
  that a pin of `--override` becomes an option of `rustup toolchain install`. What rustup prints is
  escaped (`toolchain::escaped`) before it reaches a prompt or an error. A `path` toolchain in
  `rust-toolchain.toml` is never read, only `channel`.
- `on_path` takes only an absolute `PATH` entry (a relative one would find a binary planted in the
  repository being formatted) and, on Unix, only a file with an execute bit.
- Everything this tool sets (`group_imports = "StdExternalCrate"`, `imports_granularity = "Crate"`,
  user `config`) goes through `--config`, which stable rustfmt honours, so stable and nightly
  produce the same bytes. Only `--range` (`--file-lines`) needs nightly and is refused by name
  without it (`Error::NightlyRustfmtRequired`).
- `RustfmtCapabilities` is probed once per rustfmt binary and, with the resolved path, remembered in
  the cache so a warm run spawns no `rustup which` and no probe.

## Running it

- Never create, modify or leave a `rustfmt.toml`. A project's own one is still applied; keys
  passed through `--config` override it, others still apply. `rustfmt_config::Discovery` finds it
  per file the way rustfmt would (nearest ancestor, then the user-level directories), batches split
  on it, and `runner::rustfmt_config_path` hands it to rustfmt as `--config-path` on every
  invocation. That matters for the passes after the first, which feed rustfmt stdin: left to its
  own discovery there it reads the cwd's config, not the file's, and a write disagrees with
  `--check`. Every rustfmt call that formats a project file or buffer goes through that helper.
- When a value cannot be passed on the command line, `rustfmt_config::materialize` writes the
  project's file plus the overrides into a temporary directory and passes that as `--config-path`
  instead, which replaces rustfmt's discovery, so the project's keys must be carried across. A
  project file with `ignore` cannot be carried (rustfmt roots it at the file's directory) and is
  refused with `Error::ConflictingIgnore`.
- Files are batched per edition group in chunks bounded by `RUSTFMT_CHUNK_SIZE` and
  `RUSTFMT_ARGV_BUDGET` (Windows caps a command line at 32767 chars).
- rustfmt does not always settle in one pass (rustfmt#6195 with both import options set), so a file
  is formatted up to `MAX_RUSTFMT_PASSES` times to a fixed point; a write run's own output must be
  clean under `--check`. A later pass that fails still writes what the passes before it produced
  and reports the failure; it is not counted as unsettled.
- A file that never settles is still written, and `FormatResult.alerts` names it: unlike
  `warnings`, an alert survives `--quiet`, because the next `--check` will reject the file. Both
  reach the JSON `warnings`. A file rustfmt returned no text for (`unconfirmed`) gets a warning
  unless an error already explains it, is never recorded as clean in the cache, and does not fail
  `--check`. `--check` runs one pass, so a file that would oscillate shows up as needing formatting.
- A file the run cannot read or decode is `Error::Io` in both check strategies, never a
  `NeedsFormatting` verdict, so it exits `2` in text and JSON.
- A Rust file whose path is not valid UTF-8 is never handed to rustfmt, which panics on such an
  argument: `run_rustfmt_chunks` splits it off and gives it `Error::NonUtf8Path`
  (`non-utf8-path`, the lossy name in the message), the rest of the chunk runs. Every captured
  rustfmt runs with `RUSTC_ICE=0`, so a crash leaves no `rustc-ice-*.txt` in the working directory.
- `apply_mismatches` rebuilds the formatted text from `--emit json` hunks. rustfmt reports a source
  without a final newline as having a last empty line, so a hunk that rewrites its last line ends in
  one `\n` too many; `drop_phantom_final_newline` removes it, which is what keeps a `--check` diff
  applicable.
- A check whose text diff is empty but whose bytes differ is a line-endings-only change
  (`rust_check_outcome`): `FileOutcome.note` names the target style and the diff stays `None`.
- A chunk whose rustfmt cannot be spawned is recorded as an error and the chunks before and after it
  keep their findings, in `--check` as in a write run.
- `rustfmt_stdin` feeds stdin from a scoped thread while the child is waited for, so a rustfmt that
  exits before reading a large buffer is reaped and its own stderr is what the error carries, not
  `Broken pipe`. Every other spawn captures its output with stdin closed.
- There is no deadline on any rustfmt or cargo process: a hung one holds its worker, and
  `--fail-fast` only stops jobs that have not started. That is deliberate (the README says so), not
  an oversight.
- A file with no owning manifest is formatted at edition 2024 (`DEFAULT_EDITION`), never rustfmt's
  2015 default. A `rustfmt.toml` that names an edition wins, and then no `--edition` is passed.
- A UTF-8 BOM and CRLF survive (`SourceText`, `NewlineStyle`) unless rustfmt's `newline_style`
  says otherwise.

## Writing files

Both languages write through `runner::rewrite_unless_changed`, given the bytes the result was
formatted from; `runner::atomic_write`, with no comparison, is for the tool's own files (the cache,
the registry cache).

- A file saved by someone else during the run (an editor, a `--watch` peer) is never overwritten.
  Right before replacing it, the file is read again and compared with the bytes the run read; on a
  difference, or when it is gone, nothing is written and the file gets `Error::ChangedDuringRun`
  (`changed-during-run`). There is no lock: the window is the re-read to the rename.
- The path is canonicalized first, so a symlink is written through rather than replaced by a
  regular file, and the temporary file lands in the target's own directory, since a rename cannot
  cross filesystems.
- The existing file is opened read-write before anything is written. A refusal is
  `Error::ReadOnly` (`read-only`) and the file stays as it is; this is the current user's
  permission, so root still rewrites a `0o444` file.
- A file with more than one hard link (Unix) is written in place through that handle (compare,
  write, truncate, sync), so every name sees the new bytes. That write is not atomic.
- Any other file is replaced by rename: a temporary file in the same directory, written, synced and
  given the original's permissions (a failure is `Error::PermissionsNotKept`,
  `permissions-not-kept`, and the original is untouched), then compared and renamed over. The
  rename makes a new inode, so only the mode bits carry over; ownership, ACLs and extended
  attributes become those a new file of the formatter's user gets.
- No handle on the destination may be open at the rename: Windows refuses `MoveFileEx` with
  `ACCESS_DENIED` while one is, and `File::open` does not grant `FILE_SHARE_DELETE`. Reads of a
  file about to be written are scoped, and the read-write probe is dropped before the rename.
- What a write run puts on disk is a fixed point, so it is remembered in the cache by its new
  bytes and a check straight after the write is warm.

## The post-pass (`src/rust_pass/`)

`rust_pass::apply` runs on rustfmt's output: attribute ordering (`attributes.rs`), then statement
paragraphs (`paragraphs.rs`). Both parse with `syn` and edit text by span (`text.rs`), so untouched
bytes stay identical.

- Attributes: std derives first by family (`Clone, Copy, Debug, Default, Hash, PartialEq, Eq,
  PartialOrd, Ord`), then the rest alphabetically; lint lists sorted; runs of order-insensitive
  attributes shortest first.
- Paragraphs: a blank line between groups of different kinds (bindings, assertions, other
  statements, items). A `let mut` subject is its own group; a binding that combines two or more
  bindings of its group starts a new one. A multi-line `if`/`match`/`for`/`while`/`loop`/block
  statement is `Kind::Control`, its own group even next to another one. A tail expression stays
  attached only when it can be the block's value (`yields_value`): a trailing `for`, `while` or
  `if` without `else` is spaced as a statement. Two adjacent match arms are split when either has
  a multi-line `{ ... }` or `unsafe { ... }` body (`plan_arms`, reached from `visit_expr` since
  `guarded!` owns `visit_expr_match`); expression arms stay together. Blank-line runs collapse
  everywhere except inside literals, comments and skipped code.
- `#[rustfmt::skip]` code (`skip.rs`) is never touched, and when the pass cannot be sure it leaves
  the code alone. The output must stay a rustfmt fixed point.
