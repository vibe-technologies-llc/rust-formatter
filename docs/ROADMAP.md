# Roadmap

Open work only. A finished entry is deleted in the same commit as the change that finishes it, never
ticked off; git history is the record. Read this before starting new work, and add newly found work
to the file that owns its kind rather than leaving it in a commit message.

**This file is permanent.** It stays when every list below is empty: the last entry of a kind takes
its file and its row in the table with it, and this file then says there is no open work. Nothing
deletes `docs/ROADMAP.md`, and `the_roadmap_is_kept` in `tests/doc_tests.rs` fails if it goes.

| File | Holds |
| --- | --- |
| [BUGS.md](BUGS.md) | Wrong output, lost content, crashes and unsafe behaviour in code that ships |
| [TESTING.md](TESTING.md) | Tests, oracles, generators and fuzzing that would not catch the bugs that matter |
| [QUALITY.md](QUALITY.md) | Dependencies, error types, dev tooling and documentation that change no behaviour |

A file for another kind of work is created when its first entry arrives, with a row here.

## Reading an entry

`- [builder] **Title** (severity)` followed by its locations, what goes wrong, the direction of the
fix and what *done* means. Within a section, entries are ordered by severity, highest first.

| Tag | Meaning |
| --- | --- |
| `architect` | Needs design room: cross-cutting, a format or layout rule, concurrency, a change of contract |
| `builder` | Local and well specified: one function or module, with a test beside it |

Severities: **high** is wrong output or lost work on plausible input; **medium** is an edge-case
bug, an unsafe default or important behaviour with no test; **low** is maintainability, drift or a
minor inefficiency.

Every "done when" names the regression test that would have caught the problem. The change is not
done until that test exists and fails on the code as it was.
