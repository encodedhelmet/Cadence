# Selecting tracks and arranging playlists

Approved by the user on 2026-12-27.

## Why

Arranging a playlist takes a trip to a menu for every track and every step. The user wants to drag
tracks within a playlist, act on several tracks at once, and put the playlists in the sidebar in
order.

## What it does

**Selecting**, on every page that lists tracks (Songs, Queue, playlist, album, artist):

- A plain click still plays the track, whether or not anything is selected.
- Ctrl+click adds or removes a row. Shift+click selects from the last clicked row to this one.
  Ctrl+Shift+click adds that range to the selection. Ctrl+A selects all rows, Escape clears.
- Rows whose file is missing can be selected too, so that they can be removed.
- While anything is selected, a bar below the list shows "3 selected" with: play next, add to queue,
  add to playlist, remove (Queue and playlists only), and clear. It is below the list so that rows
  do not move under the pointer.
- The menu of a selected row acts on the whole selection if that has more than one row.
- Changing the page or the search clears the selection, as does anything that changes the rows.

**Dragging tracks**, in playlists only:

- Press a row and move to drag it. A line shows where it will land. The list scrolls near its edges.
  Escape cancels. A press without movement still plays the track.
- Dragging a selected row moves the whole selection, kept in its order. Dragging another row moves
  only that row.
- Not while searching, as neighbours are hidden. "Move up" and "Move down" stay in the menu.

**Arranging the sidebar:**

- Playlists can be dragged among themselves. Songs, Albums, Artists, Queue and "New playlist" stay
  where they are.
- The menu of a playlist gets "Move up" and "Move down".
- If dragging cannot be made to work, the menu alone is acceptable, and the user is to be told.

The order of playlists is that of `playlists.json`, whose format does not change.

## Not included

Dragging in the queue, dragging tracks onto the sidebar, selecting with the arrow keys, undo.

## Approaches

- *Click selects, double click plays*: like a file manager, but changes how Cadence is used today.
  Rejected; the user wants a plain click to play.
- *Checkboxes*: works without a keyboard, but costs width that rows do not have at 360 px. Rejected.
- *Ctrl and Shift with a plain click that plays*: chosen.
- For the sidebar, a widget of our own around libcosmic's bar was considered, but the
  `segmented_button` below that bar can already reorder its entries. Chosen.
