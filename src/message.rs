// SPDX-License-Identifier: GPL-3.0-only

//! The contract between the interface, which emits these, and `app`, which handles them.

use crate::backup;
use crate::config::Config;
use crate::covers::{Art, Loaded};
use crate::export::{self, Exported};
use crate::import;
use crate::lyrics::Lyrics;
use crate::model::{ContextPage, Page, PlaylistId, SortKey, Track, TrackId};
use crate::player::PlayerEvent;
use cosmic::iced::keyboard::Modifiers;
use cosmic::widget::ToastId;
use cosmic::widget::segmented_button::ReorderEvent;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum Message {
    // Playback
    /// Replace the queue with the visible rows and start at this index into `State::rows`.
    /// On the queue page, jump to that entry instead.
    PlayRow(usize),
    /// Play all visible rows from the start, or from a random row when shuffle is on.
    PlayAll,
    /// Turn shuffle on and play all visible rows.
    ShuffleAll,
    PlayPause,
    Next,
    Previous,
    /// The seek slider was dragged, in seconds.
    SeekPreview(f64),
    /// The seek slider was released.
    SeekCommit,
    /// The seek slider was moved by this many seconds with the keyboard or the wheel.
    SeekStep(f64),
    /// No step has followed the one with this number for a while.
    SeekStepped(u64),
    SeekTo(Duration),
    /// The volume slider was moved, from 0 to 1.
    SetVolume(f64),
    /// Whether to ask before the volume goes above the limit.
    SetVolumeWarning(bool),
    /// In percent.
    SetVolumeLimit(u8),
    ToggleMute,
    ToggleShuffle,
    CycleRepeat,
    PlayNext(TrackId),
    Enqueue(TrackId),
    ToggleUpNext,
    /// Index into the queue. The entries before it are passed over.
    SkipTo(usize),
    /// Index into the queue.
    RemoveFromQueue(usize),
    /// Put what is still to come in another random order.
    Reshuffle,
    ClearQueue,

    // Browsing
    Open(Page),
    ToggleSearch,
    Search(String),
    /// Sort by this key, or flip the direction when it is already the key.
    Sort(SortKey),
    Rescan,
    /// Play the music in another folder, given by its absolute path.
    OpenFolder(PathBuf),
    /// These rows, or albums, are in view.
    Scrolled(Range<usize>),
    /// Scroll the list of tracks by this many pixels, as something is dragged to its edge.
    ScrollTracks(f32),
    /// These rows of `State::up_next` are in view.
    UpNextScrolled(Range<usize>),

    // Selecting, by index into `State::rows`
    /// Select a row, or no longer.
    SelectRow(usize),
    /// Select the rows from the last clicked one to this, and whether to keep the others selected.
    SelectTo(usize, bool),
    SelectAll,
    ClearSelection,
    PlaySelectedNext,
    EnqueueSelected,
    AddSelectedToPlaylist(PlaylistId),
    /// Ask for the name of a new playlist to add the selected tracks to.
    NewPlaylistFromSelected,
    /// Take the selected rows out of the queue or the open playlist.
    RemoveSelected,

    // Lyrics
    ToggleLyrics,
    /// Look for them again.
    RetryLyrics,
    /// The user scrolled them by hand.
    LyricsScrolled,
    /// Keep the current line in view again.
    FollowLyrics,
    SetLyricsOnline(bool),

    // Playlists
    NewPlaylistDialog(Vec<TrackId>),
    RenamePlaylistDialog(PlaylistId),
    DeletePlaylistDialog(PlaylistId),
    ExportPlaylistDialog(PlaylistId),
    DialogText(String),
    DialogExport(export::Options),
    DialogConfirm,
    DialogCancel,
    AddToPlaylist(PlaylistId, TrackId),
    /// Playlist and `Row::position`.
    RemoveFromPlaylist(PlaylistId, usize),
    /// Playlist, `Row::position`, and the offset to move by.
    MoveInPlaylist(PlaylistId, usize, i32),
    /// Playlist, `Row::position` of the tracks to move, and the space between tracks to move them
    /// to, where 0 is above the first.
    MoveTracks(PlaylistId, Vec<usize>, usize),
    /// Move a playlist up or down in the sidebar by this many places.
    ShiftPlaylist(PlaylistId, i32),
    /// An entry of the sidebar was dragged to another place.
    SidebarReordered(ReorderEvent),
    /// The playlist's name, and `None` if the user cancelled.
    PlaylistExported(String, Result<Option<Exported>, String>),
    ImportPlaylists,
    /// One for each file, or none if the user cancelled.
    PlaylistsImported(Result<Vec<import::Outcome>, String>),

    // Backups
    ExportBackupDialog,
    ImportBackupDialog,
    /// Whether to include the music in the backup.
    DialogBackupMusic(bool),
    /// `None` if the user cancelled.
    BackupExported(Result<Option<backup::Exported>, String>),
    /// `None` if the user cancelled.
    BackupImported(Result<Option<backup::Restored>, String>),

    // Window
    /// The modifier keys that are held now.
    ModifiersChanged(Modifiers),
    /// The left mouse button was pressed, or released.
    ButtonHeld(bool),
    ToggleContext(ContextPage),
    LaunchUrl(String),
    CloseToast(ToastId),
    /// The window's scale factor.
    Rescaled(f32),

    // Engine
    /// The music found by the scan with this number.
    LibraryLoaded(u64, Result<Vec<Arc<Track>>, String>),
    /// The cover of the current track, for the request with this number.
    ArtLoaded(u64, Option<Art>),
    /// Covers for the lists.
    CoversLoaded(Loaded),
    /// The lyrics of the current track, for the request with this number.
    LyricsLoaded(u64, Result<Option<Lyrics>, String>),
    Player(PlayerEvent),
    ConfigChanged(Config),
    /// Write the settings, unless they changed again after this was scheduled.
    SaveSettings(u64),
}
