---
paths:
  - src/selection.rs
  - src/detector.rs
  - src/git.rs
  - src/watch.rs
  - src/hook.rs
  - src/runner.rs
  - tests/selection_tests.rs
  - tests/watch_tests.rs
  - tests/hook_tests.rs
  - tests/subcommand_tests.rs
---

# Selecting and walking files

- `selection::resolve` builds a `Plan` of `TargetKind`s from paths, `--files-from` or a git scope;
  `collapse_targets` drops targets another target already covers. `Selector` holds the
  include/exclude overrides, gitignore and TOML skips; `Filter` is the part a plain file list is
  classified by (globs only).
- A workspace is formatted member by member with rustfmt; loose files and non-cargo directories use
  a parallel `ignore` walk that honours `.gitignore` even outside a git checkout (unless
  `--no-ignore`).
- Hidden directories are skipped except `.cargo/` and `.config/` (TOML there is formatted). `.git/`,
  vendored trees and any directory holding `.cargo-checksum.json` are skipped.
- A build directory is recognised by evidence, never by the name `target`: cargo's `CACHEDIR.TAG`,
  a resolved `CARGO_TARGET_DIR` / `build.target-dir`, or `target/` beside a `Cargo.toml`.
- The search for an owning `Cargo.toml` stops at the enclosing git repository and never reaches
  `$HOME` (`detector::Boundary`, `MAX_ANCESTOR_DEPTH`).
- A symlink named as an argument is formatted through (target rewritten, link kept); walks,
  `--staged` and `--since` do not follow file symlinks.
- `git.rs` shells out to `git`: `--staged` / `--since REV` collect changed files (with
  `--diff-filter=ACMRT`), optionally through submodules; `--restage` re-adds only what this run
  wrote, in one `git add` per repository, chunked by pathspec limits. A file that also has unstaged
  changes is not re-added (that would stage them too); it is reported as a warning.
- `--watch` re-plans the original request on each debounced batch rather than feeding changed
  paths back in, because a file list bypasses gitignore; the cache makes untouched files hits. It
  ignores events for files the run itself just wrote (`lib::run_reporting`).
- The hook (`hook.rs`) is a `sh` script that resolves `rust-formatter` on `PATH` first and falls
  back to the absolute path it was installed from. It refuses to overwrite a hook it did not write.
  `.pre-commit-hooks.yaml` puts its flags in `entry`, not `args`, so a user's `args` cannot drop
  `--staged`.
