---
paths:
  - README.md
  - docs/**
---

# Documentation and roadmap

- `README.md` is the overview and CLI tour; `docs/configuration.md`, `docs/toml-style.md`,
  `docs/versions.md` and `docs/editors.md` are the reference. A behaviour change updates the page
  that describes it in the same commit.
- Every fenced `toml` block is executed by `tests/doc_tests.rs` and needs an `rf:` annotation (see
  the testing rule). A new `.md` under `docs/` is picked up automatically.
- `docs/ROADMAP.md` is permanent and indexes the open-work files by kind, each present only while
  it has entries: `BUGS.md` (wrong output, lost content, crashes), `TESTING.md` (tests that would
  not catch what matters), `QUALITY.md` (dependencies, error types, tooling, docs drift). A file
  for a kind is created with its first entry and a row in the index; the last entry of a kind takes
  its file and row with it.
- Entries read `- [builder|architect] **Title** (high|medium|low)` with locations, what goes wrong,
  the direction of the fix and what done means, ordered by severity. `architect` needs design room;
  `builder` is local and well specified.
- A finished entry is deleted in the commit that finishes it, never ticked.
