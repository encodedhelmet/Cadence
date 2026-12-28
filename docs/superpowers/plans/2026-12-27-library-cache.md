# Library Cache Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** At start, open only the music files that are new or changed since the last scan.

**Architecture:** A new module, `src/library_cache.rs`, loads and saves tracks with a stamp of each file. `library.rs` lists the folder as before and takes tracks whose stamp still matches from the cache. `App` uses the cache only for the user's music folder, and ignores its contents when the user presses "Scan for music".

**Tech Stack:** serde and serde_json, both already dependencies.

**Spec:** `docs/superpowers/specs/2026-12-27-library-cache-design.md`

## Global Constraints

- Never change music files. Write the cache with `files::replace`, off the interface thread, and only if its contents changed.
- Cache file: `<cache dir>/com.github.encodedhelmet.Cadence/library.json`.
- A cache problem is logged with `tracing` and never fails a scan.
- New source files start with the SPDX line and a `//!` line. No new dependencies.
- Run cargo in the toolbox: `toolbox run -c cadence-dev bash -lc 'cd /var/home/user/Projects/Cadence && CARGO_TARGET_DIR=$HOME/.cache/cadence-dev/combined just test'`.

## Review Focus

- A tag editor that restores the modification time: the edit must still show. The stamp includes the change time (ctime).
- A file that could not be read, for example for want of a codec: it must be tried again at the next start. Tracks without a duration are not cached.
- A file name that is not UTF-8: it must be cached like any other, and not make saving fail.
- A file edited while it is scanned: the stamp is taken before reading, so the next start reads it again.
- A cache folder that cannot be written: the library must still load.

Task 1 has tests for all of these but the race, which the order of the calls settles.

---

### Task 1: Scan with a cache

**Files:**
- Create: `src/library_cache.rs`
- Modify: `src/main.rs` (`mod library_cache;`), `src/library.rs`, `src/model.rs`, `src/files.rs`, `src/playlists.rs`
- Test: in `src/library_cache.rs`

**Interfaces:**
- Produces, in `library_cache.rs`:
  - `Stamp { size: u64, modified: (i64, i64), changed: (i64, i64) }`, seconds and nanoseconds from `MetadataExt`; `Stamp::of(path: &Path) -> Option<Stamp>` follows links
  - `Entry { stamp: Stamp, track: Arc<Track> }`, and `type Entries = HashMap<TrackId, Entry>`
  - `Cache::new(path: PathBuf) -> Cache` (`Debug, Clone`), `Cache::load(&self) -> Entries` (empty if unusable), `Cache::save(&self, &Entries) -> anyhow::Result<()>` (creates the folder)
- Produces, in `library.rs`: `scan_cached(dir: &Path, cache: &Cache, fresh: bool) -> Result<Vec<Arc<Track>>, String>`. `scan(dir)` keeps its signature and uses no cache.

- [ ] **Step 1: Write the failing tests.** Each uses a temporary music folder with `wav(1)` files and a cache in another temporary folder. To tell a cached track from one that was read, the helper `mark` loads the cache, sets every title to "cached" and saves it.
  - `unchanged_files_are_not_read_again`: scan, `mark`, scan: titles are "cached". With `fresh`, titles are `None`, and so are those of the scan after it.
  - `changed_files_are_read_again`: `mark`, rewrite one file with other contents of the same size and restore its modification time with `File::set_modified`: only that title is `None`.
  - `files_come_and_go`: `mark`, add `c.wav`, delete `a.wav`: the result is `b` (cached) and `c` (read), in that order, and `load()` has exactly those two keys.
  - `unusable_caches_are_rebuilt`: with the file holding `garbage`, `{}`, and a valid document whose version is `"0"`, `load()` is empty, the scan finds all tracks, and `load()` then has them.
  - `unreadable_tracks_are_tried_again`: `broken.mp3` holding `garbage` is in the scan's result but not in `load()`.
  - `odd_names_are_cached`: a file named by the bytes `b"\xff.wav"` is in `load()` after a scan.
  - `an_unchanged_cache_is_not_written`: the inode of the cache file is the same after a second scan, and differs after a file was added.
  - `a_cache_that_cannot_be_written_does_no_harm`: with a cache path below a regular file, the scan still returns all tracks.
- [ ] **Step 2: Run `just test library_cache`.** Expected: does not compile, as `Cache` is missing.
- [ ] **Step 3: Implement.**
  - Move `StoredPath` with its two conversions from `playlists.rs` to `files.rs` as `pub`, and use it from both.
  - Derive `Serialize, Deserialize` for `Track`, with `id` skipped and filled in by `load` from the entry's path.
  - Document: `{ version: String, tracks: [{ path: StoredPath, stamp, track }] }`, compact JSON. The version is `env!("CARGO_PKG_VERSION")`, since any release may read tags differently; another version counts as unusable.
  - `read_all` takes the old `Entries` and returns each track with its `Option<Stamp>`. A worker takes the stamp first, then uses the entry if its stamp is equal, or calls `metadata::read`.
  - `scan` and `scan_cached` share the folder checks and listing. `scan_cached` passes empty entries to `read_all` if `fresh`, builds the new entries from tracks with a stamp and a duration, and saves them if they differ from what was loaded. Log how many files were read.
- [ ] **Step 4: Run `just test` and `just check`.** Expected: all pass. A warning that `scan_cached` is unused is settled by Task 2, so commit both together if clippy rejects it.
- [ ] **Step 5: Commit** as "Cache what a scan reads".

### Task 2: Use it in the app

**Files:**
- Modify: `src/app/mod.rs`, `src/app/browsing.rs`, `src/library.rs`, `src/main.rs`, `README.md`, `CLAUDE.md`
- Test: `src/app/tests/browsing.rs`

**Interfaces:**
- Consumes: `Cache::new`, `library::scan_cached`.
- Produces: `App.library_cache: Option<(PathBuf, Cache)>`, the folder it is for and the cache. `App::new` sets `None`, so tests never touch the real one; `init` sets it before scanning.
- Produces: `App::scan(&mut self, fresh: bool)`, `App::rescan(&mut self, fresh: bool)`, and `App::cache_for(&self, dir: &Path) -> Option<Cache>`.

- [ ] **Step 1: Write the failing test** `only_the_music_folder_is_cached`: with `library_cache` set for the fixture's folder, `cache_for` is `Some` for that folder, and `None` for another one.
- [ ] **Step 2: Run `just test only_the_music_folder`.** Expected: does not compile.
- [ ] **Step 3: Implement.**
  - `library::default_dir()` returns an absolute path, taking over the `std::path::absolute` call in `main.rs`, so that `init` and `main` agree on the folder.
  - `scan` calls `library::scan_cached` when `cache_for` gives a cache, or else `library::scan`, inside the existing `spawn_blocking`.
  - `Message::Rescan` passes `fresh: true`. `init` and `open_folder`, also for the folder already open, pass `false`.
- [ ] **Step 4: Update the documentation.**
  - `README.md`, "Use": new, changed and deleted files are noticed at each start; while Cadence is open, press **Scan for music**, which reads every file again.
  - `CLAUDE.md`: a row for `library_cache.rs`; the cache's path; a note that a change to `metadata::read` only shows after "Scan for music" in builds of the same version; remove the known gap "The whole folder is scanned at each start".
- [ ] **Step 5: Run `just check` and `just test`.** Expected: all pass.
- [ ] **Step 6: Try the release build** with separate `XDG_CACHE_HOME`, `XDG_CONFIG_HOME` and `XDG_DATA_HOME`, through the ui-test skill, and `RUST_LOG=cadence=info`. Expected: the first start logs every file as read, the second start none, and both show the same library.
- [ ] **Step 7: Commit** as "Open only changed files at start".
