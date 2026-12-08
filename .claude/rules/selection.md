---
paths:
  - src/selection.rs
  - src/detector.rs
  - src/git.rs
  - src/watch.rs
  - src/hook.rs
  - src/staged.rs
  - src/runner.rs
  - tests/selection_tests.rs
  - tests/watch_tests.rs
  - tests/hook_tests.rs
  - tests/subcommand_tests.rs
---

# Selecting and walking files

- `selection::resolve` builds a `Plan` of `TargetKind`s from paths, `--files-from` or a git scope;
  `collapse_targets` drops targets another target already covers, testing each candidate only
  against kept targets keyed at its own ancestors (linear in the number of explicit paths). `Selector` holds the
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
  `$HOME` (`detector::Boundary`, `MAX_ANCESTOR_DEPTH`). `Boundary` canonicalises `$HOME` once
  (the raw value when that fails), because the walked ancestors are canonical; `with_home` is how a
  test injects one, since `set_var` is unsafe in edition 2024. Without a `.git` anywhere in that
  walk, a manifest above the start directory is adopted only when it is owned by the start
  directory's user (Unix; `Boundary::owned_by` is the test seam), so another user's
  `/tmp/Cargo.toml` never becomes the project of `/tmp/scratch`.
- `--files-from`, `--staged` and `--since` prune listed paths as the walk does, through
  `detector::ListScope`, which asks the walk's own `DirGate` of every directory between a base and
  the file, plus the walk's `--ignore-path` matchers (rooted at the working directory, overrides
  first, as `ignore` does), the hidden-file rule and `--max-depth`. The base is the deepest named
  path holding the file, else the selection root (repository root for git scopes, working
  directory for `--files-from`), else the file's enclosing repository; with none only the file
  itself is judged. `--max-depth` counts components from that base, so it agrees with a walk of
  the same directory. A path equal to a named path is exempt, like a file argument. `.gitignore`
  is not applied to listed paths: git already applied it to the untracked files it lists.
- `detector::collect` takes `apply_depth = false` for the internal per-package walks, so a
  `--max-depth` typed against the tree the user named is never re-measured from a directory they
  did not name. `build_parallel` ignores `sort_by_file_path` and its threads fail independently,
  so the walk sorts and dedups its files and errors itself.
- A symlink named as an argument is formatted through (target rewritten, link kept); walks,
  `--staged` and `--since` do not follow file symlinks.
- `git.rs` shells out to `git`: `--staged` / `--since REV` collect changed files (with
  `--diff-filter=ACMRT`), optionally through submodules; `--restage` re-adds only what this run
  wrote, in one `git add` per repository, chunked by pathspec limits. A file that also has unstaged
  changes is never `git add`ed (that would stage them too).
- A drifted path is a selected path that is staged and whose working copy differs from the index
  (`git diff --name-only` on the staged set); `Changed::drifted` / `GitPlan::drifted` carry them.
  `staged.rs` decides what happens to one, by `staged::Drift`: under `--staged` with `--check` or
  `--list-different` it is taken out of the plan and judged by its index blob; under `--staged
  --restage` its blob is formatted and written back with `git hash-object -w --no-filters --stdin`
  plus `git update-index --cacheinfo <mode> <oid> <path>` (mode kept from `ls-files --stage`), and
  the working copy is left alone. Otherwise (plain `--staged`, every `--since`) the working copy is
  formatted. The blob is formatted through `lib::format_buffer`, the same path `--stdin
  --stdin-filepath` takes, so configuration and edition come from the real path; errors it reports
  at `<stdin>` are relocated to that path. Writing the formatted blob was chosen over refusing
  because the hook's job is to make the commit formatted, and the blob route never touches bytes
  the user kept out of it.
- A blob is only read for a regular-file entry (`100644`/`100755`). A drifted path with a `filter`
  attribute, or whose working copy hashes differently with and without filters (`git hash-object`
  vs `--no-filters`, i.e. a line-ending conversion applies), is refused with
  `Error::StagedContentConverted` (`staged-content-converted`): its blob is not in the form the
  formatter would see on disk. The drift warnings are built in `lib::plan` from the selected
  drifted paths only, worded by the `Drift` they get.
- `--watch` re-plans the original request on each debounced batch rather than feeding changed
  paths back in, because a file list bypasses gitignore; the cache makes untouched files hits. It
  ignores events for files the run itself just wrote (`lib::run_reporting`). A failure in one
  iteration, a panic included (`watch::iterate` catches it through `pool::catch`), is reported and
  the watch goes on: the next save is likely the fix.
- The hook (`hook.rs`) is a `sh` script that resolves `rust-formatter` on `PATH` first and falls
  back to the absolute path it was installed from, so a re-install picks up an upgraded binary. A
  missing formatter fails the commit. The script is written through a temporary file in the hooks
  directory with the executable bit set before the rename.
- The hooks directory is `git rev-parse --git-path hooks` (honours `core.hooksPath`, resolves to the
  common git directory for a linked worktree), joined onto the canonical working directory when git
  prints it relative. `Located::placement` says whether it is inside the git directory, inside the
  work tree only, or shared; `install` prints a notice for the last two and never refuses.
- Ownership is the `# rust-formatter-hook:` marker prefix, which never changes, plus the bytes: a
  marked file is `State::Ours` only when it equals `render(version, mode, fallback)` for the
  version, mode and fallback path it records, otherwise `State::Edited`. `install` refuses a
  foreign or edited hook, `--force` copies it to `BACKUP` (never over an existing one), and
  `uninstall` leaves both alone and restores `BACKUP` after removing its own. Refusals are
  `hook::Refused` values, not `Error` variants. When the script changes, raise `VERSION` and keep
  rendering the old text for the old version, or every unedited old hook becomes `Edited`.
  `.pre-commit-hooks.yaml` puts its flags in `entry`, not `args`, so a user's `args` cannot drop
  `--staged`.
