# Cadence

A music player for the COSMIC desktop, written in Rust with libcosmic (iced) and GStreamer. It plays the user's music folder, or a folder named on the command line, and follows the COSMIC theme. The app ID is `com.github.encodedhelmet.Cadence`, the license GPL-3.0-only. `README.md` covers features, installation, build dependencies and packaging commands.

## Development environment

Development is on an atomic Fedora, so the tools and libraries are in a toolbox container named `cadence`. Do not install anything on the system itself. Outside the container there is no `cargo` or `just`, so run every command below through it:

```sh
toolbox run -c cadence just check
```

If the container does not exist, create it with the packages that CI uses, and the icons and codecs for running the app:

```sh
toolbox create cadence
toolbox run -c cadence sudo dnf install -y git just cargo clippy rustfmt gcc \
    desktop-file-utils libappstream-glib gstreamer1-devel gstreamer1-plugins-base-devel \
    gstreamer1-plugins-good libxkbcommon-devel wayland-devel \
    cosmic-icon-theme gstreamer1-plugin-libav
```

- When Cadence needs another library or GStreamer plugin, add it to `.github/workflows/ci.yml`, the packages in `packaging/`, `nix/package.nix` and the lists in `README.md` too.
- CI checks with the Rust of Fedora as well, but its release can differ from that of the container, and so can its lints.
- `flake.nix` and `nix/` stay for users of NixOS. `flake.lock` pins their versions, so run `nix flake update`, which needs Nix, on a branch of its own.
- GitHub Actions builds the Flatpak, RPM, Debian, Arch and Nix packages. The container has no tools for these.

## Commands

Inside the container:

```sh
just build-debug      # debug build
just run [DIR]        # release build, then run
just check            # rustfmt, and clippy with warnings as errors
just test [ARGS]      # e.g. `just test queue` for the tests with "queue" in their path
```

- Run `just check` and `just test` before every push; CI runs both.
- One test is ignored because it asks LRCLIB over the network: `just test live -- --ignored`.
- `RUST_LOG=cadence=debug` shows logs.
- The app is single-instance. If Cadence is already open, a new build only passes its folder to that one and exits, so quit it before trying a build.

## How it works

It follows the Elm architecture:

1. `src/model.rs`: `State` holds everything the interface shows. It is plain data.
2. `src/ui/`: views are pure functions of `State`. They emit messages and change nothing.
3. `src/message.rs`: `Message` is the contract between the interface and the engine.
4. `src/app/`: `App` owns the state, player, queue, playlists and settings. `App::handle` in `mod.rs` handles each message and returns tasks for slow work. What takes more than a few lines is in the module for its topic, such as `playback.rs`.

| Module | Purpose |
| --- | --- |
| `player.rs` | Audio through a GStreamer `playbin` |
| `queue.rs` | Play order, shuffle, repeat, history. No I/O |
| `library.rs`, `metadata.rs` | Scan the folder, read tags; search, sort and group into albums and artists |
| `library_cache.rs` | What earlier scans read, so that a start only opens new and changed files |
| `covers.rs` | Small covers for the rows in view, and the art of the current track |
| `playlists.rs` | Playlists and the JSON file they are kept in |
| `import/`, `export/` | M3U8, M3U, PLS, XSPF and WPL files |
| `places.rs` | Paths in JSON that follow the music and home folder |
| `backup.rs` | Settings and playlists in a JSON file, and back |
| `lyrics/` | Lyrics beside the track, in its tags, saved earlier, or from LRCLIB |
| `config.rs` | Settings, kept by cosmic-config |
| `files.rs` | Replaces a file as a whole: playlists, exports, backups, saved lyrics and the library cache. Keeps paths in JSON |
| `ui/mod.rs` | Entry points of the views, and shared helpers |
| `ui/tracks.rs`, `ui/browse.rs` | Track lists; the Albums and Artists pages |
| `ui/selection_bar.rs`, `app/selection.rs` | What can be done with the selected rows. `model::Selection` holds which these are |
| `ui/sidebar.rs` | The sidebar, and dragging playlists in it |
| `ui/now_playing.rs`, `ui/up_next.rs` | The bar at the bottom; the panel of what plays next |
| `ui/lyrics.rs`, `follow.rs`, `lyric_row.rs`, `lyric_timing.rs`, `motion.rs` | Lyrics that follow the music |
| `ui/lyric_sheet.rs` | Lyrics without times: stanzas, names of sections, and how the lines appear |
| `app/volume.rs` | The volume, and asking before it gets loud |
| `ui/virtual_list.rs` | A list that only builds the rows in view |
| `ui/reorder.rs` | Dragging the rows of that list into another order |

Playlists are in `<data dir>/com.github.encodedhelmet.Cadence/playlists.json`, and saved online lyrics in `<cache dir>/com.github.encodedhelmet.Cadence/lyrics`. The library cache is `library.json` in that cache folder.

## Things to know

- A track is identified by its absolute path (`TrackId`). Playlists may name files that no longer exist, and may hold a track more than once, so refer to entries by position.
- In `playlists.json` and backups, paths are relative to the music folder or else the home folder where possible (`places.rs`). In memory they are always absolute. The music folder there is the user's, not one named on the command line.
- Results can arrive late. Player events, positions included, carry a generation, and scans, lyrics and the current cover a request number; stale ones must be ignored. Do the same for new background work.
- Lyrics do not tell a held note from a pause. Most only have the start of a line, and where the last word has an end, it is often just after its start. So only a long intro is shown as a break, and a line stays current until the next one. `lyrics/lines.rs` estimates how long the last word is sung if its end is missing or too close, and gives words that are too short some time of the next, for the light that passes over them.
- lofty leaves fields that it has no `ItemKey` for, such as `SYNCEDLYRICS`, out of a `Tag`. `metadata.rs` gets them back by converting the tag to its own format. Ordinary lyrics of MP3 files are `UnsyncLyrics`, not `Lyrics`.
- lofty rejects a whole file for one malformed ID3 frame. Lyrics and covers are then read again leniently, but `metadata::read` must not do that: it falls back to GStreamer, which can read some dates that lofty would leave out.
- The library cache only covers the user's music folder, and starts over when the version of Cadence changes. After changing `metadata::read` or `Track`, press “Scan for music” to see the effect in a build of the same version. Files without a duration are not cached, so they are tried again at each start.
- lofty can panic on a malformed file. In `metadata.rs`, call it through `guard`, or the scan loses tracks.
- `app/` has modules named `covers`, `lyrics` and `playlists`, like those in `src/`. In `app/mod.rs`, use the full path for the latter, such as `crate::playlists::remove`.
- Keep slow work, such as reading files, decoding pictures and using the network, out of `update` and the views.
- Libraries can have ten thousand tracks. Use `VirtualList` for long lists, not libcosmic's own.
- A scrollable keeps the first ID that it had in its place in the window, whatever `.id()` says later. To scroll it from the engine, give it one ID that never changes, such as `TRACK_LIST`.
- All events that arrived since the last frame are delivered with the cursor where it is now. What was pressed before a quick movement only follows from the `CursorMoved` events, as `virtual_list.rs` does.
- When the rows of a page change, call `State::rows_changed`: it clears the selection and ends a drag.
- iced's image widget with `ContentFit::Cover` draws beyond its bounds. Crop pictures when loading them, as `covers.rs` does.
- libcosmic panics if the number of entries in an open menu changes. `VirtualList` closes the menu of a row when its `MenuKind` changes, so whatever adds or removes entries has to be in there.
- `menu::items` needs `Copy` actions and ours carry paths, so `ui/menus.rs` builds `menu::Tree` directly.
- The sidebar is filled by `App::rebuild_nav`. `ui/sidebar.rs` builds it in place of libcosmic's navigation bar, which cannot be arranged; compare it with libcosmic's `src/widget/nav_bar.rs` and the default `Application::nav_bar` when updating libcosmic. Each rebuild gives every entry a new ID. Entries carry a `Page`, or `NewPlaylistButton` for the button at the end. The bar keeps the focus on a clicked entry even after a rebuild removed it, and selects it again when Enter is released, so `on_nav_select` must ignore entries it does not know.
- A modal dialog keeps the release of the mouse button from the widgets below it. If it can open in the middle of a drag, the dragged widget has to be reset, as `volume_slider` in `ui/now_playing.rs` does.
- The window can be as narrow as 360 px. Check new views at that width as well as wide.
- `build.rs` generates the desktop entry and metainfo in `target/xdgen` from `resources/`.

## Rules for the code

- Never change the user's music files.
- Playlist files, backups and lyrics are untrusted: parsing must not panic, hang or use much memory. The XML parser takes quadratic time for many attributes or namespaces, so `import/parse.rs` checks their number first.
- Write files with `files::replace`, which keeps their permissions and never leaves them half written.
- Only LRCLIB may be contacted, only for lyrics, and only with the title, artist, album and duration of a track. The user can turn this off. Do not add other services without asking.
- Text for the user goes in `i18n/en/cadence.ftl` and is used through `fl!()`.
- Take colors, spacing and corner radii from the theme; do not hard-code them. Icons are named in `ui/icons.rs` and must exist in the COSMIC icon theme.
- Give icon buttons a label with `icon_button`, for the tooltip and screen readers.
- Start source files with `// SPDX-License-Identifier: GPL-3.0-only`, followed by a `//!` line on the module's purpose.
- Add tests for changes in behavior. `app/tests/mod.rs` has a `Fixture` that sends messages to a real `App` with a silent player.
- Update `README.md` when features change.

## Git and releases

- Work on a branch and open a pull request against `main`.
- Merge only when **every** check has finished and passed on the latest commit, package builds included. These take 20 to 30 minutes. The “Install on …” checks only appear once the Debian and Arch packages are built, so a list without them is not complete. A cancelled check has not passed. Never cancel a build. Builds do not cancel each other, so several can run at once.
- Delete the branch after merging.
- Keep unrelated changes on separate branches. A push to an open pull request starts all its checks again.
- Dependabot opens pull requests weekly, with libcosmic apart from the other crates. Push fixes to its branch. Before merging, look for changes in behavior that still compile: for lofty, write tests that pass on the old version first; for libcosmic, look at the app.
- Pin third-party GitHub actions to a commit, with the version in a comment. Dependabot updates both.
- Never commit binaries, packages or a development environment. Packages are built by GitHub Actions and published only on the Releases page.
- There is one RPM, built on Fedora 44. Do not add others.
- Release only when asked. "Release a version" in `README.md` has the steps; the changelogs are in `packaging/debian/changelog` and `packaging/rpm/cadence.spec`.
- Merging the version change publishes nothing; only pushing a `v*` tag on its merge commit does. If the user merged it themselves, the tag is still to be pushed. A release is done once `gh release view` shows it with the Flatpak, RPM, `.deb` and Arch Linux files.

## Known gaps

- No media keys (MPRIS), and playback is not gapless.
- The whole folder is listed at each start, and changes made while Cadence is open only show after a scan.
- Playlists are saved on the interface thread.
- Search is sensitive to accents.
- `cargo audit` reports RUSTSEC-2026-0724 in `zbus` 5, which only libcosmic can fix. Look again when updating libcosmic.
