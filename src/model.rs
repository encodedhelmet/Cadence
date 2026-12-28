// SPDX-License-Identifier: GPL-3.0-only

//! Plain data shared by the engine and the interface.

use crate::covers::{Art, Covers};
use crate::export;
use crate::lyrics;
use cosmic::iced::keyboard::Modifiers;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Widget IDs of the text inputs that the engine focuses: the search field in the header, and the
/// name field of a dialog.
pub const SEARCH_INPUT: &str = "search-input";
pub const DIALOG_INPUT: &str = "dialog-input";

/// Widget ID of what scrolls the tracks of a page. It is the same for all pages, as libcosmic keeps
/// the first ID that it saw in a place, and would not find another.
pub const TRACK_LIST: &str = "tracks";

/// A track is identified by its absolute path.
pub type TrackId = Arc<Path>;
pub type PlaylistId = u64;

/// Everything known about one audio file. Absent tags are `None`, never placeholder text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// Not every path fits in JSON, so whoever stores a track has to keep this apart.
    #[serde(skip, default = "no_id")]
    pub id: TrackId,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub composer: Option<String>,
    pub genre: Option<String>,
    pub year: Option<u32>,
    pub track_number: Option<u32>,
    pub track_total: Option<u32>,
    pub disc_number: Option<u32>,
    pub disc_total: Option<u32>,
    pub comment: Option<String>,
    pub duration: Option<Duration>,
    pub codec: Option<String>,
    /// kbit/s
    pub bitrate: Option<u32>,
    /// Hz
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u8>,
    pub channels: Option<u8>,
    pub file_size: u64,
}

fn no_id() -> TrackId {
    Arc::from(Path::new(""))
}

impl Track {
    /// A track with no metadata.
    pub fn untagged(path: &Path) -> Self {
        Self {
            id: Arc::from(path),
            title: None,
            artist: None,
            album: None,
            album_artist: None,
            composer: None,
            genre: None,
            year: None,
            track_number: None,
            track_total: None,
            disc_number: None,
            disc_total: None,
            comment: None,
            duration: None,
            codec: None,
            bitrate: None,
            sample_rate: None,
            bit_depth: None,
            channels: None,
            file_size: 0,
        }
    }

    /// The tagged title, or the file name without its extension.
    pub fn display_title(&self) -> String {
        self.title.clone().unwrap_or_else(|| {
            self.id
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: PlaylistId,
    pub name: String,
    /// May name files that no longer exist, and may hold a track more than once.
    pub tracks: Vec<PathBuf>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ScanStatus {
    #[default]
    Scanning,
    Ready,
    /// The music directory is missing or unreadable.
    Failed(String),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PlayStatus {
    #[default]
    Stopped,
    Playing,
    Paused,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortKey {
    Title,
    #[default]
    Artist,
    Album,
    Duration,
}

/// Which list the main area shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Songs,
    Albums,
    Artists,
    /// Tracks of one album: (album, album artist).
    Album(String, Option<String>),
    Artist(String),
    Queue,
    Playlist(PlaylistId),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ContextPage {
    #[default]
    About,
    /// Of the track now playing if there is no ID.
    TrackDetails(Option<TrackId>),
    Settings,
}

/// A modal dialog. A `String` is the current text of its name field.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::enum_variant_names)]
pub enum Dialog {
    /// Create a playlist, then add these tracks to it.
    NewPlaylist(String, Vec<TrackId>),
    RenamePlaylist(PlaylistId, String),
    DeletePlaylist(PlaylistId),
    ExportPlaylist(PlaylistId, export::Options),
    /// Raise the volume to this percentage, which is above the limit of the warning.
    LoudVolume(u8),
    /// Export everything, and whether to include the music.
    ExportBackup(bool),
    ImportBackup,
}

/// One row of the visible track list.
#[derive(Debug, Clone)]
pub struct Row {
    pub track: Arc<Track>,
    /// Index in the underlying queue or playlist, before search filtering.
    pub position: usize,
    /// False when a playlist entry's file is not in the library.
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumEntry {
    /// The track whose cover stands for the album.
    pub first: TrackId,
    pub album: String,
    pub artist: Option<String>,
    pub year: Option<u32>,
    pub track_count: usize,
    /// The only track of its release, going by its tags.
    pub single: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistEntry {
    pub artist: String,
    /// Without singles.
    pub album_count: usize,
    pub single_count: usize,
    pub track_count: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Playback {
    pub status: PlayStatus,
    pub current: Option<Arc<Track>>,
    /// Index of the current entry in the queue page's rows.
    pub queue_index: Option<usize>,
    /// Whether the queue has any tracks.
    pub queued: bool,
    /// Shown position. Follows the slider while the user drags it.
    pub position: Duration,
    pub duration: Option<Duration>,
    /// 0.0 to 1.0
    pub volume: f64,
    pub muted: bool,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub art: Option<Art>,
}

impl Playback {
    /// The volume as it is shown, which is 0 while muted.
    pub fn percent(&self) -> u8 {
        if self.muted { 0 } else { percent(self.volume) }
    }
}

/// A volume from 0 to 1 as a percentage.
pub fn percent(volume: f64) -> u8 {
    (volume.clamp(0.0, 1.0) * 100.0).round() as u8
}

/// Asking before the volume gets loud.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VolumeWarning {
    pub on: bool,
    /// The highest percentage that does not need asking.
    pub limit: u8,
}

impl VolumeWarning {
    pub const MIN: u8 = 10;
    pub const MAX: u8 = 95;
    pub const STEP: u8 = 5;
}

/// The lyrics of the current track.
#[derive(Debug, Default)]
pub struct Lyrics {
    /// Whether they are shown, in place of the page.
    pub open: bool,
    /// Whether to look online too.
    pub online: bool,
    /// Whether the current line is kept in view.
    pub following: bool,
    /// The track that `status` is about.
    pub track: Option<TrackId>,
    pub status: LyricsStatus,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub enum LyricsStatus {
    #[default]
    Loading,
    Missing,
    Failed(String),
    Ready(lyrics::Lyrics),
}

/// The rows that the user selected, as indexes into `State::rows`. It does not know how many rows
/// there are, so whoever changes the rows has to clear it: see `State::rows_changed`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Selection {
    rows: BTreeSet<usize>,
    /// Where a range starts: the row that was last clicked other than to end a range.
    anchor: Option<usize>,
}

impl Selection {
    /// Adds a row, or removes it if it was selected.
    pub fn toggle(&mut self, index: usize) {
        if !self.rows.remove(&index) {
            self.rows.insert(index);
        }
        self.anchor = Some(index);
    }

    /// Selects the rows from the anchor to this one, in place of the others or, to `keep` them, as
    /// well. Without an anchor, that is this row alone.
    pub fn extend(&mut self, index: usize, keep: bool) {
        let anchor = *self.anchor.get_or_insert(index);
        if !keep {
            self.rows.clear();
        }
        self.rows.extend(anchor.min(index)..=anchor.max(index));
    }

    /// Selects as many rows as there are.
    pub fn all(&mut self, len: usize) {
        self.rows = (0..len).collect();
    }

    /// Selects exactly these rows. A range starts at the first.
    pub fn set(&mut self, rows: BTreeSet<usize>) {
        self.anchor = rows.first().copied();
        self.rows = rows;
    }

    /// Makes a range start at this row, without selecting it.
    pub fn set_anchor(&mut self, index: usize) {
        self.anchor = Some(index);
    }

    /// Forgets the anchor, too.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn contains(&self, index: usize) -> bool {
        self.rows.contains(&index)
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// From the first row to the last, in whatever order they were selected.
    pub fn iter(&self) -> impl Iterator<Item = usize> {
        self.rows.iter().copied()
    }
}

/// All that the views read. The engine keeps it current; views never change it.
#[derive(Debug, Default)]
pub struct State {
    pub music_dir: PathBuf,
    pub scan: ScanStatus,
    pub library: HashMap<TrackId, Arc<Track>>,
    pub playlists: Vec<Playlist>,
    pub page: Page,
    /// Tracks of the current page, filtered by `search` and sorted. Empty on Albums and Artists.
    pub rows: Vec<Row>,
    /// Another number whenever `rows` are others, so that no drag goes on with them.
    pub rows_revision: u64,
    /// Which of the rows are selected. Cleared when they change.
    pub selection: Selection,
    /// The modifier keys that a click counts with: those held now or, while the left mouse button
    /// is down, those held when it was pressed.
    pub modifiers: Modifiers,
    /// Filtered by `search` too. Singles come after the others.
    pub albums: Vec<AlbumEntry>,
    pub artists: Vec<ArtistEntry>,
    /// What the queue plays after the current track, in that order, whatever the search is.
    pub up_next: Vec<Row>,
    /// Whether that is shown, beside the page or in place of it.
    pub up_next_open: bool,
    pub search: String,
    pub search_active: bool,
    pub sort: SortKey,
    pub sort_descending: bool,
    pub playback: Playback,
    pub volume_warning: VolumeWarning,
    pub lyrics: Lyrics,
    pub covers: Covers,
    pub dialog: Option<Dialog>,
    /// Whether a backup is being exported or imported.
    pub backup_running: bool,
    pub context_page: ContextPage,
}

/// One row of the Albums page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlbumRow {
    AlbumsHeading,
    SinglesHeading,
    /// Index into `State::albums`.
    Entry(usize),
}

impl State {
    /// Whether there is anything for `Message::PlayPause` to play or pause.
    pub fn can_play(&self) -> bool {
        self.playback.queued
            || match self.page {
                // These pages list no tracks, so everything is played.
                Page::Albums | Page::Artists => !self.library.is_empty(),
                _ => self.rows.iter().any(|row| row.available),
            }
    }

    /// Whether a backup can be exported. During a scan, the library may lack songs.
    pub fn can_export_backup(&self) -> bool {
        !self.backup_running && self.scan != ScanStatus::Scanning
    }

    /// To be called when the rows change, or what they are about.
    pub fn rows_changed(&mut self) {
        self.selection.clear();
        self.rows_revision += 1;
    }

    /// The selected rows, in the order they are listed.
    pub fn selected_rows(&self) -> impl Iterator<Item = &Row> {
        self.selection
            .iter()
            .filter_map(|index| self.rows.get(index))
    }

    pub fn playlist(&self, id: PlaylistId) -> Option<&Playlist> {
        self.playlists.iter().find(|playlist| playlist.id == id)
    }

    /// The rows of the Albums page. There are only headings if there are singles.
    pub fn album_rows(&self) -> AlbumRows {
        AlbumRows {
            albums: self.albums.partition_point(|entry| !entry.single),
            len: self.albums.len(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AlbumRows {
    /// How many entries are not singles.
    pub albums: usize,
    len: usize,
}

impl AlbumRows {
    pub fn singles(self) -> usize {
        self.len - self.albums
    }

    fn headings(self) -> usize {
        usize::from(self.singles() > 0) + usize::from(self.singles() > 0 && self.albums > 0)
    }

    pub fn len(self) -> usize {
        self.len + self.headings()
    }

    pub fn get(self, row: usize) -> AlbumRow {
        // Where the heading of the singles is, below that of the albums if there is one.
        let singles = self.albums + self.headings().saturating_sub(1);
        if self.singles() == 0 {
            AlbumRow::Entry(row)
        } else if row == singles {
            AlbumRow::SinglesHeading
        } else if row == 0 {
            AlbumRow::AlbumsHeading
        } else if row < singles {
            AlbumRow::Entry(row - 1)
        } else {
            AlbumRow::Entry(row - self.headings())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selected(selection: &Selection) -> Vec<usize> {
        selection.iter().collect()
    }

    #[test]
    fn rows_are_toggled() {
        let mut selection = Selection::default();
        for index in [5, 1, 3, 1] {
            selection.toggle(index);
        }
        assert_eq!(selected(&selection), [3, 5]);
        assert!(selection.contains(3) && !selection.contains(1));
        assert_eq!(selection.len(), 2);
        selection.clear();
        assert!(selection.is_empty());
    }

    #[test]
    fn ranges_start_where_the_user_last_clicked() {
        let mut selection = Selection::default();
        selection.extend(4, false);
        assert_eq!(selected(&selection), [4], "nothing was clicked before");
        selection.extend(6, false);
        assert_eq!(selected(&selection), [4, 5, 6]);
        selection.extend(2, false);
        assert_eq!(selected(&selection), [2, 3, 4], "the start stays");
        selection.toggle(8);
        selection.extend(9, true);
        assert_eq!(selected(&selection), [2, 3, 4, 8, 9]);
        selection.set_anchor(1);
        assert_eq!(selected(&selection), [2, 3, 4, 8, 9]);
        selection.extend(0, false);
        assert_eq!(selected(&selection), [0, 1]);
        selection.clear();
        selection.extend(3, true);
        assert_eq!(selected(&selection), [3], "forgotten with the selection");
    }

    #[test]
    fn all_rows_are_selected() {
        let mut selection = Selection::default();
        selection.toggle(1);
        selection.all(3);
        assert_eq!(selected(&selection), [0, 1, 2]);
        selection.all(0);
        assert!(selection.is_empty());
    }

    #[test]
    fn album_rows_have_headings_if_there_are_singles() {
        use AlbumRow::{AlbumsHeading, Entry, SinglesHeading};
        let rows = |albums, len| {
            let rows = AlbumRows { albums, len };
            (0..rows.len()).map(|i| rows.get(i)).collect::<Vec<_>>()
        };
        assert_eq!(rows(0, 0), []);
        assert_eq!(rows(2, 2), [Entry(0), Entry(1)]);
        assert_eq!(rows(0, 2), [SinglesHeading, Entry(0), Entry(1)]);
        assert_eq!(
            rows(2, 3),
            [AlbumsHeading, Entry(0), Entry(1), SinglesHeading, Entry(2)]
        );
    }
}
