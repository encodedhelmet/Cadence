# Selecting tracks and arranging playlists: plan

**Spec:** `docs/superpowers/specs/2026-12-27-arranging-playlists-design.md`

Three pull requests. Tasks 1 and 2 are independent. Task 3 builds on task 1.

## Constraints for all

The rules in `CLAUDE.md` apply. In particular: text in `i18n/en/cadence.ftl`, theme colors and
spacing only, labels on icon buttons, 360 px wide windows, ten thousand tracks, no panics on stale
indexes, `README.md` and the module table in `CLAUDE.md` kept current. Write tests first.

## Task 1: Select tracks (branch `select-tracks`)

- `src/model.rs`: `Selection`, held in `State::selection`: a set of indexes into `State::rows` and
  the anchor of a range. Pure methods `toggle(index)`, `extend(index, keep: bool)`, `all(len)`,
  `clear()`, `contains(index)`, `len()`, `is_empty()`, `iter()` in ascending order, with unit tests.
  `State::modifiers` holds the keyboard modifiers.
- Modifiers come from an `event::listen_with` subscription (`ModifiersChanged`, reset when the
  window loses focus) as `Message::ModifiersChanged`. A row chooses its press message from
  `state.modifiers`. Do not track them inside row widgets: `VirtualList` builds rows while a key is
  already held.
- Messages: `SelectRow(usize)` (toggle), `SelectTo(usize, bool)` (range; whether to keep the rest),
  `SelectAll`, `ClearSelection`, `PlaySelectedNext`, `EnqueueSelected`,
  `AddSelectedToPlaylist(PlaylistId)`, `RemoveSelected`. A new playlist from the selection uses
  the existing `NewPlaylistDialog(Vec<TrackId>)`.
- `App::refresh` clears the selection if the sequence of (position, track ID) changed, and keeps it
  otherwise, so that a rescan that finds nothing new does not lose it. `open` and `Search` always
  clear it.
- Adding skips unavailable rows and keeps the order of the rows; playing next plays them in that
  order. Removing takes out all at once: one save, one refresh, and if the current track is among
  those removed from the queue, playback goes on once with the next one that is left. One toast
  with a count, not one per track.
- Escape clears the selection after dialogs, "up next" and lyrics had their turn, and before the
  search closes. Ctrl+A is ignored in dialogs, in text fields, and while the page is covered.
- `src/ui/selection_bar.rs`: the bar. Selected rows must look different from the current track.

Tests, in `src/app/tests/selection.rs`: toggle and ranges in both directions; plain `PlayRow` with a
selection plays; duplicates in a playlist are removed by position; a missing file is removed; removal
from the queue with and without the current track; order of play next; clearing by page, search, sort
and edits; surviving an unchanged rescan; stale indexes are ignored; Escape order.

## Task 2: Arrange the sidebar (branch `reorder-sidebar`)

- `src/playlists.rs`: `move_to(&mut [Playlist], id, gap: usize) -> bool`, where `gap` counts the
  spaces between playlists, 0 being above the first; and `shift_playlist(&mut [Playlist], id,
  offset: i32) -> bool`, stopping at either end. Both return whether anything changed.
- Messages `MovePlaylist(PlaylistId, usize)` and `ShiftPlaylist(PlaylistId, i32)`, saved through
  `App::edit_playlists`. The page and the highlighted entry stay as they are.
- `App` overrides `Application::nav_bar`. `NavBar` does not expose reordering, so build
  `segmented_button::vertical(&self.nav)` with the styling of libcosmic's
  `src/widget/nav_bar.rs`, everything that the default `nav_bar` in `src/app/mod.rs` sets
  (activation, context menu, window ID, surface actions), and `enable_tab_drag(mime)` and
  `on_reorder`. Put it in `src/ui/`.
- Translate a `ReorderEvent` in one tested function: a dragged entry that is no playlist is ignored;
  a drop on "New playlist" means the end; a drop on a page above means the start; stale entries are
  ignored.
- Check how the widget finds "before" and "after" in a vertical bar, and that its marker shows the
  right place. If it only looks at the horizontal position, derive the place from the direction of
  the move, as the widget's own default does.
- `ui/menus.rs`, `navigation`: "Move up" and "Move down" for playlists, disabled at the ends. Mind
  the comment there about menus having to be of one kind.

Tests: both functions at the ends and with unknown IDs; the translation of events; order kept after a
restart; the open playlist stays open and highlighted; menu items.

## Task 3: Drag tracks (branch `drag-tracks`, on top of task 1)

- `src/playlists.rs`: `move_tracks(&mut [Playlist], id, positions: &[usize], gap: usize) -> bool`.
- `Message::MoveTracks(PlaylistId, Vec<usize>, usize)`. Rows that were selected are selected again
  in their new place.
- `src/ui/virtual_list.rs`: optional reordering. A left press on a row, without modifiers and not on
  its menu button, starts a drag after 8 pixels. The row's button must then not see a click, so
  nothing plays. The list draws the line and dims what is dragged. Touch scrolls and does not drag.
- Near the edges the list scrolls, through a message that the engine answers with a scroll task.
  The ID of the scrollable is shared by the view and the engine.
- Escape cancels without also clearing the selection. Losing the pointer or focus, or a change of
  the rows, cancels too.

Tests: `move_tracks` with several rows, duplicates, gaps inside the moved rows and stale positions;
events through a real `UserInterface`: click, drag, cancel, press on the menu, drag in a scrolled list.
