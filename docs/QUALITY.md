# Quality

Dependencies, error types, dev tooling and documentation that change no behaviour. Found by the
audit of 2026-12-07 at `dd65393`. See [ROADMAP.md](ROADMAP.md) for the entry format.

## Dependencies

- [architect] **`ureq`'s default TLS stack builds a C library** (medium)
  - Where: `Cargo.toml` (`ureq = { version = "3.6.0", features = ["json", "platform-verifier",
    "socks-proxy"] }`), `fuzz/Cargo.toml:21`, `.pre-commit-hooks.yaml:10`.
  - What goes wrong: the default `rustls` feature pulls in `aws-lc-rs` and `aws-lc-sys`. The latter
    is compiled with `cc`, and on some targets cmake or NASM. Every `cargo install`, every pre-commit
    `language: rust` build and every `cargo fuzz` build needs a C toolchain, against the pure-Rust
    policy. The `json` feature is unused: `src/registry_http.rs` never calls `read_json` or
    `send_json`.
  - Fix: `default-features = false` on `ureq` with a pure-Rust rustls crypto provider, or make the
    HTTP stack an off-by-default feature so the formatter core builds without C. Drop `json`.
  - Done when: `cargo tree --locked -i aws-lc-sys` (and `-i cc`) finds nothing for the default
    features.

- [builder] **Maps keyed by manifest-supplied crate names use `ahash`** (low)
  - Where: `src/versions.rs:9`, `:176`, `:389`.
  - What goes wrong: crate names come from repository manifests, which are external input. The
    project rule keeps the standard DoS-resistant hasher for those keys, even though ahash's random
    seed makes flooding impractical.
  - Fix: use `std::collections::HashMap`/`HashSet` there.
  - Done when: no `AHash*` is keyed by a name read from a manifest.

- [builder] **`serde_json` is listed twice** (low)
  - Where: `Cargo.toml` `[dependencies]` and `[dev-dependencies]`.
  - Fix: remove the dev-dependency entry.
  - Done when: `serde_json` appears once.

## Error types

- [builder] **`Error::Config` wraps a formatted message** (low)
  - Where: `src/error.rs:143-144`; built at `src/settings.rs:290`, `:511`, `:547`, `:557`, `:574`,
    `:594`, `:880`, `:980`.
  - What goes wrong: eight unrelated failures share `Config { path, message: String }` and the
    diagnostic code `config`, so JSON consumers cannot tell them apart. This is the catch-all the
    error convention forbids.
  - Fix: one variant per failure with typed fields and its own diagnostic code.
  - Done when: `Error::Config` is gone and each former site has a named variant.

## Duplication

- [builder] **Comment detection is written twice** (low)
  - Where: `src/toml_sort.rs` (`inline_table_has_comment`, `value_has_comment`, `key_has_comment`,
    `decor_has_comment`) and the private equivalents in `src/toml_fmt.rs`.
  - What goes wrong: the sorter and the layout pass decide "this body holds a comment" with separate
    copies, so a fix to one (a new decor slot, a nested container) can miss the other.
  - Fix: move one implementation into a shared module (`toml_scan` fits) and call it from both.
  - Done when: one set of functions remains and both passes' comment tests still pass.

## Dev tooling

- [builder] **`just clean` and `xtask corpus` handle paths and refs loosely** (low)
  - Where: `Justfile:5`, `:76` (`rm -rf {{corpus_tmp}}` unquoted); `xtask/src/corpus.rs:195-206`,
    `:537-545`; `xtask/src/cargo.rs:264`.
  - What goes wrong: an `XDG_CACHE_HOME` with a space makes `just clean` delete the wrong
    directories. A failed or interrupted `git worktree remove` leaves stale `.git/worktrees/ref*`
    entries, because its exit status is never checked. A `--ref` starting with `-` is parsed by git
    as an option, and the reference build has no `--locked`.
  - Fix: quote the substitution; run `git worktree prune` before adding; check the removal status;
    pass `--` before the ref; build the reference with `--locked` where it has a lockfile.
  - Done when: `just clean` with a spaced cache path removes only the corpus directory.

## Documentation drift

- [builder] **The README and docs promise behaviour the code does not have** (low)
  - Where and what:
    - `README.md:319-321`: `Format failed: ..` and `Nothing to format` cannot be reached as
      described. A plain directory with nothing to format gives an error and exit 2.
    - `README.md:1005`: an unparseable file is described as one `<path>:<line>:<column>: <message>`
      line; the real output is prefixed `Error:` with a multi-line snippet.
    - `README.md:394`: says every JSON `path` is absolute; stdin mode reports `<stdin>` or
      `--stdin-filepath` as typed.
    - `README.md:399`: says errors are data, not prose; TOML 1.0 and `--full-versions` findings
      arrive as prose in `warnings`, with a baked-in `warning: ` prefix.
    - `README.md:442`: says `--stdin` leaves stderr empty; warnings go to stderr outside JSON mode.
    - `docs/versions.md:298`: shows `"path": "Cargo.toml"`; the output is absolute.
    - The README's symlink statement omits that `--files-from` follows file symlinks.
    - `src/lib.rs:95-108`: the `run_reporting` doc says it returns rewritten paths and that
      `--watch` needs them; under `--check` they are paths that would change, and watch never calls
      it.
  - Fix: correct each statement, or change the behaviour where the BUGS.md entries do.
  - Done when: each statement matches a run of the current binary.
