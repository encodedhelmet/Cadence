// SPDX-License-Identifier: GPL-3.0-only

//! The contract between the interface, which emits these, and `app.rs`, which handles them.

use crate::config::Config;
use crate::covers::Loaded;
use crate::export::{self, Exported};
use crate::import;
use crate::model::{ContextPage, Page, PlaylistId, SortKey, Track, TrackId};
use crate::player::PlayerEvent;
use cosmic::widget::{ToastId, image};
use std::ops::Range;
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
    /// The seek slider moved, in seconds.
    SeekPreview(f64),
    /// The seek slider was released.
    SeekCommit,
    SetVolume(f64),
    ToggleMute,
    ToggleShuffle,
    CycleRepeat,
    PlayNext(TrackId),
    Enqueue(TrackId),
    /// Index into the queue.
    RemoveFromQueue(usize),
    ClearQueue,

    // Browsing
    Open(Page),
    ToggleSearch,
    Search(String),
    /// Sort by this key, or flip the direction when it is already the key.
    Sort(SortKey),
    Rescan,
    /// These rows, or albums, are in view.
    Scrolled(Range<usize>),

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
    /// The playlist's name, and `None` if the user cancelled.
    PlaylistExported(String, Result<Option<Exported>, String>),
    ImportPlaylists,
    /// One for each file, or none if the user cancelled.
    PlaylistsImported(Result<Vec<import::Outcome>, String>),

    // Window
    ToggleContext(ContextPage),
    LaunchUrl(String),
    CloseToast(ToastId),
    /// The window's scale factor.
    Rescaled(f32),

    // Engine
    LibraryLoaded(Result<Vec<Arc<Track>>, String>),
    /// The cover of the current track.
    ArtLoaded(TrackId, Option<image::Handle>),
    /// Covers for the lists.
    CoversLoaded(Loaded),
    Player(PlayerEvent),
    /// Periodic position report.
    Tick(Duration),
    ConfigChanged(Config),
    /// Write the settings, unless they changed again after this was scheduled.
    SaveSettings(u64),
}
