# Library cache

Approved on 2026-12-27.

## Intent

Cadence should show the library at start without opening every music file again. Today each start
lists the folder and reads the tags and length of every file in it.

## Goals

- At start, list the folder and compare each file's size and timestamps with the saved ones. Open
  only new and changed files. Deleted files disappear.
- "Scan for music" still reads everything and refreshes the cache. This covers what the comparison
  cannot see, such as a codec installed since.
- A cache that is missing, damaged or from another version of Cadence leads to a full scan, which
  rebuilds it.

## Non-goals

- Watching the folder while Cadence is open.
- Caching folders other than the user's music folder. Those are read in full, and leave the cache
  alone.

## Constraints

- Music files are never changed.
- The cache is one file in `<cache dir>/com.github.encodedhelmet.Cadence`, written with
  `files::replace`, off the interface thread, and only when something changed.
- Failing to read or write the cache is logged and never fails a scan.

## Approaches

1. **List the folder, and read only what changed (picked).** Costs a listing at each start, but the
   library is always right.
2. **Show the saved library without looking at the folder.** Quickest, but new songs stay hidden and
   deleted ones stay listed until the user scans.
3. **Watch the folder.** Only works while Cadence is open, so it does not help at start.

## Left to the builder

The file format, the names, and how the timestamps are compared.

## Tests and documentation

Test unchanged, edited, added and deleted files, a damaged cache, one of another version, a forced
scan, and a folder that is not cached. Update `README.md` and `CLAUDE.md`, including its known gaps.
