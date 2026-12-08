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

## Duplication

- [builder] **Comment detection is written twice** (low)
  - Where: `src/toml_sort.rs` (`inline_table_has_comment`, `value_has_comment`, `key_has_comment`,
    `decor_has_comment`) and the private equivalents in `src/toml_fmt.rs`.
  - What goes wrong: the sorter and the layout pass decide "this body holds a comment" with separate
    copies, so a fix to one (a new decor slot, a nested container) can miss the other.
  - Fix: move one implementation into a shared module (`toml_scan` fits) and call it from both.
  - Done when: one set of functions remains and both passes' comment tests still pass.
