# Bugs

Wrong output, lost content, crashes and unsafe behaviour in code that ships. Found by the audit of
2026-12-07 at `dd65393` unless stated otherwise. See [ROADMAP.md](ROADMAP.md) for the entry format.

## Writing files

- [architect] **Write mode formats passes 2 and 3 without the project's `rustfmt.toml`** (high)
  - Where: `src/runner.rs:2961-2973` (`write_formatted_rust`), `src/runner.rs:4666-4704`
    (`rustfmt_stdin`), `src/runner.rs:1770-1785` (`config_path` is `None` unless
    `needs_config_file()`), `src/runner.rs:1993-1998` (`record_clean`). Compare `preview_rust` at
    `src/runner.rs:1148-1161`, which falls back to `project`.
  - What goes wrong: passes after the first go through rustfmt on stdin, and rustfmt then finds its
    config from the cwd, not from the file. Reproduced: `proj/rustfmt.toml` with `max_width = 40`,
    run `rust-formatter --rust-only /path/proj` from another directory. The long `fn` is wrapped by
    pass 1 and collapsed back to one line by pass 3. The run reports success, a fresh `--check`
    fails, and the cache records the wrong bytes as clean. An `edition` set only in `rustfmt.toml`
    turns into a 2015-edition parse error attributed to `<stdin>`.
  - Fix: pass `batch.project_config` as `config_path` when nothing was materialised, as the
    preview does. A failure in pass 2 should not throw away a good pass-1 result.
  - Done when: an integration test with a nested `rustfmt.toml` that changes layout (with a cwd
    that has a different config, or none) runs write, then `--check`, then `--emit stdout`, and all
    three agree. This also covers the missing test reported in TESTING.md.

- [architect] **`--staged`, `--since` and `--files-from` format vendored, build-output and hidden
  files that the walk prunes** (high)
  - Where: `src/selection.rs:334-352` (listed paths only go through `filter.classify`),
    `src/git.rs:514-530`, `src/detector.rs:681-703` (`DirGate::prunes`, which only the walk uses).
  - What goes wrong: a repository that commits `cargo vendor` output (with `.cargo-checksum.json`)
    gets every staged vendored `.rs`/`.toml` rewritten and restaged by the
    `--staged --restage` hook. The checksums then fail and vendored builds break. The same happens
    for an unignored `target/**/out/*.rs`, hidden files, `--ignore-path` matches and `--max-depth`.
  - Fix: run the `DirGate` ancestor predicates on each listed path's parent directories up to the
    repository root, reusing `DirGate` rather than writing a second copy. Explicit file arguments can
    stay exempt.
  - Done when: a table-driven test stages or lists one file under each pruned location (vendor with
    checksum, `CACHEDIR.TAG` build dir, hidden dir, `--ignore-path` match, `--exclude` match) and
    asserts none is rewritten under `--staged`, `--since` and `--files-from`.

- [architect] **A save made during the run is silently overwritten** (medium)
  - Where: `src/runner.rs:2903-2991` (`write_chunk`), `src/runner.rs:4089-4113` (`atomic_write`).
  - What goes wrong: a chunk reads up to 500 files, then runs rustfmt and the extra passes, then
    renames over each path. If an editor or a `--watch` peer saves the file in between, the older
    formatted text replaces the newer save with no error.
  - Fix: before persisting, re-read the destination and compare with the bytes the result came from.
    On a difference, skip the write and report the file as changed during the run. Apply the same
    check to TOML.
  - Done when: a test injects a write between read and rename (a rustfmt shim that edits the file
    before printing) and asserts the concurrent edit survives and is reported.

- [builder] **`atomic_write` replaces the inode** (low)
  - Where: `src/runner.rs:4089-4113`.
  - What goes wrong: hard links are split (the other name keeps the old bytes); ownership and ACLs
    become the formatter user's; a read-only (`a-w`) file is rewritten because only the directory's
    permission matters; a failed `set_permissions` is ignored and leaves mode 0600.
  - Fix: refuse or warn on read-only files, surface the `set_permissions` error, and either write
    hard-linked files in place or document the replace-the-inode behaviour.
  - Done when: tests pin the policy for a hard-linked file and a 0o444 file.

## TOML output

- [architect] **Collapsing single-key inline tables drops comments** (medium)
  - Where: `src/toml_fmt.rs:646-656`, `:955-963`, `:967-986` (`collapse_drops_comment` runs before
    the children collapse), `:1015-1027`, `:2481-2497` (`merged_comment_suffix` keeps the first
    line only); `--cargo-conventions` at `:712-746` and `:1323-1329` (never reads the table's
    `trailing()`).
  - What goes wrong (reproduced): `x = { a = { b = 1 # in\n } # out\n}` becomes `x.a.b = 1 # in`,
    losing `# out`. With `--cargo-conventions`, `serde = { version = "1", # a\n} # b` becomes
    `serde = "1" # b`, losing `# a`. This breaks guarantee 4 in `docs/toml-style.md` ("No comment is
    lost").
  - Fix: decide whether a collapse is safe bottom-up, after the children have collapsed, and carry
    every comment line. Build the cargo-conventions suffix from `below_last_value`, as
    `collapse_to_dotted` does.
  - Done when: unit and golden tests cover two- and three-level nesting with comments after each
    closing brace, plus the three cargo-conventions shapes, and every comment survives.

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

- [builder] **A comment carried onto a value's line is not counted in the width budget** (medium)
  - Where: `src/toml_fmt.rs:424-425`, `:646-656`, `:1015-1027`.
  - What goes wrong: `x = {\n deps = [<six features>], # a long comment\n}` collapses to a line over
    100 columns, and the second pass re-wraps the array, so the output is not idempotent.
  - Fix: in the collapse branch, reserve the width of the merged suffix before recursing.
  - Done when: that input is a fixed point under the default style.

- [builder] **Sorting an inline table moves each comment onto the wrong key** (medium)
  - Where: `src/toml_sort.rs:342-370` (`reorder_inline`), called from `:136-143`. Compare the guard
    in `sort_array` at `:375`.
  - What goes wrong (reproduced): with `--sort-dep-fields` (or `--sort-deps`, `--sort-keys`), a
    multi-line `dep = { features = [..], # about features / version = "1", # about version / .. }`
    comes out with `# about features` on the `{` line and `# about version` on the `features` line.
  - Fix: skip `reorder_inline` when the body holds a comment, as arrays do.
  - Done when: a test sorts a commented multi-line inline table and every comment stays on its key.

- [architect] **Sorting moves detached header and group-heading comments** (medium)
  - Where: `src/toml_sort.rs:229-274` (`reorder`), `:396-438` (`sort_target_array`), `:542`
    (`leading_blanks` lifts only leading newlines).
  - What goes wrong (reproduced): with `--sort-tables`, a licence header above a blank line moves
    down with `[dependencies]` when `[package]` goes first. With `--sort-deps --sort-grouped`, a
    `# ---- networking ----` heading above a blank line ends up between two entries.
  - Fix: treat a comment run followed by a blank line as detached. The document's opening block
    stays at the top, and a group heading stays at the head of its group.
  - Done when: tests cover the header and the group heading under `--sort-tables` and
    `--sort-deps --sort-grouped`.

- [builder] **Reordering the fields of a dotted dependency moves its comment into the middle**
  (medium)
  - Where: `src/toml_sort.rs:209-274`, `:501-516`.
  - What goes wrong: `# about x` / `x.features = ["a"]` / `x.version = "1"` with `--sort-dep-fields`
    gives `x.version`, then `# about x`, then `x.features`.
  - Fix: when the leaves of a dotted table are reordered, move the first leaf's leading comment onto
    the new first leaf.
  - Done when: a test with that input keeps the comment above the entry.

- [builder] **A whitespace-only line is not a blank line for sorting** (medium)
  - Where: `src/toml_sort.rs:542-546` (`leading_blanks`), `:319-340` (`entry_starts_group`); the
    rule is at `docs/toml-style.md:484`.
  - What goes wrong (reproduced): `zzz = "1"` / `  ` / `aaa = "2"` under `--sort-deps` moves the
    blank line to the top of the table. With `--sort-grouped`, the two groups are merged into one.
  - Fix: count spaces or tabs followed by a newline as a blank line in `leading_blanks` and
    `set_leading_blanks`.
  - Done when: whitespace-only and empty separator lines give identical results.

- [architect] **`--sort-grouped` with `--toml-inline-tables section` is not a fixed point**
  (medium)
  - Where: `src/toml_sort.rs:280-313`, `:229-274`; pass order at `src/toml_fmt.rs:127` (sort)
    then `:147` (promote).
  - What goes wrong: a group-opening blank belongs to a wide inline table that promotion then moves
    out of the body, so pass 2 sees one group where pass 1 saw two and sorts differently.
  - Fix: decide groups after promotion, or promote before sorting.
  - Done when: the reported input (`--sort-deps --sort-grouped --toml-inline-tables section
    --toml-max-width 60`) is idempotent.

- [builder] **The second line of a carried comment is not indented** (low)
  - Where: `src/toml_fmt.rs:2481-2497`, `:1015-1027`, `:438-449`.
  - What goes wrong: with `--toml-indent-entries`, `[t]` / `x = { a = 1 # i\n} # c` gives an
    unindented `# c`, which the next pass indents.
  - Fix: build the merged second line with the current indent.
  - Done when: that input is a fixed point under `--toml-indent-entries`.

- [builder] **Comment text loses Unicode whitespace** (low)
  - Where: `src/toml_fmt.rs:2454-2466` (`trim()` at `:2456`), `:1435-1443`.
  - What goes wrong (reproduced): `#<NBSP>nbsp` becomes `# nbsp`, and a trailing U+3000 is dropped.
  - Fix: trim only ASCII space and tab.
  - Done when: a test with NBSP, U+2028 and U+3000 at comment edges keeps them.

- [builder] **A blank line is kept after a final comment but not after a final value** (low)
  - Where: `src/toml_fmt.rs:620-634`, `:1449-1452`.
  - What goes wrong: `a = 1\n# end\n\n\n` keeps one trailing empty line, while `a = 1\n\n\n` keeps
    none.
  - Fix: drop trailing blank lines after the last comment outside a directive region.
  - Done when: both inputs end in exactly one newline.

- [builder] **The TOML 1.0 lint reports a repeated header-key escape once** (low)
  - Where: `src/toml_lint.rs:64-68`, `:138-140`.
  - What goes wrong: `[["\e"]]` twice under `--toml-version 1.0 --check` reports only the first
    line, so each fix reveals the next.
  - Fix: scan each table or element header through its own span.
  - Done when: both sites are reported.

- [builder] **Display width is summed per `char`** (low)
  - Where: `src/toml_width.rs:10-23`.
  - What goes wrong: `⚠️` (U+26A0 U+FE0F) is measured as 1 column where terminals and
    `UnicodeWidthStr::width` give 2, so `--toml-align-comments` and wrapping are off by one.
  - Fix: measure runs with `UnicodeWidthStr::width`, splitting around tabs.
  - Done when: an alignment test with an emoji presentation sequence lines up.

## Rust passes

- [builder] **The paragraph pass edits inside a `#[rustfmt::skip]` statement** (medium)
  - Where: `src/rust_pass/paragraphs.rs:220-254` (`Planner`, `plan`), `:65-80` (`rewrite` applies
    `breaks` without checking `protected`), `src/rust_pass/skip.rs:6-53` (no call, method-call,
    assign, struct or return kinds). `src/rust_pass/attributes.rs:376-380` does it right.
  - What goes wrong (reproduced): `#[rustfmt::skip]` on `xs.iter().for_each(|x| { let a = 1;
    go(a); });` still gets a blank line inserted inside the closure.
  - Fix: override `visit_stmt` in `Planner`. When `contains_skip(stmt)`, protect the span and do not
    descend.
  - Done when: skip fixtures cover a call, a method chain, `match`, `if`/`else`, a loop and a macro
    statement with multi-statement bodies (TESTING.md).

## Runs, errors and panics

- [architect] **A panic loses results or kills the run** (medium)
  - Where: `Cargo.toml` `[profile.release]` `panic = "abort"`; `src/pool.rs:72-90` (the calling
    thread runs `work` with no `catch_unwind`; a joined panic discards the worker's state);
    `src/runner.rs:1375-1381`.
  - What goes wrong: in a release build any worker panic aborts the process with SIGABRT and no
    report, which makes `Error::ThreadPanicked` and the poison handling dead code. In a debug build a
    panic on the calling thread exits 101 past the JSON envelope, and a panic on a worker drops the
    `changed` outcomes and cache fingerprints of files it had already rewritten.
  - Fix: choose one policy. Either unwind in release and wrap each job in `catch_unwind` so state
    survives and the panic is reported per file, or keep `abort` and delete the unwinding machinery,
    documenting that a panic is fatal.
  - Done when: a pool test with a panicking job at `workers = 1` and `workers > 1` gets the chosen
    outcome, and a release-mode test pins the exit behaviour.

- [builder] **Outcomes of files already rewritten are dropped when a later step fails** (low)
  - Where: `src/runner.rs:1409-1476` (`path_attribute_modules(..)?`, `prepare_rust_plan(..)?` after
    the pool), `src/runner.rs:2872` (`write_chunk(..)?` drops earlier chunks' `changed`).
  - What goes wrong: a spawn failure after 300 rewrites reports one error and exit 2, but no
    outcomes, no counts and no cache records, so `--restage` never sees those files.
  - Fix: turn those failures into entries in `errors` and still return the accumulated outcome.
  - Done when: a test with a failing second spawn (rustfmt shim) still reports the rewritten files.

- [builder] **Unverified files count as clean, and unreadable files in JSON check exit 1** (low)
  - Where: `src/runner.rs:2557-2560`, `:2925-2928` (`unconfirmed` only feeds `record_clean`),
    `:2514-2519` (`check_one` returns `NeedsFormatting` for an unreadable file), `:2883-2890`
    (`unsettled` gives only a note `-q` hides).
  - What goes wrong: a file rustfmt returned no text for is counted as processed with exit 0. An
    unreadable file in `--check --message-format json` reports "needs formatting" (exit 1) instead
    of an error (exit 2). An oscillating file is written as formatted, and the next `--check` fails.
  - Fix: warn on `unconfirmed`, report unreadable files as errors, and consider failing `--check`
    for unverified files.
  - Done when: JSON variants of the unreadable-file tests assert exit 2, and a rustfmt shim covers
    `unconfirmed` and `unsettled`.

- [builder] **rustfmt subprocesses: a broken pipe hides the diagnostic, and nothing times out**
  (low)
  - Where: `src/runner.rs:4693-4704` (`write_all(..)?` returns before `wait_with_output`), every
    spawn site (`:2691`, `:3026`, `:3054`, `:3466`, `:4683`).
  - What goes wrong: a rustfmt that rejects an argument and exits before reading a stdin over 64 KiB
    gives "Broken pipe" instead of its own message, and the child is left unreaped. A hung rustfmt or
    a cargo waiting on a lock blocks its worker forever, and `--fail-fast` cannot cancel it.
  - Fix: on a write error, still wait and prefer the child's stderr (or feed stdin from a thread).
    Add a deadline that kills the child, or document that there is none.
  - Done when: a shim that exits at once on a 100 KiB stdin yields its own message.

## Selection and git

- [architect] **`--staged --check` judges the working tree, not the staged blob** (medium)
  - Where: `src/git.rs:346-371`, `:189-196`, `src/selection.rs:313-318`, `src/lib.rs:212-222`.
  - What goes wrong: stage an unformatted file, then let format-on-save fix the working copy without
    staging it. `--staged --check` sees clean bytes and exits 0, and the hook commits the unformatted
    blob. In restage mode a drifted file is formatted only in the working tree.
  - Fix: for drifted paths under `--check` or restage, evaluate the index blob (`git show :path`) or
    fail the run.
  - Done when: a test stages DIRTY, rewrites the working file to CLEAN, and asserts
    `--staged --check` exits 1.

- [builder] **`hook install` and `hook uninstall` destroy edits to an installed hook** (medium)
  - Where: `src/hook.rs:150-152`, `:181-183` (the script says "Editing this file is fine"),
    `:244-251`, `:294-296`.
  - What goes wrong: any file with the `# rust-formatter-hook:` marker counts as ours. Re-installing
    (to upgrade or change mode) overwrites the user's added lines and reports "upgraded"; uninstall
    deletes them.
  - Fix: treat a marked file whose bytes match no generated version as foreign, or back it up before
    rewriting, and stop promising that edits are safe.
  - Done when: a test plants a marked hook with an extra line and pins the outcome (refuse, back up,
    or overwrite with a notice).

- [builder] **`hook install` writes into a shared `core.hooksPath` without notice** (low)
  - Where: `src/git.rs:156-178`, `src/hook.rs:221-259`.
  - What goes wrong: a global `core.hooksPath` installs the hook for every repository that shares
    it, and a framework directory such as `.husky/_` gets it written into generated output.
  - Fix: say so, or require confirmation, when the hooks directory lies outside this repository's git
    directory.
  - Done when: a test with an absolute `core.hooksPath` outside the repository pins the message.

- [builder] **The `$HOME` boundary compares an uncanonicalised `HOME`** (low)
  - Where: `src/detector.rs:271-278`, `src/cargo_config.rs:183-188`.
  - What goes wrong: with `/home` a symlink to `/var/home`, the canonical ancestors never match
    `HOME`, so a stray `~/Cargo.toml` owns every scratch directory below it. The README says the
    search never reaches `$HOME`.
  - Fix: canonicalise the home directory once in `Boundary`.
  - Done when: a `Boundary::with_home` test with a symlinked home stops there.

- [builder] **`collapse_targets` is quadratic in explicit paths** (low)
  - Where: `src/selection.rs:437-444`, `:468-487`.
  - What goes wrong: `rust-formatter $(git ls-files '*.rs')` over tens of thousands of files makes
    hundreds of millions of path comparisons.
  - Fix: the list is sorted, so compare each candidate only with its possible ancestors.
  - Done when: a 30k-path `--list-files` run is linear in a benchmark.

## Configuration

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

- [builder] **A metadata table written as an inline table is refused** (medium)
  - Where: `src/settings.rs:970-986` (`item.as_table()`).
  - What goes wrong: `[package.metadata]` / `rust-formatter = { sort-deps = true }` is valid for
    cargo, but every run exits 2 with "`[package.metadata.rust-formatter]` is not a table".
  - Fix: accept `as_table_like()` and convert it before deserialising.
  - Done when: inline and dotted-key metadata forms load in a test.

- [builder] **Relative paths in `$CARGO_HOME/config.toml` resolve against `$CARGO_HOME`** (low)
  - Where: `src/cargo_config.rs:56-58` (home layer base), `:93-96`.
  - What goes wrong: cargo resolves config-relative paths against the parent of the directory that
    holds the config, so `[http] cainfo = "certs/ca.pem"` in `~/.cargo/config.toml` means
    `~/certs/ca.pem`. This tool looks in `~/.cargo/certs/ca.pem`.
  - Fix: use `home.parent()` as the base for the home layer.
  - Done when: a unit test with a relative `cainfo` in a temporary `CARGO_HOME` resolves like cargo.

- [builder] **Cargo's config `include` is not followed** (low)
  - Where: `src/cargo_config.rs:114-125`.
  - What goes wrong: a proxy, offline flag or CA bundle set in an included file is ignored by
    `--full-versions`.
  - Fix: resolve `include` relative to the including file, with a depth limit, as lower-priority
    layers. Otherwise document the limit.
  - Done when: a test reads `[net] offline` from an included file.

- [builder] **The toolchain pin search stops at the workspace root** (low)
  - Where: `src/toolchain_file.rs:30-49`, `src/settings.rs:994-1010`.
  - What goes wrong: in a monorepo with `/repo/rust-toolchain.toml` and a workspace at `/repo/rust/`,
    cargo uses the pin and this tool does not.
  - Fix: search for the pin up to the repository boundary; keep the workspace-root stop for
    `rust-formatter.toml`.
  - Done when: `--print-settings sub` shows the pin from above the workspace.

- [builder] **Settings discovery climbs into shared parent directories** (low)
  - Where: `src/settings.rs:994-1010`, `src/detector.rs:250-285`, `src/toolchain_file.rs:30-49`.
  - What goes wrong: with no `.git` and no manifest, a `/tmp/rust-formatter.toml` or
    `/tmp/rust-toolchain.toml` planted by another local user applies to anyone formatting
    `/tmp/scratch`.
  - Fix: without a repository or workspace boundary, stop at the start directory or at the first
    directory the current user does not own.
  - Done when: a test with a config in a non-repository parent ignores it.

- [builder] **List values are rendered with Rust `Debug` escaping** (low)
  - Where: `src/settings.rs:169-172`; parsed back at `src/rustfmt_config.rs:159-162`,
    `src/cli.rs:1410-1423`.
  - What goes wrong (confirmed for `"cafe\u{301}/"`): a combining mark renders as `\u{301}`, which
    is not valid TOML, so an `ignore` list with a decomposed accent fails with
    `PatternListExpected`.
  - Fix: render with `toml_edit::Value::from(text)`.
  - Done when: a round-trip test with a combining mark passes.

- [builder] **Empty and bare-word `RUST_FORMATTER_*` values fail** (low)
  - Where: `src/settings.rs:533-551`, `:278-296`, `:374-378`; `docs/configuration.md:151`.
  - What goes wrong: `RUST_FORMATTER_CACHE=` from an unset CI variable exits 2, and
    `RUST_FORMATTER_PRESET=cargo` fails although the docs suggest it works. The preset variable is
    also missing from `-v`.
  - Fix: treat an empty value as unset, and wrap a bare scalar into a one-element list for list
    settings.
  - Done when: env tests cover empty, bare-word, bad-number and out-of-range values (TESTING.md).

- [builder] **`--print-settings` names only the last layer for merged values** (low)
  - Where: `src/settings.rs:386-413`, `:1022-1062`, `src/cli.rs:1467-1475`.
  - What goes wrong: an `exclude` list built from workspace and package metadata reports
    "from: package metadata", and `--config ignore=["a"]` renders as a string, not an array.
  - Fix: record provenance per element or key, or label merged fields as such.
  - Done when: a test with a list set in two layers shows both.

## Dependency versions and the registry

- [builder] **`--upgrade-incompatible` turns `0.0` into a tilde requirement** (medium)
  - Where: `src/semver.rs:104-114` (prefix fixed at parse time), `:150-155` (`render` ignores the
    target), `src/versions.rs:245-253`.
  - What goes wrong: `foo = "0.0"` with `--upgrade --upgrade-incompatible` and `foo 3.1.0` published
    becomes `"~3.1.0"`, which forbids later 3.x minors. The `~` was only needed while the result
    stayed at `0.0.x`.
  - Fix: choose the operator in `render` from the target version.
  - Done when: a table-driven test over `0.0`, `^0.0`, `0.1`, `~1.2`, `=1.2.3` and `1.*` checks
    each rendering, end to end through the mock registry.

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

- [builder] **A repository-chosen toolchain name reaches `rustup` as an option** (low)
  - Where: `src/toolchain_file.rs:54-88`, `src/settings.rs:910-924`, `src/toolchain.rs:257-263`,
    `:314-331`, `:360-363`, `:383-399`.
  - What goes wrong: `channel = "--override"` in a cloned repository's `rust-toolchain.toml` becomes
    `rustup toolchain install --override --component rustfmt` after `--install-toolchain` or a `y`
    at the prompt. The prompt also prints the channel and rustup's stderr unfiltered.
  - Fix: accept only rustup's channel grammar (no leading `-`, no path separators, no control
    characters) at the settings boundary, and pass `--` before positional names.
  - Done when: a shim test logging one argument per line shows a dash-prefixed channel refused.

- [builder] **Plain `--full-versions` reports `=x.y.z` as pinned** (low)
  - Where: `src/versions.rs:318-327`, `src/runner.rs:930`.
  - What goes wrong: without `--upgrade`, every `=1.0.0` is counted as "left alone (pinned)" with a
    hint to pass `--upgrade-pinned`, which does nothing without `--upgrade`. `docs/versions.md` says
    `Pinned` applies only under `--upgrade`.
  - Fix: return `AlreadyComplete` unless upgrading.
  - Done when: a plain run's stderr for an `=` requirement is asserted.

- [builder] **The index cache ignores `--no-cache` and is written under `--check`** (low)
  - Where: `src/registry.rs:160`, `:244-246`, `:507-509`, `src/runner.rs:232-241`.
  - Fix: pass the run's cache flag into `RegistryOptions`.
  - Done when: the registry cache directory is empty after `--no-cache` and after `--check`.

- [builder] **A proxy URL with credentials is echoed in an error** (low)
  - Where: `src/registry_http.rs:311-316`.
  - What goes wrong: a rejected `http://user:pass@host` proxy prints the password to stderr and CI
    logs.
  - Fix: redact userinfo before formatting.
  - Done when: a unit test with a bad proxy URL shows no password.

- [builder] **`on_path` takes any file named `rustfmt` or `cargo`** (low)
  - Where: `src/toolchain.rs:422-427`, `:239-243`.
  - What goes wrong: a non-executable file earlier in `PATH` shadows the real binary, and a relative
    `PATH` entry such as `.` picks up a binary planted in the repository being formatted.
  - Fix: require the execute bit on Unix and skip relative entries.
  - Done when: a unit test with a non-executable `rustfmt` earlier in `PATH` skips it.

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

- [builder] **Diffs and listed paths have their escape bytes stripped when colour is off** (medium)
  - Where: `src/output.rs:66` (`strip_str` on all product text), `src/lib.rs:188`, `:284`, `:298`.
  - What goes wrong (reproduced): a source line holding a raw ESC sequence loses it in a piped
    `--check` diff, so the diff shows a line that is not in the file. A file name with ESC bytes is
    listed as a path that does not exist. With colour on, the same bytes reach the terminal raw.
  - Fix: paint only when colour is on and write content and paths untouched; escape control
    characters in names and content when painting.
  - Done when: tests with ESC in content and in a file name compare piped output with the bytes.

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

- [builder] **`--print-settings` aborts on a closed pipe** (medium)
  - Where: `src/cli.rs:1877` (`print!`).
  - What goes wrong (reproduced 6 of 6): `rust-formatter --print-settings | true` panics with
    "failed printing to stdout: Broken pipe" and aborts with a core dump (exit 134).
  - Fix: route it through the existing `emit` helper that tolerates a broken pipe.
  - Done when: a test pipes `--print-settings` into a closed reader and gets a clean exit.

- [builder] **`--list-files` drops selection warnings** (low)
  - Where: `src/lib.rs:166`, `:187`; `README.md:189`.
  - What goes wrong: the orphan-branch `--since` fallback warning is printed by `-l` and `--check`
    but not by `--list-files`, and its JSON form has `"warnings": []`.
  - Fix: emit `plan.warnings` before the listing and include them in the JSON report.
  - Done when: an orphan-branch test compares `--list-files` with `-l`.

- [builder] **Non-UTF-8 file names are lossy and crash rustfmt** (low)
  - Where: `src/report.rs:309`, `:376`, `:408`, `src/lib.rs:188`, `:284`.
  - What goes wrong: `bad\xff.rs` is listed with U+FFFD, a name with a newline is ambiguous in
    `--list-different | xargs`, and `--check` hands rustfmt a non-UTF-8 argument, so rustfmt panics.
    The result is a `tool-failed` error with no path, and a `rustc-ice-*.txt` file is left in the
    user's working directory.
  - Fix: report non-UTF-8 paths per file as an error with the lossy name, set `RUSTC_ICE=0` on the
    spawned rustfmt, and offer NUL-separated listings or document the limit.
  - Done when: a test with a non-UTF-8 file name gets a per-file error and leaves no ICE file.

- [builder] **A run with per-file errors prints no summary** (low)
  - Where: `src/lib.rs:305`.
  - What goes wrong: a write run that reformats some files and then hits one unparseable file shows
    only the errors, so the user cannot tell what was rewritten.
  - Fix: print the summary with an error count even when errors exist.
  - Done when: a mixed-outcome test asserts both the summary and the errors.
