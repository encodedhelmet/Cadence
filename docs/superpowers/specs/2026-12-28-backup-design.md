# Backup

Approved by the user on 2026-12-28. The import was added with that approval; its rules are our calls.

## Why

To keep a copy of what is in Cadence, and to move to another computer.

## What it does

- Settings get a "Backup" section with "Export…" and "Import…". Both are off while one is at work.
- Export asks whether to include the music (off by default), with the number of songs and their size,
  then where to save `Cadence backup YYYY-MM-DD.zip`. The file has:
  - `settings.json`
  - `playlists.json`: the playlists, and the music folder that their paths are in
  - `Playlists/`: an M3U8 file for each, relative to the music in the backup if it is there
  - `Music/`: the songs in their folders, uncompressed, with the cover images and `.lrc` files beside
    them that Cadence uses. Songs of playlists that are from elsewhere, and those whose name is not
    UTF-8, are below `Other folders`, where each of their folders has its own.
- Songs that cannot be read are skipped and counted. A failed export leaves nothing that looks whole.
- Import first says what it will do, then asks for the file:
  - Playlists are added to those there are. One with the same name and tracks is not added again.
  - Settings are replaced, but the volume is never raised, as something may be playing.
  - Songs, covers and lyrics are copied to the music folder. No file is ever overwritten: one that is there stays.
  - Playlists point to where the songs are on this computer.
  - A file that is no backup, or is damaged in its JSON, changes nothing.

## Not included

Other files beside the songs, saved online lyrics, the queue, progress in percent, and
cancelling. The Flatpak may only read the music folder, so it cannot copy songs back unless the user
lets it; the message then says that they could not be copied.

## Approaches

- *Copy the app's own files*: simplest, but the paths break on another computer.
- *Only M3U8 files*: works in other players, but matching is a guess and settings have no place.
- *JSON for Cadence and M3U8 for others*: chosen.
