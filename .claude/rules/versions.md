---
paths:
  - src/versions.rs
  - src/registry.rs
  - src/registry_http.rs
  - src/semver.rs
  - src/cargo_config.rs
  - docs/versions.md
  - tests/full_versions_tests.rs
---

# Dependency versions (`--full-versions`)

Opt-in. Completes partial requirements (`"4.6"` to `"4.6.6"`) keeping the `^`/`~`/`=` operator and
cargo's meaning for it; `--upgrade` also bumps complete ones. The guarantees in `docs/versions.md`:

1. a requirement is only rewritten to a version the registry offers (yanked ones excluded unless
   allowed);
2. the major version cargo would resolve never changes unless `--upgrade-incompatible`;
3. the manifest's `rust-version` is never raised unless `--ignore-rust-version`;
4. every dependency considered is completed, already complete, or skipped with a `SkipReason`;
5. a dependency not from the registry is never touched (`[patch]` / `[replace]` are out of scope);
6. a failure of the registry itself stops the run before any file is written; a crate the registry
   lacks is a skip.

## Implementation

- Requirements across every manifest are resolved in one batch before formatting starts, each crate
  requested once (`RegistryLookup` memoises per name), concurrency from `-j`.
- Per crate, `registry.rs` tries its own cache (under
  `$XDG_CACHE_HOME/rust-formatter/<host>-<hash of the normalised base URL>`, base replaced by
  `RUST_FORMATTER_REGISTRY_CACHE_DIR`), then cargo's on-disk index (read, never written), then a
  conditional `GET` seeded with either one's `ETag`. Offline, only the two caches are read. A failed
  cache read or write only costs a fetch. Directories keyed by a bare host from an older version are
  ignored, not migrated: the cache is disposable.
- The run's cache flag reaches the registry as `RegistryCache`: `--no-cache` is `Off` (no read, no
  write), `--check` is `ReadOnly`, anything else `ReadWrite`.
- Cargo's directory hash is cargo-version dependent and is not reproduced. Every `<host>-*/.cache`
  of the base URL's host is a candidate and, per crate, the file with the newest mtime wins. `RUST_FORMATTER_CRATES_IO_URL`
  overrides the index base URL for tests.
- Network settings follow cargo: `.cargo/config.toml` layers from the formatted path upward, then
  `$CARGO_HOME`, with environment overriding (`cargo_config.rs`). Proxies (`http`, `https`,
  `socks5`, `socks5h`), timeouts, retries with backoff and jitter, `Retry-After` capped at 60s, at
  most two same-host `https` redirects.
- TLS uses the platform's trust store (`ureq` with `platform-verifier`); a CA bundle from
  `http.cainfo` / `CARGO_HTTP_CAINFO` / `SSL_CERT_FILE` replaces it.
- The User-Agent is `rust-formatter/<version>` and nothing else.
- `404`, `410`, illegal names, offline misses and replaced sources are skips; any other non-`200`/
  `304` status, transport or TLS failure is exit `2`.
