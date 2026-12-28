app-title = Cadence
app-comment = Play the music in your music folder
app-keywords = music;audio;player;songs;playlist;
repository = Repository

# Pages
songs = Songs
albums = Albums
singles = Singles
artists = Artists
queue = Queue
back-to-albums = Back to albums
back-to-artists = Back to artists

# Counts and lengths
track-count = { $count ->
    [one] { $count } track
   *[other] { $count } tracks
}
album-count = { $count ->
    [one] { $count } album
   *[other] { $count } albums
}
single-count = { $count ->
    [one] { $count } single
   *[other] { $count } singles
}
artist-count = { $count ->
    [one] { $count } artist
   *[other] { $count } artists
}
length-hours = { $hours } h { $minutes } min
length-minutes = { $minutes } min
length-seconds = { $seconds } s

# Header
menu = Menu
library = Library
sort = Sort
ascending = Ascending
descending = Descending
settings = Settings
about = About Cadence
rescan = Scan for music
scanning = Scanning for music
search = Search
search-placeholder = Search music

# Track list
play = Play
shuffle = Shuffle
clear-queue = Clear queue
more-actions = More actions
play-next = Play next
add-to-queue = Add to queue
add-to-playlist = Add to playlist
remove-from-queue = Remove
remove-from-playlist = Remove
move-up = Move up
move-down = Move down
selected-count = { $count } selected
clear-selection = Clear selection

# Playback
nothing-playing = Nothing playing
pause = Pause
previous = Previous track
next = Next track
seek = Position in track
volume = Volume
percent = { $value }%
volume-warning = Warn about loud volume
volume-warning-description = Asks before you raise the volume above a limit. Cadence also starts no louder than that.
volume-limit = Warn above
loud-volume-title = Are you sure you want to raise the volume past { $limit }%?
loud-volume-body = Listening to loud music for a long time can damage your hearing.
loud-volume-raise = Raise
mute = Mute
unmute = Unmute
shuffle-on = Shuffle: on
shuffle-off = Shuffle: off
repeat-off = Repeat: off
repeat-all = Repeat: all tracks
repeat-one = Repeat: this track

# Up next
up-next = Up next
up-next-close = Close
now-playing = Now playing
up-next-current = Current track
up-next-after-repeat = After the repeating track
reshuffle = Reshuffle
up-next-empty = Nothing else is queued
up-next-last = This is the last track in the queue.
up-next-repeat-all = The queue starts over after this track.
up-next-repeat-one = The current track repeats until you skip it.

# Lyrics
lyrics = Lyrics
lyrics-close = Close lyrics
lyrics-from = From { $service }
lyrics-untimed = Not timed to the music
lyrics-follow = Follow the music
lyrics-break = Instrumental
lyrics-loading = Looking for lyrics
lyrics-missing-title = No lyrics found
lyrics-missing-body = There are none for “{ $title }” in your music folder or online.
lyrics-missing-offline = There are none for “{ $title }” in your music folder. Looking online is turned off.
lyrics-failed-title = Could not get the lyrics
lyrics-retry = Try again
lyrics-idle-body = Play a track to see its lyrics.
lyrics-instrumental-body = “{ $title }” has no words.
lyrics-online = Look up lyrics online
lyrics-online-description = If your music folder has no lyrics for a song, its title, artist, album and length are sent to the lyrics service when you open them.

# Track details
track-details = Track details
track-missing = This track is no longer in your library.
tags = Tags
title = Title
artist = Artist
album = Album
album-artist = Album artist
composer = Composer
genre = Genre
year = Year
track-number = Track
disc-number = Disc
number-of-total = { $number } of { $total }
comment = Comment
audio = Audio
length = Length
codec = Codec
bitrate = Bitrate
kilobits-per-second = { $rate } kbit/s
sample-rate = Sample rate
kilohertz = { $rate } kHz
bit-depth = Bit depth
bits = { $bits } bits
channels = Channels
mono = Mono
stereo = Stereo
file = File
file-size = Size
file-path = Location
size-kilobytes = { $size } kB
size-megabytes = { $size } MB
size-gigabytes = { $size } GB

# Playlists
new-playlist = New playlist…
new-playlist-title = New playlist
new-playlist-body = { $count ->
    [one] The track will be added to it.
   *[other] { $count } tracks will be added to it.
}
rename-playlist = Rename playlist
delete-playlist = Delete playlist
delete-playlist-title = Delete playlist?
delete-playlist-body = “{ $name }” will be deleted. The music files stay where they are.
export-playlist = Export playlist
format = Format
relative-paths = Relative paths
relative-paths-on = The playlist also works after it was moved together with the music.
relative-paths-off = The playlist works from any folder, but only on this computer.
playlist = Playlist
import-playlist = Import playlist…
import-playlists = Import playlists
import = Import
playlists = Playlists
all-files = All files
import-too-large = the file is too large
import-unrecognised = it is not a playlist that Cadence can read
import-no-tracks = it lists no music files
import-nothing-found = none of its tracks are in your library
no-file-dialog = the file dialog is unavailable
format-files = { $format } playlists
playlist-name = Playlist name
create = Create
rename = Rename
delete = Delete
export = Export…
save = Save
cancel = Cancel

# Backups
backup = Backup
backup-export = Export backup
backup-export-description = Saves your settings and playlists in a .zip file, with your music if you like.
backup-import = Import backup
backup-import-description = Brings back what an exported .zip file has.
backup-running = At work. This can take a while with music.
backup-music = Include music files
backup-music-on = Adds { $count ->
    [one] { $count } song
   *[other] { $count } songs
}, { $size }, with the covers and lyrics beside them. This can take a while.
backup-music-off = Only your settings and playlists are saved.
backup-import-body = Playlists are added to yours, and your settings are replaced. Songs, with their covers and lyrics, go to { $folder }, where no file is overwritten.
import-choose = Import…
# The name of the file, without its extension.
backup-file = Cadence backup { $date }
backup-files = Backups
backup-unrecognised = it is not a backup from Cadence, or it is damaged
backup-newer = it is from a newer version of Cadence
toast-backup-exported = Saved the backup as { $file }{ $skipped ->
    [0] { "" }
    [one] , without { $skipped } file that could not be read
   *[other] , without { $skipped } files that could not be read
}
toast-backup-export-failed = Could not export the backup: { $reason }
toast-backup-imported = Imported the settings, { $playlists ->
    [one] { $playlists } playlist
   *[other] { $playlists } playlists
} and { $songs ->
    [one] { $songs } song
   *[other] { $songs } songs
}{ $failed ->
    [0] { "" }
   *[other] , { $failed } could not be copied
}
toast-backup-import-failed = Could not import the backup: { $reason }

# Placeholders
scanning-title = Scanning for music
scanning-body = Reading the tracks in { $folder }
scan-failed-title = Music folder unavailable
empty-library-title = No music yet
empty-library-body = Put music files in { $folder }, then scan again.
empty-queue-title = The queue is empty
empty-queue-body = Play a list, or choose “Add to queue” from a track's menu.
empty-playlist-title = This playlist is empty
empty-playlist-body = Choose “Add to playlist” from a track's menu to fill it.
no-results-title = No results
no-results-body = Nothing here matches “{ $query }”.
nothing-here-title = Nothing to show
nothing-here-body = No tracks have the tags this page lists.

# Engine
scan-missing = The folder { $dir } does not exist.
scan-unreadable = The folder { $dir } cannot be read.
scan-crashed = The scan stopped unexpectedly.
toast-unplayable = Could not play “{ $title }”
toast-nothing-playable = Nothing in the queue could be played
toast-missing = “{ $title }” is not in the library
toast-no-player = Playback is unavailable: { $reason }
toast-playlists-unreadable = The playlists could not be read. The file was kept as a backup.
toast-playlists-unsaved = The playlists could not be saved
toast-added = Added “{ $title }” to { $playlist }
toast-queued = Added “{ $title }” to the queue
toast-added-count = Added { $count ->
    [one] { $count } track
   *[other] { $count } tracks
} to { $playlist }
toast-queued-count = Added { $count ->
    [one] { $count } track
   *[other] { $count } tracks
} to the queue
toast-removed-count = Removed { $count ->
    [one] { $count } track
   *[other] { $count } tracks
}
toast-exported = Exported “{ $name }” to { $file }
toast-exported-absolute = Exported “{ $name }” to { $file } with absolute paths, as its folder is unknown
toast-export-failed = Could not export “{ $name }”: { $reason }
toast-imported = Imported { $found ->
    [one] { $found } track
   *[other] { $found } tracks
} to “{ $name }”{ $missing ->
    [0] { "" }
   *[other] , { $missing } not found
}{ $streams ->
    [0] { "" }
   *[other] , { $streams } skipped
}
toast-import-failed = Could not import { $file }: { $reason }
toast-import-unavailable = Could not import playlists: { $reason }
