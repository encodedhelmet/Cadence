// SPDX-License-Identifier: GPL-3.0-only

use crate::config::Config;
use crate::covers::{self, Art, Job};
use crate::export::{self, Exported};
use crate::import::{self, parse::percent_decode};
use crate::library::{self, Index, Query};
use crate::message::Message;
use crate::model::{
    AlbumRow, DIALOG_INPUT, Dialog, LyricsStatus, Page, PlayStatus, RepeatMode, Row, SEARCH_INPUT,
    ScanStatus, SortKey, State, Track, TrackId,
};
use crate::player::{Player, PlayerEvent, PlayerEventKind};
use crate::playlists::{self, Store};
use crate::queue::{Queue, Removed};
use crate::{fl, lyrics, ui};
use cosmic::app::{Core, CosmicFlags, Task};
use cosmic::cosmic_config::{self, CosmicConfigEntry};
use cosmic::dbus_activation;
use cosmic::iced::keyboard::{self, Key, key::Named};
use cosmic::iced::{Event, Subscription, event, task, window};
use cosmic::widget::{self, ContextDrawer, Toast, Toasts, about::About, icon, menu, nav_bar};
use cosmic::{Application, ApplicationExt, Element};
use std::ffi::OsString;
use std::ops::Range;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const APP_ID: &str = "com.github.encodedhelmet.Cadence";
const APP_ICON: &[u8] = include_bytes!("../resources/icons/hicolor/scalable/apps/icon.svg");

/// Past this point, going back restarts the track instead.
const RESTART_AFTER: Duration = Duration::from_secs(3);
/// Give up on a queue after this many tracks in a row could not be played.
const MAX_FAILURES: usize = 100;
/// Steps of the seek slider take effect once none has followed for this long. Seeking is too slow to
/// do it for each while a key is held.
const STEP_DELAY: Duration = Duration::from_millis(200);
/// Settings are written once they have not changed for this long.
const SAVE_DELAY: Duration = Duration::from_millis(500);
/// How long changes reported by the configuration may be echoes of our own.
const ECHO_PERIOD: Duration = Duration::from_secs(1);
/// The navigation bar with the space around it, and that around the content.
const NAV_WIDTH: f32 = 288.0;
const CONTENT_MARGIN: f32 = 14.0;
/// What one instance asks of another over D-Bus. Its argument is a percent-encoded path.
const OPEN_FOLDER: &str = "open-folder";

#[derive(Debug, Clone)]
pub struct Flags {
    pub music_dir: PathBuf,
    /// The folder that an instance already running should open, in the form that is sent to it.
    /// Without one, that instance only comes to the front.
    pub open: Option<String>,
}

impl Flags {
    /// For a folder that the user named, given by its absolute path.
    pub fn open(dir: PathBuf) -> Self {
        Self {
            // D-Bus only carries UTF-8, which paths need not be.
            open: Some(export::percent_encode(&dir)),
            music_dir: dir,
        }
    }
}

impl CosmicFlags for Flags {
    type SubCommand = &'static str;
    type Args = Vec<String>;

    fn action(&self) -> Option<&Self::SubCommand> {
        self.open.is_some().then_some(&OPEN_FOLDER)
    }

    fn args(&self) -> Vec<&str> {
        self.open.as_deref().into_iter().collect()
    }
}

/// The folder that another instance asks to open, if that is what it wants.
fn folder_to_open(request: &dbus_activation::Details) -> Option<PathBuf> {
    let dbus_activation::Details::ActivateAction { action, args } = request else {
        return None;
    };
    // Anything on the session bus can send this.
    let dir = match args.as_slice() {
        [dir] if action == OPEN_FOLDER => percent_decode(dir.as_bytes()),
        _ => {
            tracing::warn!(action, "ignored an unknown request");
            return None;
        }
    };
    let dir = PathBuf::from(OsString::from_vec(dir));
    if !dir.is_absolute() {
        tracing::warn!(?dir, "ignored a request to open a relative path");
        return None;
    }
    Some(dir)
}

/// Marks the entry of the navigation bar that creates a playlist.
struct NewPlaylistButton;

pub struct App {
    core: Core,
    about: About,
    nav: nav_bar::Model,
    toasts: Toasts<Message>,
    state: State,

    index: Index,
    /// Counts scans of the music folder.
    scan_request: u64,
    queue: Queue,
    /// `None` if GStreamer is unusable.
    player: Option<Player>,
    /// The queue was played to its end, so playing again starts it over.
    finished: bool,
    /// Tracks in a row that could not be played.
    failures: usize,
    /// The queue entry the user is going back from, until a track before it really plays.
    going_back: Option<u64>,
    /// Where the user is moving the seek slider to.
    seek_target: Option<Duration>,
    /// Counts movements of the seek slider.
    seek_revision: u64,
    /// Counts requests for the cover of the current track.
    art_request: u64,

    /// What the current page's list shows of its rows or albums.
    in_view: Range<usize>,
    /// The same for the list of what is up next.
    up_next_in_view: Range<usize>,
    scale: f32,
    /// Zero until it is known.
    window_width: f32,

    /// Counts requests for lyrics.
    lyrics_request: u64,
    /// The search under way, which ends when this is dropped.
    lyrics_search: Option<task::Handle>,
    /// When another line or word of the shown lyrics is current.
    lyrics_cues: Arc<[Duration]>,

    store: Option<Store>,
    config_file: Option<cosmic_config::Config>,
    config: Config,
    /// Counts changes to the settings.
    config_revision: u64,
    config_unsaved: bool,
    config_saved_at: Option<Instant>,
}

impl Application for App {
    type Executor = cosmic::executor::Default;
    type Flags = Flags;
    type Message = Message;
    const APP_ID: &'static str = APP_ID;

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, flags: Flags) -> (Self, Task<Message>) {
        let config_file = cosmic_config::Config::new(APP_ID, Config::VERSION)
            .inspect_err(|why| tracing::error!(%why, "settings will not be kept"))
            .ok();
        let store = dirs::data_dir().map(|dir| Store::new(dir.join(APP_ID).join("playlists.json")));
        if store.is_none() {
            tracing::error!("no data directory, playlists will not be kept");
        }
        let (mut app, load) = Self::new(core, flags, store, config_file);
        let player = match Player::new(None) {
            Ok(player) => {
                app.set_player(player);
                Task::none()
            }
            Err(why) => {
                tracing::error!(error = format!("{why:#}"), "no playback");
                app.toast(fl!("toast-no-player", reason = why.to_string()))
            }
        };
        let start = Task::batch([load, player, app.scan(), app.update_title()]);
        (app, start)
    }

    fn nav_model(&self) -> Option<&nav_bar::Model> {
        Some(&self.nav)
    }

    fn nav_context_menu(&self) -> Option<Vec<menu::Tree<cosmic::Action<Message>>>> {
        Some(ui::nav_context_menu(&self.nav))
    }

    fn on_nav_select(&mut self, id: nav_bar::Id) -> Task<Message> {
        if let Some(page) = self.nav.data::<Page>(id).cloned() {
            self.update(Message::Open(page))
        } else if self.nav.data::<NewPlaylistButton>(id).is_some() {
            self.update(Message::NewPlaylistDialog(Vec::new()))
        } else {
            // The entry is gone. The bar keeps the focus on an entry that was clicked, so the
            // Enter key that names a new playlist also selects the button from before.
            Task::none()
        }
    }

    fn header_start(&self) -> Vec<Element<'_, Message>> {
        ui::header_start(&self.state)
    }

    fn header_end(&self) -> Vec<Element<'_, Message>> {
        ui::header_end(&self.state)
    }

    fn view(&self) -> Element<'_, Message> {
        widget::toaster(&self.toasts, ui::content(&self.state))
    }

    fn footer(&self) -> Option<Element<'_, Message>> {
        ui::footer(&self.state)
    }

    fn dialog(&self) -> Option<Element<'_, Message>> {
        ui::dialog(&self.state)
    }

    fn context_drawer(&self) -> ContextDrawer<'_, Message> {
        ui::context_drawer(&self.state, &self.about)
    }

    fn on_escape(&mut self) -> Task<Message> {
        if self.state.dialog.is_some() {
            self.state.dialog = None;
        } else if self.state.up_next_open && self.up_next_covers() {
            self.state.up_next_open = false;
        } else if self.state.lyrics.open {
            self.close_lyrics();
        } else if self.state.search_active {
            self.close_search();
            self.refresh();
        } else {
            self.state.up_next_open = false;
        }
        Task::none()
    }

    fn on_window_resize(&mut self, id: window::Id, width: f32, _height: f32) {
        if self.core.main_window_is(id) {
            self.window_width = width;
        }
    }

    /// Ctrl+F
    fn on_search(&mut self) -> Task<Message> {
        if self.state.dialog.is_some() {
            return Task::none();
        }
        self.uncover_page();
        self.state.search_active = true;
        focus(SEARCH_INPUT)
    }

    fn on_app_exit(&mut self) -> Option<Message> {
        self.save_config();
        None
    }

    fn on_close_requested(&self, _id: window::Id) -> Option<Message> {
        if self.config_unsaved {
            self.write_config();
        }
        None
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut subscriptions = vec![
            self.core
                .watch_config::<Config>(APP_ID)
                .map(|update| Message::ConfigChanged(update.config)),
            event::listen_with(rescaled),
        ];
        if self.state.dialog.is_none() {
            subscriptions.push(event::listen_with(shortcut));
        }
        if let Some(player) = &self.player {
            subscriptions.push(player.events().map(Message::Player));
            if self.state.playback.status == PlayStatus::Playing {
                let cues = if self.state.lyrics.open {
                    self.lyrics_cues.clone()
                } else {
                    Arc::default()
                };
                subscriptions.push(player.ticks(cues).map(Message::Player));
            }
        }
        Subscription::batch(subscriptions)
    }

    /// Another instance was started, and left it to this one. The window comes to the front by
    /// itself.
    fn dbus_activation(&mut self, message: dbus_activation::Message) -> Task<Message> {
        match folder_to_open(&message.msg) {
            Some(dir) => self.update(Message::OpenFolder(dir)),
            None => Task::none(),
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        let task = self.handle(message);
        // Whatever happened may have changed which rows are in view.
        let covers = self.load_covers();
        // So may the track have.
        Task::batch([task, covers, self.load_lyrics()])
    }
}

/// Messages
impl App {
    fn handle(&mut self, message: Message) -> Task<Message> {
        match message {
            // Playback
            Message::PlayRow(index) => return self.play_row(index),
            Message::PlayAll => return self.play_all(),
            Message::ShuffleAll => {
                self.set_shuffle(true);
                return Task::batch([self.play_all(), self.settings_changed()]);
            }
            Message::PlayPause => return self.play_pause(),
            Message::Next => {
                self.failures = 0;
                return self.next(true);
            }
            Message::Previous => return self.previous(),
            Message::SeekPreview(seconds) => {
                if let Ok(position) = Duration::try_from_secs_f64(seconds)
                    && self.state.playback.status != PlayStatus::Stopped
                {
                    self.preview_seek(position);
                }
            }
            Message::SeekCommit => {
                if let Some(position) = self.seek_target.take() {
                    self.state.lyrics.following = true;
                    self.seek(position);
                }
            }
            Message::SeekStep(seconds) => return self.step_seek(seconds),
            Message::SeekStepped(revision) => {
                if revision == self.seek_revision {
                    return self.handle(Message::SeekCommit);
                }
            }
            Message::SeekTo(position) => {
                self.state.lyrics.following = true;
                self.seek(position);
            }
            Message::SetVolume(volume) => {
                if volume.is_finite() {
                    self.state.playback.volume = volume.clamp(0.0, 1.0);
                    self.state.playback.muted = false;
                    self.apply_volume();
                    return self.settings_changed();
                }
            }
            Message::ToggleMute => {
                self.state.playback.muted = !self.state.playback.muted;
                self.apply_volume();
            }
            Message::ToggleShuffle => {
                self.set_shuffle(!self.state.playback.shuffle);
                return self.settings_changed();
            }
            Message::CycleRepeat => {
                self.state.playback.repeat = match self.state.playback.repeat {
                    RepeatMode::Off => RepeatMode::All,
                    RepeatMode::All => RepeatMode::One,
                    RepeatMode::One => RepeatMode::Off,
                };
                return self.settings_changed();
            }
            Message::PlayNext(id) => {
                let title = self.track(&id).display_title();
                self.queue.play_next(id);
                self.queue_changed();
                return self.toast(fl!("toast-queued", title = title));
            }
            Message::Enqueue(id) => {
                let title = self.track(&id).display_title();
                self.queue.enqueue(id);
                self.queue_changed();
                return self.toast(fl!("toast-queued", title = title));
            }
            Message::ToggleUpNext => self.state.up_next_open = !self.state.up_next_open,
            Message::SkipTo(index) => {
                if self.queue.skip_to(index) {
                    self.failures = 0;
                    return self.play_current();
                }
            }
            Message::Reshuffle => {
                self.queue.reshuffle();
                self.state.playback.shuffle = true;
                self.queue_changed();
                return self.settings_changed();
            }
            Message::RemoveFromQueue(index) => return self.remove_from_queue(index),
            Message::ClearQueue => {
                self.queue.clear();
                self.stop();
                return self.show_current();
            }

            // Browsing
            Message::Open(page) => {
                // Albums and artists open in album order, whatever order the songs are in.
                (self.state.sort, self.state.sort_descending) = match page {
                    Page::Album(..) | Page::Artist(_) => (SortKey::Album, false),
                    _ => (self.config.sort, self.config.sort_descending),
                };
                self.state.page = page;
                self.uncover_page();
                self.close_search();
                self.refresh();
                self.activate_nav();
            }
            Message::ToggleSearch => {
                if self.state.search_active {
                    self.close_search();
                    self.refresh();
                } else {
                    return self.on_search();
                }
            }
            Message::Search(text) => {
                self.uncover_page();
                self.state.search = text;
                self.refresh();
            }
            Message::Sort(key) => return self.sort(key),
            Message::Rescan => {
                if self.state.scan != ScanStatus::Scanning {
                    return self.scan();
                }
            }

            Message::OpenFolder(dir) => return self.open_folder(dir),

            Message::Scrolled(rows) => self.in_view = rows,
            Message::UpNextScrolled(rows) => self.up_next_in_view = rows,

            // Lyrics
            Message::ToggleLyrics if self.state.lyrics.open => self.close_lyrics(),
            Message::ToggleLyrics => {
                self.uncover_page();
                self.state.lyrics.open = true;
                self.state.lyrics.following = true;
                // They may be there by now.
                self.forget_lyrics_unless_found();
            }
            Message::RetryLyrics => self.forget_lyrics_unless_found(),
            Message::LyricsScrolled => self.state.lyrics.following = false,
            Message::FollowLyrics => self.state.lyrics.following = true,
            Message::SetLyricsOnline(online) => {
                self.set_lyrics_online(online);
                return self.settings_changed();
            }

            // Playlists
            Message::NewPlaylistDialog(tracks) => {
                self.state.dialog = Some(Dialog::NewPlaylist(String::new(), tracks));
                return focus(DIALOG_INPUT);
            }
            Message::RenamePlaylistDialog(id) => {
                if let Some(playlist) = self.state.playlists.iter().find(|p| p.id == id) {
                    self.state.dialog = Some(Dialog::RenamePlaylist(id, playlist.name.clone()));
                    return focus(DIALOG_INPUT);
                }
            }
            Message::DeletePlaylistDialog(id) => {
                self.state.dialog = Some(Dialog::DeletePlaylist(id));
            }
            Message::ExportPlaylistDialog(id) => {
                self.state.dialog = Some(Dialog::ExportPlaylist(id, export::Options::default()));
            }
            Message::DialogText(text) => {
                if let Some(Dialog::NewPlaylist(name, _) | Dialog::RenamePlaylist(_, name)) =
                    &mut self.state.dialog
                {
                    *name = text;
                }
            }
            Message::DialogExport(chosen) => {
                if let Some(Dialog::ExportPlaylist(_, options)) = &mut self.state.dialog {
                    *options = chosen;
                }
            }
            Message::DialogConfirm => return self.confirm_dialog(),
            Message::DialogCancel => self.state.dialog = None,
            Message::AddToPlaylist(id, track) => {
                if playlists::add(&mut self.state.playlists, id, &track) {
                    let title = self.track(&track).display_title();
                    let name = self.playlist_name(id);
                    return Task::batch([
                        self.playlists_changed(),
                        self.toast(fl!("toast-added", title = title, playlist = name)),
                    ]);
                }
            }
            Message::RemoveFromPlaylist(id, position) => {
                if playlists::remove(&mut self.state.playlists, id, position) {
                    return self.playlists_changed();
                }
            }
            Message::MoveInPlaylist(id, position, offset) => {
                if playlists::shift(&mut self.state.playlists, id, position, offset) {
                    return self.playlists_changed();
                }
            }
            Message::PlaylistExported(name, result) => return self.playlist_exported(name, result),
            Message::ImportPlaylists => return self.import_playlists(),
            Message::PlaylistsImported(result) => return self.playlists_imported(result),

            // Window
            Message::ToggleContext(page) => {
                if self.state.context_page == page {
                    let show = !self.core.show_context();
                    self.set_show_context(show);
                } else {
                    self.state.context_page = page;
                    self.set_show_context(true);
                }
            }
            Message::LaunchUrl(url) => {
                if let Err(why) = open::that_detached(&url) {
                    tracing::error!(%url, %why, "opening a link");
                }
            }
            Message::CloseToast(id) => self.toasts.remove(id),
            Message::Rescaled(scale) => {
                if scale != self.scale {
                    self.scale = scale;
                    self.state.covers.set_scale(scale);
                    return self.load_art();
                }
            }

            // Engine
            Message::LibraryLoaded(request, result) => {
                return self.library_loaded(request, result);
            }
            Message::ArtLoaded(request, art) => {
                if request == self.art_request {
                    self.state.playback.art = art;
                }
            }
            Message::CoversLoaded(loaded) => self.state.covers.finish(loaded),
            Message::LyricsLoaded(request, result) => self.lyrics_loaded(request, result),
            Message::Player(event) => return self.player_event(event),
            Message::ConfigChanged(config) => {
                let echo = self.config_unsaved
                    || self
                        .config_saved_at
                        .is_some_and(|at| at.elapsed() < ECHO_PERIOD);
                if !echo && config != self.config {
                    self.config = config;
                    self.apply_config();
                    self.refresh();
                }
            }
            Message::SaveSettings(revision) => {
                if revision == self.config_revision {
                    self.save_config();
                }
            }
        }
        Task::none()
    }
}

impl App {
    fn new(
        core: Core,
        flags: Flags,
        mut store: Option<Store>,
        config_file: Option<cosmic_config::Config>,
    ) -> (Self, Task<Message>) {
        let about = About::default()
            .name(fl!("app-title"))
            .icon(widget::icon::from_svg_bytes(APP_ICON))
            .version(env!("CARGO_PKG_VERSION"))
            .links([(fl!("repository"), env!("CARGO_PKG_REPOSITORY"))])
            .license(env!("CARGO_PKG_LICENSE"));
        let config = config_file.as_ref().map_or_else(Config::default, |file| {
            Config::get_entry(file).unwrap_or_else(|(_, config)| config)
        });
        let playlists = store.as_mut().map_or(Ok(Vec::new()), Store::load);

        let mut app = Self {
            core,
            about,
            nav: nav_bar::Model::default(),
            toasts: Toasts::new(Message::CloseToast),
            state: State {
                music_dir: flags.music_dir,
                ..State::default()
            },
            index: Index::default(),
            scan_request: 0,
            queue: Queue::default(),
            player: None,
            finished: false,
            failures: 0,
            going_back: None,
            seek_target: None,
            seek_revision: 0,
            art_request: 0,
            in_view: 0..0,
            up_next_in_view: 0..0,
            scale: 1.0,
            window_width: 0.0,
            lyrics_request: 0,
            lyrics_search: None,
            lyrics_cues: Arc::default(),
            store,
            config_file,
            config,
            config_revision: 0,
            config_unsaved: false,
            config_saved_at: None,
        };
        let task = match playlists {
            Ok(playlists) => {
                app.state.playlists = playlists;
                Task::none()
            }
            Err(why) => {
                tracing::error!(error = format!("{why:#}"), "reading the playlists");
                app.toast(fl!("toast-playlists-unreadable"))
            }
        };
        app.apply_config();
        app.rebuild_nav();
        app.refresh();
        (app, task)
    }

    fn set_player(&mut self, player: Player) {
        self.player = Some(player);
        self.apply_volume();
    }
}

/// Keyboard shortcuts, for keys that no widget made use of.
fn shortcut(event: Event, status: event::Status, _window: window::Id) -> Option<Message> {
    let Event::Keyboard(keyboard::Event::KeyPressed {
        key,
        modifiers,
        repeat: false,
        ..
    }) = event
    else {
        return None;
    };
    if status == event::Status::Captured {
        return None;
    }
    let ctrl = modifiers == keyboard::Modifiers::CTRL;
    match key.as_ref() {
        Key::Character(" ") if modifiers.is_empty() => Some(Message::PlayPause),
        Key::Named(Named::ArrowRight) if ctrl => Some(Message::Next),
        Key::Named(Named::ArrowLeft) if ctrl => Some(Message::Previous),
        _ => None,
    }
}

fn rescaled(event: Event, _status: event::Status, _window: window::Id) -> Option<Message> {
    match event {
        Event::Window(window::Event::Rescaled(scale)) => Some(Message::Rescaled(scale)),
        _ => None,
    }
}

fn focus(id: &'static str) -> Task<Message> {
    widget::text_input::focus(widget::Id::new(id))
}

/// Playback
impl App {
    /// The library's record of a track, or a bare one if it is not in there.
    fn track(&self, id: &TrackId) -> Arc<Track> {
        self.state
            .library
            .get(id)
            .cloned()
            .unwrap_or_else(|| Arc::new(Track::untagged(id)))
    }

    fn play_row(&mut self, index: usize) -> Task<Message> {
        let Some(row) = self.state.rows.get(index) else {
            return Task::none();
        };
        if self.state.page == Page::Queue {
            self.queue.jump(row.position);
        } else {
            if !row.available {
                let title = row.track.display_title();
                return self.toast(fl!("toast-missing", title = title));
            }
            let available = |rows: &[Row]| rows.iter().filter(|row| row.available).count();
            let start = available(&self.state.rows[..index]);
            self.queue.set(available_ids(&self.state.rows), Some(start));
        }
        self.failures = 0;
        self.play_current()
    }

    fn play_all(&mut self) -> Task<Message> {
        let tracks: Vec<TrackId> = match self.state.page {
            // Start over from the order the tracks were queued in.
            Page::Queue if self.state.search.is_empty() => {
                self.queue.original_tracks().cloned().collect()
            }
            // These pages list no tracks, so play everything.
            Page::Albums | Page::Artists => self
                .index
                .tracks(
                    &Page::Songs,
                    &Query::default(),
                    self.config.sort,
                    self.config.sort_descending,
                )
                .iter()
                .map(|track| track.id.clone())
                .collect(),
            _ => available_ids(&self.state.rows),
        };
        if tracks.is_empty() {
            return Task::none();
        }
        self.queue.set(tracks, None);
        self.failures = 0;
        self.play_current()
    }

    fn play_pause(&mut self) -> Task<Message> {
        // The shortcut works exactly when the button does.
        if !self.state.can_play() {
            return Task::none();
        }
        match self.state.playback.status {
            PlayStatus::Playing => {
                if let Some(player) = &self.player {
                    player.pause();
                }
                self.state.playback.status = PlayStatus::Paused;
                Task::none()
            }
            PlayStatus::Paused => {
                if let Some(player) = &self.player {
                    player.resume();
                }
                self.state.playback.status = PlayStatus::Playing;
                Task::none()
            }
            PlayStatus::Stopped => {
                self.failures = 0;
                if self.queue.is_empty() {
                    return self.play_all();
                }
                if self.finished || self.queue.current().is_none() {
                    // On to what was queued since, or else back to the start.
                    self.queue.advance(RepeatMode::All, true);
                }
                self.play_current()
            }
        }
    }

    /// Moves on, or stops at the end of the queue.
    fn next(&mut self, record: bool) -> Task<Message> {
        // Repeating one track is about its end. Asked to move on, treat the queue as repeating.
        let repeat = match self.state.playback.repeat {
            RepeatMode::Off => RepeatMode::Off,
            RepeatMode::All | RepeatMode::One => RepeatMode::All,
        };
        if self.queue.advance(repeat, record) {
            self.play_current()
        } else {
            self.finish();
            Task::none()
        }
    }

    fn previous(&mut self) -> Task<Message> {
        self.failures = 0;
        let position = self.player.as_ref().and_then(Player::position);
        let restart = position.unwrap_or(self.state.playback.position) > RESTART_AFTER;
        let from = self.going_back.or(self.queue.current_key());
        if !restart && self.queue.previous(self.state.playback.repeat) {
            return self.play_back(from);
        }
        if self.state.playback.status == PlayStatus::Stopped {
            if self.queue.current().is_some() {
                return self.play_current();
            }
        } else {
            self.seek(Duration::ZERO);
        }
        Task::none()
    }

    /// Plays the queue's current entry, having gone back to it `from` another.
    fn play_back(&mut self, from: Option<u64>) -> Task<Message> {
        let task = self.play_current();
        // There is no other if the entry that was current has been removed.
        self.going_back = from.or(self.queue.current_key());
        task
    }

    /// Plays the queue's current entry from the beginning.
    fn play_current(&mut self) -> Task<Message> {
        let Some(id) = self.queue.current().cloned() else {
            self.stop();
            return self.show_current();
        };
        self.finished = false;
        self.going_back = None;
        if let Some(player) = &self.player {
            player.load(&id);
            self.state.playback.status = PlayStatus::Playing;
            // The audio server may have restored another volume for a new stream.
            self.apply_volume();
        }
        self.show_current()
    }

    /// Makes the queue's current entry the shown track, at the beginning.
    fn show_current(&mut self) -> Task<Message> {
        let track = self.queue.current().map(|id| self.track(id));
        self.seek_target = None;
        let playback = &mut self.state.playback;
        playback.position = Duration::ZERO;
        playback.duration = track.as_ref().and_then(|track| track.duration);
        playback.current = track;
        self.queue_changed();
        Task::batch([self.load_art(), self.update_title()])
    }

    /// Loads the cover of the current track.
    fn load_art(&mut self) -> Task<Message> {
        // Answers to earlier requests no longer count.
        self.art_request += 1;
        let request = self.art_request;
        let Some(track) = &self.state.playback.current else {
            self.state.playback.art = None;
            return Task::none();
        };
        // The old cover stays up until then, which avoids flicker within an album.
        let id = track.id.clone();
        let scale = self.scale;
        cosmic::task::future(async move {
            let load = move || covers::load(id, ui::LARGEST_COVER, scale).map(Art::new);
            let art = tokio::task::spawn_blocking(load).await;
            Message::ArtLoaded(request, art.ok().flatten())
        })
    }

    /// Stops at the end of the queue.
    fn finish(&mut self) {
        self.stop();
        self.finished = true;
    }

    fn stop(&mut self) {
        if let Some(player) = &self.player {
            player.stop();
        }
        self.finished = false;
        self.going_back = None;
        self.seek_target = None;
        self.state.playback.status = PlayStatus::Stopped;
        self.state.playback.position = Duration::ZERO;
    }

    /// Shows where the seek slider was moved to, without seeking yet.
    fn preview_seek(&mut self, position: Duration) {
        self.seek_target = Some(position);
        self.seek_revision += 1;
        self.state.playback.position = position;
    }

    /// Moves on from the shown position, which includes earlier steps, and seeks a little later.
    fn step_seek(&mut self, seconds: f64) -> Task<Message> {
        let playback = &self.state.playback;
        let target = (playback.position.as_secs_f64() + seconds).max(0.0);
        let Ok(mut position) = Duration::try_from_secs_f64(target) else {
            return Task::none();
        };
        if playback.status == PlayStatus::Stopped {
            return Task::none();
        }
        if let Some(duration) = playback.duration {
            position = position.min(duration);
        }
        self.preview_seek(position);
        let revision = self.seek_revision;
        cosmic::task::future(async move {
            tokio::time::sleep(STEP_DELAY).await;
            Message::SeekStepped(revision)
        })
    }

    fn seek(&mut self, position: Duration) {
        self.seek_target = None;
        let Some(player) = &self.player else { return };
        if self.state.playback.status == PlayStatus::Stopped {
            return;
        }
        let position = match self.state.playback.duration {
            Some(duration) => position.min(duration),
            None => position,
        };
        if player.seek(position) {
            self.state.playback.position = position;
        } else if let Some(position) = player.position() {
            self.state.playback.position = position;
        }
    }

    fn player_event(&mut self, event: PlayerEvent) -> Task<Message> {
        let Some(player) = &self.player else {
            return Task::none();
        };
        if event.generation != player.generation() {
            return Task::none();
        }
        // Moving on would start to play. Stopped, playing again tries the same track.
        let paused = self.state.playback.status == PlayStatus::Paused;
        match event.kind {
            PlayerEventKind::EndOfTrack => {
                // Some broken files just end at once. They must not repeat forever.
                if player.position().is_none_or(|position| position.is_zero()) {
                    if paused {
                        self.stop();
                        return Task::none();
                    }
                    return self.track_failed();
                }
                self.failures = 0;
                if self.state.playback.repeat == RepeatMode::One {
                    self.play_current()
                } else {
                    self.next(true)
                }
            }
            PlayerEventKind::Error(why) => {
                tracing::warn!(track = ?self.queue.current(), %why, "unplayable");
                let title = match &self.state.playback.current {
                    Some(track) => track.display_title(),
                    None => String::new(),
                };
                let toast = self.toast(fl!("toast-unplayable", title = title));
                if paused {
                    self.stop();
                    return toast;
                }
                Task::batch([toast, self.track_failed()])
            }
            PlayerEventKind::Position(position) => {
                if !position.is_zero() {
                    self.failures = 0;
                    self.going_back = None;
                }
                if self.seek_target.is_none() && self.state.playback.status == PlayStatus::Playing {
                    self.state.playback.position = position;
                }
                Task::none()
            }
            PlayerEventKind::DurationChanged => {
                if let Some(duration) = player.duration() {
                    self.state.playback.duration = Some(duration);
                }
                Task::none()
            }
            PlayerEventKind::ClockLost => {
                if self.state.playback.status == PlayStatus::Playing {
                    player.reclock();
                }
                Task::none()
            }
        }
    }

    /// Moves on from a track that could not be played, unless that is true of all of them.
    fn track_failed(&mut self) -> Task<Message> {
        self.failures += 1;
        let limit = self.queue.len().min(MAX_FAILURES);
        if let Some(from) = self.going_back {
            if self.failures < limit && self.queue.previous(self.state.playback.repeat) {
                return self.play_back(Some(from));
            }
            // Nothing further back plays, so return to where the user came from.
            self.failures = 0;
            if self.queue.return_to(from) {
                return self.play_current();
            }
        }
        if self.failures >= limit {
            self.failures = 0;
            self.finish();
            return self.toast(fl!("toast-nothing-playable"));
        }
        self.next(false)
    }

    fn remove_from_queue(&mut self, index: usize) -> Task<Message> {
        match self.queue.remove(index, self.state.playback.repeat) {
            Removed::Nothing => Task::none(),
            Removed::Other => {
                self.queue_changed();
                Task::none()
            }
            Removed::Current if self.state.playback.status == PlayStatus::Playing => {
                self.play_current()
            }
            Removed::Current => {
                self.stop();
                self.show_current()
            }
        }
    }

    fn set_shuffle(&mut self, shuffle: bool) {
        self.state.playback.shuffle = shuffle;
        self.queue.set_shuffle(shuffle);
        self.queue_changed();
    }

    fn queue_changed(&mut self) {
        self.state.playback.queue_index = self.queue.position();
        self.state.playback.queued = !self.queue.is_empty();
        self.refresh_up_next();
        if self.state.page == Page::Queue {
            self.refresh();
        }
    }

    fn apply_volume(&self) {
        if let Some(player) = &self.player {
            player.set_volume(self.state.playback.volume);
            player.set_muted(self.state.playback.muted);
        }
    }
}

fn available_ids(rows: &[Row]) -> Vec<TrackId> {
    rows.iter()
        .filter(|row| row.available)
        .map(|row| row.track.id.clone())
        .collect()
}

/// Browsing
impl App {
    fn scan(&mut self) -> Task<Message> {
        self.state.scan = ScanStatus::Scanning;
        // Results of earlier scans no longer count.
        self.scan_request += 1;
        let request = self.scan_request;
        let dir = self.state.music_dir.clone();
        cosmic::task::future(async move {
            let result = tokio::task::spawn_blocking(move || library::scan(&dir)).await;
            let result = result.unwrap_or_else(|why| {
                tracing::error!(%why, "scanning");
                Err(fl!("scan-crashed"))
            });
            Message::LibraryLoaded(request, result)
        })
    }

    fn open_folder(&mut self, dir: PathBuf) -> Task<Message> {
        if dir == self.state.music_dir {
            return self.update(Message::Rescan);
        }
        self.state.music_dir = dir;
        // If the new folder cannot be read, the old one must not seem to be it.
        self.state.library.clear();
        self.index = Index::default();
        let scan = self.scan();
        // The open page may be about an album or artist of the old folder.
        Task::batch([scan, self.update(Message::Open(Page::Songs))])
    }

    fn library_loaded(
        &mut self,
        request: u64,
        result: Result<Vec<Arc<Track>>, String>,
    ) -> Task<Message> {
        if request != self.scan_request {
            return Task::none();
        }
        let mut failure = Task::none();
        match result {
            Ok(tracks) => {
                self.index = Index::new(&tracks);
                self.state.library = tracks.into_iter().map(|t| (t.id.clone(), t)).collect();
                self.state.scan = ScanStatus::Ready;
            }
            Err(why) => {
                // The page only shows this in place of a library.
                if !self.state.library.is_empty() {
                    failure = self.toast(why.clone());
                }
                self.state.scan = ScanStatus::Failed(why);
            }
        }
        self.refresh();
        self.refresh_up_next();
        self.state.covers.refresh();
        let art = Task::batch([failure, self.load_art()]);
        // The tags of the current track may have been edited.
        if let Some(current) = &self.state.playback.current
            && let Some(track) = self.state.library.get(&current.id)
        {
            self.state.playback.current = Some(track.clone());
            return Task::batch([art, self.update_title()]);
        }
        art
    }

    /// Starts to load the covers in view that are missing.
    fn load_covers(&mut self) -> Task<Message> {
        Task::batch(self.cover_jobs().into_iter().map(|job| {
            cosmic::task::future(async move {
                let nothing = job.nothing();
                let loaded = tokio::task::spawn_blocking(move || job.run()).await;
                Message::CoversLoaded(loaded.unwrap_or(nothing))
            })
        }))
    }

    fn cover_jobs(&mut self) -> Vec<Job> {
        let state = &mut self.state;
        // The lists may have become shorter since they were drawn.
        let within = |range: &Range<usize>, len: usize| {
            let end = range.end.min(len);
            range.start.min(end)..end
        };
        let of_rows = |rows: &'_ [Row]| -> Vec<(TrackId, Option<String>)> {
            let wanted = rows.iter().filter(|row| row.available);
            wanted
                .map(|row| (row.track.id.clone(), row.track.album.clone()))
                .collect()
        };
        let mut wanted = match state.page {
            Page::Artists => Vec::new(),
            Page::Albums => {
                let rows = state.album_rows();
                within(&self.in_view, rows.len())
                    .filter_map(|row| match rows.get(row) {
                        AlbumRow::Entry(index) => Some(&state.albums[index]),
                        _ => None,
                    })
                    .map(|album| (album.first.clone(), Some(album.album.clone())))
                    .collect()
            }
            _ => of_rows(&state.rows[within(&self.in_view, state.rows.len())]),
        };
        if state.up_next_open {
            let range = within(&self.up_next_in_view, state.up_next.len());
            wanted.extend(of_rows(&state.up_next[range]));
        }
        let wanted = wanted.iter().map(|(id, album)| (id, album.as_deref()));
        state.covers.request(wanted)
    }

    /// Closes whatever is shown in place of the page.
    fn uncover_page(&mut self) {
        self.close_lyrics();
        if self.up_next_covers() {
            self.state.up_next_open = false;
        }
    }

    /// Whether the window is too narrow for what is up next to be beside the page.
    fn up_next_covers(&self) -> bool {
        // The navigation bar is beside the page, too, unless there is little room.
        let nav = if self.core.nav_bar_active() && !self.core.is_condensed() {
            NAV_WIDTH
        } else {
            0.0
        };
        self.window_width / self.core.scale_factor() - nav < ui::SPLIT_WIDTH + CONTENT_MARGIN
    }

    fn refresh_up_next(&mut self) {
        let mut rows = self.rows(self.queue.tracks().cloned(), &Query::default());
        self.state.up_next = rows.split_off(self.queue.upcoming().min(rows.len()));
    }

    /// Recomputes what the current page lists.
    fn refresh(&mut self) {
        let query = Query::new(&self.state.search);
        self.state.albums = self.index.albums(&query);
        self.state.artists = self.index.artists(&query);
        self.state.rows = match &self.state.page {
            Page::Albums | Page::Artists => Vec::new(),
            Page::Queue => self.rows(self.queue.tracks().cloned(), &query),
            Page::Playlist(id) => match self.state.playlists.iter().find(|p| p.id == *id) {
                Some(playlist) => self.rows(
                    playlist.tracks.iter().map(|path| path.as_path().into()),
                    &query,
                ),
                None => Vec::new(),
            },
            page => self
                .index
                .tracks(page, &query, self.state.sort, self.state.sort_descending)
                .into_iter()
                .enumerate()
                .map(|(position, track)| Row {
                    track,
                    position,
                    available: true,
                })
                .collect(),
        };
    }

    fn rows(&self, ids: impl Iterator<Item = TrackId>, query: &Query) -> Vec<Row> {
        // Do not declare everything missing before the first scan is through.
        let unknown = self.state.library.is_empty() && self.state.scan == ScanStatus::Scanning;
        ids.enumerate()
            .filter_map(|(position, id)| match self.state.library.get(&id) {
                Some(track) => self.index.matches(&id, query).then(|| Row {
                    track: track.clone(),
                    position,
                    available: true,
                }),
                None => {
                    let track = Track::untagged(&id);
                    query.matches_track(&track).then(|| Row {
                        track: Arc::new(track),
                        position,
                        available: unknown,
                    })
                }
            })
            .collect()
    }

    fn sort(&mut self, key: SortKey) -> Task<Message> {
        // The queue and playlists have an order of their own.
        if matches!(self.state.page, Page::Queue | Page::Playlist(_)) {
            return Task::none();
        }
        self.state.sort_descending = self.state.sort == key && !self.state.sort_descending;
        self.state.sort = key;
        self.refresh();
        // Sorting one album or artist is not meant for the song list.
        if matches!(self.state.page, Page::Album(..) | Page::Artist(_)) {
            return Task::none();
        }
        self.settings_changed()
    }

    fn close_search(&mut self) {
        self.state.search.clear();
        self.state.search_active = false;
    }

    fn rebuild_nav(&mut self) {
        self.nav.clear();
        for (name, icon_name, page) in [
            (fl!("nav-songs"), "audio-x-generic-symbolic", Page::Songs),
            (fl!("nav-albums"), "media-optical-symbolic", Page::Albums),
            (fl!("nav-artists"), "system-users-symbolic", Page::Artists),
            (fl!("nav-queue"), "playlist-symbolic", Page::Queue),
        ] {
            self.nav
                .insert()
                .text(name)
                .icon(icon::from_name(icon_name))
                .data(page);
        }
        for (i, playlist) in self.state.playlists.iter().enumerate() {
            self.nav
                .insert()
                .text(playlist.name.clone())
                .icon(icon::from_name("playlist-symbolic"))
                .data(Page::Playlist(playlist.id))
                .divider_above(i == 0);
        }
        self.nav
            .insert()
            .text(fl!("new-playlist"))
            .icon(icon::from_name("list-add-symbolic"))
            .data(NewPlaylistButton)
            .divider_above(self.state.playlists.is_empty());
        self.activate_nav();
    }

    /// Highlights the current page, or the list it was opened from.
    fn activate_nav(&mut self) {
        let page = match &self.state.page {
            Page::Album(..) => &Page::Albums,
            Page::Artist(_) => &Page::Artists,
            page => page,
        };
        let entry = self
            .nav
            .iter()
            .find(|id| self.nav.data::<Page>(*id) == Some(page));
        if let Some(entry) = entry {
            self.nav.activate(entry);
        }
    }

    fn update_title(&mut self) -> Task<Message> {
        let title = match &self.state.playback.current {
            Some(track) => match &track.artist {
                Some(artist) => format!("{} — {artist}", track.display_title()),
                None => track.display_title(),
            },
            None => fl!("app-title"),
        };
        match self.core.main_window_id() {
            Some(id) => self.set_window_title(title, id),
            None => Task::none(),
        }
    }

    fn toast(&mut self, message: String) -> Task<Message> {
        self.toasts
            .push(Toast::new(message))
            .map(cosmic::Action::App)
    }
}

/// Lyrics
impl App {
    fn close_lyrics(&mut self) {
        self.state.lyrics.open = false;
        // Without the view, there is no need for an answer.
        if self.lyrics_search.take().is_some() {
            self.state.lyrics.track = None;
        }
    }

    /// Makes `load_lyrics` look again, unless there are some already.
    fn forget_lyrics_unless_found(&mut self) {
        if !matches!(self.state.lyrics.status, LyricsStatus::Ready(_)) {
            self.state.lyrics.track = None;
        }
    }

    fn set_lyrics_online(&mut self, online: bool) {
        if self.state.lyrics.online != online {
            self.state.lyrics.online = online;
            self.forget_lyrics_unless_found();
        }
    }

    /// Starts to look for the lyrics of the current track if they are to be shown.
    fn load_lyrics(&mut self) -> Task<Message> {
        let lyrics = &mut self.state.lyrics;
        let current = self.state.playback.current.as_ref();
        if !lyrics.open || lyrics.track.as_ref() == current.map(|track| &track.id) {
            return Task::none();
        }
        lyrics.track = current.map(|track| track.id.clone());
        lyrics.status = LyricsStatus::Loading;
        lyrics.following = true;
        self.lyrics_cues = Arc::default();
        self.lyrics_search = None;
        // Answers to earlier requests no longer count.
        self.lyrics_request += 1;
        let Some(track) = current.cloned() else {
            return Task::none();
        };
        let (request, online) = (self.lyrics_request, lyrics.online);
        let (task, search) = cosmic::task::future(async move {
            Message::LyricsLoaded(request, lyrics::load(&track, online).await)
        })
        .abortable();
        self.lyrics_search = Some(search.abort_on_drop());
        task
    }

    fn lyrics_loaded(&mut self, request: u64, result: Result<Option<lyrics::Lyrics>, String>) {
        // Without a search under way, the view was closed since.
        if request != self.lyrics_request || self.lyrics_search.take().is_none() {
            return;
        }
        self.state.lyrics.status = match result {
            Ok(Some(lyrics)) => {
                self.lyrics_cues = ui::lyrics_cues(&lyrics).into();
                LyricsStatus::Ready(lyrics)
            }
            Ok(None) => LyricsStatus::Missing,
            Err(why) => {
                tracing::warn!(%why, "looking for lyrics");
                LyricsStatus::Failed(why)
            }
        };
    }
}

/// Playlists
impl App {
    fn playlist_name(&self, id: u64) -> String {
        let playlist = self.state.playlists.iter().find(|p| p.id == id);
        playlist.map(|p| p.name.clone()).unwrap_or_default()
    }

    fn confirm_dialog(&mut self) -> Task<Message> {
        match self.state.dialog.take() {
            Some(Dialog::NewPlaylist(name, tracks)) => {
                let paths = tracks.iter().map(|id| id.to_path_buf()).collect();
                match playlists::create(&mut self.state.playlists, &name, paths) {
                    Some(id) => {
                        let save = self.playlists_changed();
                        // Stay with the track that was added, but show an empty new playlist.
                        let open = match tracks.first() {
                            Some(_) => Task::none(),
                            None => self.update(Message::Open(Page::Playlist(id))),
                        };
                        return Task::batch([save, open]);
                    }
                    None => self.state.dialog = Some(Dialog::NewPlaylist(name, tracks)),
                }
            }
            Some(Dialog::RenamePlaylist(id, name)) => {
                if playlists::rename(&mut self.state.playlists, id, &name) {
                    return self.playlists_changed();
                }
                self.state.dialog = Some(Dialog::RenamePlaylist(id, name));
            }
            Some(Dialog::DeletePlaylist(id)) => {
                if !playlists::delete(&mut self.state.playlists, id) {
                    return Task::none();
                }
                let save = self.playlists_changed();
                let leave = if self.state.page == Page::Playlist(id) {
                    self.update(Message::Open(Page::Songs))
                } else {
                    Task::none()
                };
                return Task::batch([save, leave]);
            }
            Some(Dialog::ExportPlaylist(id, options)) => return self.export_playlist(id, options),
            None => (),
        }
        Task::none()
    }

    fn export_playlist(&self, id: u64, options: export::Options) -> Task<Message> {
        let Some(playlist) = self.state.playlists.iter().find(|p| p.id == id) else {
            return Task::none();
        };
        let name = playlist.name.clone();
        let entries = export::entries(playlist, &self.state.library);
        let music_dir = self.state.music_dir.clone();
        cosmic::task::future(async move {
            let result = export::export(name.clone(), entries, options, music_dir).await;
            let result = result.map_err(|why| {
                tracing::error!(error = format!("{why:#}"), "exporting a playlist");
                why.to_string()
            });
            Message::PlaylistExported(name, result)
        })
    }

    fn playlist_exported(
        &mut self,
        name: String,
        result: Result<Option<Exported>, String>,
    ) -> Task<Message> {
        let text = match result {
            Ok(None) => return Task::none(),
            Ok(Some(exported)) if exported.absolute_instead => {
                fl!("toast-exported-absolute", name = name, file = exported.file)
            }
            Ok(Some(exported)) => fl!("toast-exported", name = name, file = exported.file),
            Err(why) => fl!("toast-export-failed", name = name, reason = why),
        };
        self.toast(text)
    }

    fn import_playlists(&self) -> Task<Message> {
        let library = self.state.library.keys().cloned().collect();
        cosmic::task::future(async move {
            let result = import::import(library).await.map_err(|why| {
                tracing::error!(error = format!("{why:#}"), "importing playlists");
                why.to_string()
            });
            Message::PlaylistsImported(result)
        })
    }

    fn playlists_imported(
        &mut self,
        result: Result<Vec<import::Outcome>, String>,
    ) -> Task<Message> {
        let outcomes = match result {
            Ok(outcomes) => outcomes,
            Err(why) => return self.toast(fl!("toast-import-unavailable", reason = why)),
        };
        let mut tasks = Vec::new();
        let mut first = None;
        for (file, outcome) in outcomes {
            let text = match outcome {
                Ok(imported) => {
                    let name = playlists::unused_name(&self.state.playlists, &imported.name);
                    let id = playlists::create(&mut self.state.playlists, &name, imported.tracks);
                    first = first.or(id);
                    fl!(
                        "toast-imported",
                        name = name,
                        found = imported.found,
                        missing = imported.missing,
                        streams = imported.streams
                    )
                }
                Err(why) => fl!("toast-import-failed", file = file, reason = why),
            };
            tasks.push(self.toast(text));
        }
        if let Some(id) = first {
            tasks.push(self.playlists_changed());
            tasks.push(self.update(Message::Open(Page::Playlist(id))));
        }
        Task::batch(tasks)
    }

    fn playlists_changed(&mut self) -> Task<Message> {
        self.rebuild_nav();
        if matches!(self.state.page, Page::Playlist(_)) {
            self.refresh();
        }
        let Some(store) = &self.store else {
            return Task::none();
        };
        if let Err(why) = store.save(&self.state.playlists) {
            tracing::error!(error = format!("{why:#}"), "saving the playlists");
            return self.toast(fl!("toast-playlists-unsaved"));
        }
        Task::none()
    }
}

/// Settings
impl App {
    fn apply_config(&mut self) {
        let volume = self.config.volume;
        self.state.playback.volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            Config::default().volume
        };
        self.state.playback.repeat = self.config.repeat;
        if !matches!(self.state.page, Page::Album(..) | Page::Artist(_)) {
            self.state.sort = self.config.sort;
            self.state.sort_descending = self.config.sort_descending;
        }
        self.apply_volume();
        self.set_lyrics_online(self.config.lyrics_online);
        self.set_shuffle(self.config.shuffle);
    }

    /// Takes over the settings from the state, and writes them once they have settled.
    fn settings_changed(&mut self) -> Task<Message> {
        self.config.volume = self.state.playback.volume;
        self.config.shuffle = self.state.playback.shuffle;
        self.config.repeat = self.state.playback.repeat;
        self.config.lyrics_online = self.state.lyrics.online;
        if !matches!(self.state.page, Page::Album(..) | Page::Artist(_)) {
            self.config.sort = self.state.sort;
            self.config.sort_descending = self.state.sort_descending;
        }
        self.config_unsaved = true;
        self.config_revision += 1;
        let revision = self.config_revision;
        cosmic::task::future(async move {
            tokio::time::sleep(SAVE_DELAY).await;
            Message::SaveSettings(revision)
        })
    }

    fn save_config(&mut self) {
        if self.config_unsaved {
            self.write_config();
            self.config_unsaved = false;
            self.config_saved_at = Some(Instant::now());
        }
    }

    fn write_config(&self) {
        if let Some(file) = &self.config_file
            && let Err(why) = self.config.write_entry(file)
        {
            tracing::error!(%why, "saving the settings");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::tests::{next_event, silent_player, wait_for_position, wav};
    use cosmic::Renderer;
    use cosmic::iced::advanced::{clipboard, renderer::Headless};
    use cosmic::iced::runtime::user_interface::{Cache, UserInterface};
    use cosmic::iced::{Font, Pixels, Point, Size, mouse};
    use std::fs;
    use std::path::Path;

    /// An application without a window, playing to nowhere.
    struct Fixture {
        app: App,
        dir: tempfile::TempDir,
    }

    impl Fixture {
        /// Tracks are named `a`, `b` and so on. Upper-case names are files that cannot be played.
        fn new(names: &str) -> Self {
            let dir = tempfile::tempdir().unwrap();
            for name in names.chars() {
                let path = dir.path().join(format!("{name}.wav"));
                if name.is_uppercase() {
                    fs::write(path, "garbage").unwrap();
                } else {
                    fs::write(path, wav(20)).unwrap();
                }
            }
            let mut fixture = Self {
                app: Self::start(dir.path()),
                dir,
            };
            fixture.send(Message::Sort(SortKey::Title));
            fixture
        }

        fn start(dir: &Path) -> App {
            let flags = Flags {
                music_dir: dir.to_owned(),
                open: None,
            };
            let store = Store::new(dir.join("playlists.json"));
            let (mut app, _) = App::new(Core::default(), flags, Some(store), None);
            app.set_player(silent_player());
            _ = app.update(Message::LibraryLoaded(0, library::scan(dir)));
            app
        }

        fn send(&mut self, message: Message) {
            _ = self.app.update(message);
        }

        fn id(&self, name: &str) -> TrackId {
            self.dir.path().join(format!("{name}.wav")).into()
        }

        fn current(&self) -> String {
            let current = self.app.state.playback.current.as_ref();
            current.map(|t| t.display_title()).unwrap_or_default()
        }

        fn status(&self) -> PlayStatus {
            self.app.state.playback.status
        }

        fn rows(&self) -> String {
            let rows = self.app.state.rows.iter();
            rows.map(|row| row.track.display_title()).collect()
        }

        /// Delivers what the player reports until nothing has come for a while.
        fn settle(&mut self) {
            while let Some(event) = self.app.player.as_ref().and_then(next_event) {
                self.send(Message::Player(event));
            }
        }

        fn player(&self) -> &Player {
            self.app.player.as_ref().unwrap()
        }

        fn play_past(&self, position: Duration) {
            wait_for_position(self.player(), position);
        }

        /// Reports something about the loaded track.
        fn report(&mut self, kind: PlayerEventKind) {
            let generation = self.player().generation();
            self.send(Message::Player(PlayerEvent { generation, kind }));
        }

        fn end_track(&mut self) {
            self.play_past(Duration::from_millis(1));
            self.report(PlayerEventKind::EndOfTrack);
        }

        fn fail_track(&mut self) {
            self.report(PlayerEventKind::Error("gone".into()));
        }

        fn tick(&mut self, seconds: u64) {
            self.report(PlayerEventKind::Position(Duration::from_secs(seconds)));
        }

        /// Clicks the play button, and returns whether it was enabled.
        async fn click_play(&mut self) -> bool {
            let renderer = Renderer::new(Font::default(), Pixels(14.0), Some("tiny-skia")).await;
            let mut renderer = renderer.unwrap();
            let size = Size::new(1000.0, 200.0);
            let bar = ui::footer(&self.app.state).unwrap();
            let mut bar = UserInterface::build(bar, size, Cache::new(), &mut renderer);
            let mut messages = Vec::new();
            // The button is in the middle, near the top.
            let position = Point::new(size.width / 2.0, 24.0);
            for event in [
                mouse::Event::CursorMoved { position },
                mouse::Event::ButtonPressed(mouse::Button::Left),
                mouse::Event::ButtonReleased(mouse::Button::Left),
            ] {
                _ = bar.update(
                    &[Event::Mouse(event)],
                    mouse::Cursor::Available(position),
                    &mut renderer,
                    &mut clipboard::Null,
                    &mut messages,
                );
            }
            drop(bar);
            let enabled = !messages.is_empty();
            for message in messages {
                self.send(message);
            }
            enabled
        }
    }

    #[tokio::test]
    async fn play_button_does_the_same_as_the_shortcut() {
        // The library, the page, the search, what waits in the queue, and what should play.
        for (names, page, search, queued, plays) in [
            ("ab", Page::Songs, "", "", "a"),
            ("ab", Page::Songs, "b", "", "b"),
            ("ab", Page::Songs, "x", "", ""),
            ("ab", Page::Albums, "", "", "a"),
            ("ab", Page::Albums, "x", "", "a"),
            ("ab", Page::Artists, "", "", "a"),
            ("ab", Page::Artists, "x", "", "a"),
            ("ab", Page::Queue, "", "", ""),
            ("ab", Page::Playlist(1), "", "", ""),
            // The queue goes first, even if the page does not show it.
            ("ab", Page::Queue, "", "b", "b"),
            ("ab", Page::Queue, "x", "b", "b"),
            ("ab", Page::Songs, "", "b", "b"),
            ("ab", Page::Songs, "x", "b", "b"),
            ("ab", Page::Albums, "", "b", "b"),
            ("", Page::Songs, "", "", ""),
            ("", Page::Albums, "", "", ""),
            ("", Page::Artists, "", "", ""),
            ("", Page::Queue, "", "", ""),
        ] {
            let case = format!("{names:?}, {page:?}, {search:?}, {queued:?}");
            for button in [true, false] {
                let mut f = Fixture::new(names);
                // A playlist of nothing but a missing file.
                f.app.state.playlists = vec![crate::model::Playlist {
                    id: 1,
                    name: String::new(),
                    tracks: vec!["/gone.wav".into()],
                }];
                f.send(Message::Open(page.clone()));
                f.send(Message::Search(search.into()));
                if !queued.is_empty() {
                    f.send(Message::Enqueue(f.id(queued)));
                }
                if button {
                    assert_eq!(f.click_play().await, !plays.is_empty(), "{case}");
                } else {
                    f.send(Message::PlayPause);
                }
                assert_eq!(f.current(), plays, "{case}");
                let playing = f.status() == PlayStatus::Playing;
                assert_eq!(playing, !plays.is_empty(), "{case}");
            }
        }
    }

    #[test]
    fn plays_the_visible_rows() {
        let mut f = Fixture::new("abc");
        f.send(Message::PlayRow(1));
        assert_eq!((f.current(), f.status()), ("b".into(), PlayStatus::Playing));
        assert_eq!(f.app.state.playback.queue_index, Some(1));
        f.end_track();
        assert_eq!(f.current(), "c");
        f.end_track();
        assert_eq!((f.current(), f.status()), ("c".into(), PlayStatus::Stopped));
        // Playing again starts over.
        f.send(Message::PlayPause);
        assert_eq!((f.current(), f.status()), ("a".into(), PlayStatus::Playing));
        f.send(Message::PlayPause);
        assert_eq!(f.status(), PlayStatus::Paused);

        f.send(Message::Search("c".into()));
        f.send(Message::PlayAll);
        assert_eq!((f.current(), f.app.queue.len()), ("c".into(), 1));
    }

    #[test]
    fn repeat_one_applies_to_the_end_only() {
        let mut f = Fixture::new("ab");
        f.send(Message::PlayRow(0));
        f.send(Message::CycleRepeat);
        f.send(Message::CycleRepeat);
        assert_eq!(f.app.state.playback.repeat, RepeatMode::One);
        f.end_track();
        assert_eq!(f.current(), "a");
        f.send(Message::Next);
        assert_eq!(f.current(), "b");
    }

    #[test]
    fn previous_restarts_after_a_while() {
        let mut f = Fixture::new("ab");
        f.send(Message::PlayRow(1));
        f.play_past(Duration::from_millis(1));
        f.send(Message::SeekPreview(10.0));
        f.tick(1);
        assert_eq!(f.app.state.playback.position, Duration::from_secs(10));
        f.send(Message::SeekCommit);
        f.play_past(Duration::from_secs(9));
        f.send(Message::Previous);
        assert_eq!(f.current(), "b");
        assert_eq!(f.app.state.playback.position, Duration::ZERO);
        f.settle();
        f.send(Message::Previous);
        assert_eq!(f.current(), "a");
    }

    #[test]
    fn steps_of_the_slider_seek() {
        let mut f = Fixture::new("ab");
        f.send(Message::PlayRow(0));
        f.play_past(Duration::from_millis(1));
        let shown = |f: &Fixture| f.app.state.playback.position;
        // Each step builds on the one before, and only the last one seeks.
        f.send(Message::SeekStep(5.0));
        let first = f.app.seek_revision;
        f.send(Message::SeekStep(5.0));
        f.send(Message::SeekStepped(first));
        assert_eq!(f.app.seek_target, Some(Duration::from_secs(10)));
        f.send(Message::SeekStepped(f.app.seek_revision));
        assert_eq!(f.app.seek_target, None);
        f.play_past(Duration::from_secs(10));
        // The position goes on.
        f.tick(11);
        assert_eq!(shown(&f), Duration::from_secs(11));

        // Dragging right after a step seeks on release only.
        f.send(Message::SeekStep(-20.0));
        assert_eq!(shown(&f), Duration::ZERO);
        let step = f.app.seek_revision;
        f.send(Message::SeekPreview(5.0));
        f.send(Message::SeekStepped(step));
        assert_eq!(f.app.seek_target, Some(Duration::from_secs(5)));
        f.send(Message::SeekCommit);
        assert_eq!(f.app.seek_target, None);

        // A step does not carry over to the next track.
        f.send(Message::SeekStep(60.0));
        assert_eq!(shown(&f), Duration::from_secs(20));
        f.send(Message::Next);
        f.send(Message::SeekStepped(f.app.seek_revision));
        assert_eq!((f.current(), shown(&f)), ("b".into(), Duration::ZERO));
    }

    #[test]
    fn skips_unplayable_tracks() {
        let mut f = Fixture::new("aBCd");
        f.send(Message::PlayRow(1));
        f.settle();
        assert_eq!((f.current(), f.status()), ("d".into(), PlayStatus::Playing));
    }

    #[test]
    fn failing_while_paused_stays_on_the_track() {
        let mut f = Fixture::new("ab");
        f.send(Message::PlayRow(0));
        f.send(Message::PlayPause);
        f.send(Message::SeekPreview(10.0));
        f.fail_track();
        assert_eq!((f.current(), f.status()), ("a".into(), PlayStatus::Stopped));
        assert_eq!(f.app.state.playback.position, Duration::ZERO);
        assert_eq!(f.app.state.playback.queue_index, Some(0));
        f.settle();
        assert_eq!((f.current(), f.status()), ("a".into(), PlayStatus::Stopped));
        // The file is fine by now.
        f.send(Message::PlayPause);
        f.settle();
        assert_eq!((f.current(), f.status()), ("a".into(), PlayStatus::Playing));
        // While playing, it is skipped.
        f.fail_track();
        assert_eq!((f.current(), f.status()), ("b".into(), PlayStatus::Playing));
    }

    #[test]
    fn broken_tracks_are_skipped_once_unpaused() {
        let mut f = Fixture::new("aBc");
        f.send(Message::PlayRow(1));
        f.send(Message::PlayPause);
        f.settle();
        assert_eq!((f.current(), f.status()), ("B".into(), PlayStatus::Stopped));
        f.send(Message::PlayPause);
        assert_eq!((f.current(), f.status()), ("B".into(), PlayStatus::Playing));
        f.settle();
        assert_eq!((f.current(), f.status()), ("c".into(), PlayStatus::Playing));

        // Some just end instead.
        f.send(Message::PlayRow(1));
        f.send(Message::PlayPause);
        f.report(PlayerEventKind::EndOfTrack);
        assert_eq!((f.current(), f.status()), ("B".into(), PlayStatus::Stopped));

        let mut f = Fixture::new("A");
        f.send(Message::PlayRow(0));
        f.send(Message::PlayPause);
        f.settle();
        f.send(Message::PlayPause);
        f.settle();
        assert_eq!((f.current(), f.status()), ("A".into(), PlayStatus::Stopped));
    }

    #[test]
    fn previous_skips_unplayable_tracks() {
        for (names, start) in [("aBc", 2), ("aBCDe", 4)] {
            let mut f = Fixture::new(names);
            f.send(Message::PlayRow(start));
            f.send(Message::Previous);
            f.settle();
            assert_eq!((f.current(), f.status()), ("a".into(), PlayStatus::Playing));
        }

        // Nothing before the first track, so repeating leads on to the end.
        let mut f = Fixture::new("Abc");
        f.send(Message::CycleRepeat);
        f.send(Message::PlayRow(1));
        f.send(Message::Previous);
        f.settle();
        assert_eq!((f.current(), f.status()), ("c".into(), PlayStatus::Playing));
    }

    #[test]
    fn previous_returns_when_nothing_before_is_playable() {
        for repeat in 0..3 {
            let mut f = Fixture::new("ABc");
            for _ in 0..repeat {
                f.send(Message::CycleRepeat);
            }
            f.send(Message::PlayRow(2));
            for _ in 0..2 {
                f.send(Message::Previous);
                f.settle();
                assert_eq!((f.current(), f.status()), ("c".into(), PlayStatus::Playing));
            }
        }

        // Back to the very song, not to one that comes after the broken ones.
        let mut f = Fixture::new("Abcd");
        f.send(Message::PlayRow(0));
        f.send(Message::Open(Page::Queue));
        f.send(Message::PlayRow(3));
        f.send(Message::Previous);
        assert_eq!(f.current(), "A");
        f.settle();
        assert_eq!((f.current(), f.status()), ("d".into(), PlayStatus::Playing));
    }

    #[test]
    fn previous_skips_unplayable_tracks_while_shuffled() {
        let mut f = Fixture::new("abcd");
        f.send(Message::ToggleShuffle);
        f.send(Message::PlayRow(0));
        f.end_track();
        let broken = f.app.queue.current().unwrap().clone();
        f.end_track();
        let last = f.current();
        fs::write(&broken, "garbage").unwrap();
        f.send(Message::Previous);
        f.settle();
        assert_eq!((f.current(), f.status()), ("a".into(), PlayStatus::Playing));

        // Going forward again skips it too. With both broken, there is nothing to go back to.
        f.send(Message::Next);
        f.settle();
        assert_eq!(f.current(), last);
        fs::write(f.id("a"), "garbage").unwrap();
        f.send(Message::Previous);
        f.settle();
        assert_eq!((f.current(), f.status()), (last, PlayStatus::Playing));
    }

    #[test]
    fn previous_stops_when_nothing_is_playable() {
        for repeat in 0..3 {
            let mut f = Fixture::new("ABC");
            for _ in 0..repeat {
                f.send(Message::CycleRepeat);
            }
            f.send(Message::PlayRow(2));
            f.send(Message::Previous);
            f.settle();
            assert_eq!(f.status(), PlayStatus::Stopped);
        }
    }

    #[test]
    fn previous_gives_up_after_many_failures() {
        let mut f = Fixture::new("Ab");
        let mut tracks = vec![f.id("b")];
        tracks.extend(vec![f.id("A"); MAX_FAILURES]);
        tracks.push(f.id("b"));
        let last = tracks.len() - 1;
        f.app.queue.set(tracks, Some(last));
        _ = f.app.play_current();
        f.send(Message::Previous);
        f.settle();
        assert_eq!(f.app.queue.position(), Some(last));
        assert_eq!(f.status(), PlayStatus::Playing);
    }

    #[test]
    fn failures_after_going_back_and_playing_skip_forwards() {
        let mut f = Fixture::new("abCd");
        f.send(Message::PlayRow(3));
        f.send(Message::Previous);
        f.settle();
        assert_eq!(f.current(), "b");
        // It has played, but the rest of it is broken.
        f.tick(1);
        _ = f.app.track_failed();
        f.settle();
        assert_eq!(f.current(), "d");

        // At the end of a track, and after choosing another.
        f.send(Message::Previous);
        f.settle();
        f.end_track();
        f.settle();
        assert_eq!(f.current(), "d");
        f.send(Message::Previous);
        f.send(Message::PlayRow(2));
        f.settle();
        assert_eq!((f.current(), f.status()), ("d".into(), PlayStatus::Playing));
    }

    #[test]
    fn stops_when_nothing_is_playable() {
        for repeat in 0..3 {
            for shuffle in [false, true] {
                let mut f = Fixture::new("ABC");
                for _ in 0..repeat {
                    f.send(Message::CycleRepeat);
                }
                if shuffle {
                    f.send(Message::ToggleShuffle);
                }
                f.send(Message::PlayAll);
                f.settle();
                assert_eq!(f.status(), PlayStatus::Stopped);
            }
        }
    }

    /// What a running instance receives from one started with these flags.
    fn sent(flags: &Flags) -> dbus_activation::Message {
        let args = flags.args().into_iter().map(Into::into).collect();
        request(match flags.action() {
            Some(action) => dbus_activation::Details::ActivateAction {
                action: action.to_string(),
                args,
            },
            None => dbus_activation::Details::Activate,
        })
    }

    fn request(msg: dbus_activation::Details) -> dbus_activation::Message {
        dbus_activation::Message {
            activation_token: None,
            desktop_startup_id: None,
            msg,
        }
    }

    fn open(f: &mut Fixture, dir: &Path) {
        _ = f.app.dbus_activation(sent(&Flags::open(dir.to_owned())));
    }

    /// Delivers the result of the scan with this number.
    fn scanned(f: &mut Fixture, request: u64, dir: &Path) {
        f.send(Message::LibraryLoaded(request, library::scan(dir)));
    }

    #[test]
    fn opens_the_folder_another_instance_was_given() {
        let mut f = Fixture::new("ab");
        let other = Fixture::new("cd");
        f.send(Message::PlayRow(0));
        f.send(Message::Open(Page::Artist("x".into())));
        open(&mut f, other.dir.path());
        assert_eq!(f.app.state.music_dir, other.dir.path());
        assert_eq!(f.app.state.scan, ScanStatus::Scanning);
        assert!(f.app.state.library.is_empty());
        scanned(&mut f, 1, other.dir.path());
        assert_eq!((f.rows(), &f.app.state.page), ("cd".into(), &Page::Songs));

        // The music goes on, although it is not in the library any more.
        assert_eq!((f.current(), f.status()), ("a".into(), PlayStatus::Playing));
        f.send(Message::Open(Page::Queue));
        assert_eq!(f.rows(), "ab");
        assert!(f.app.state.rows.iter().all(|row| !row.available));
        f.end_track();
        assert_eq!((f.current(), f.status()), ("b".into(), PlayStatus::Playing));
    }

    #[test]
    fn only_the_latest_scan_counts() {
        let mut f = Fixture::new("ab");
        let old = f.dir.path().to_owned();
        let other = Fixture::new("cd");
        f.send(Message::Rescan);
        open(&mut f, other.dir.path());
        scanned(&mut f, 1, &old);
        assert_eq!(f.app.state.scan, ScanStatus::Scanning);
        assert_eq!(f.rows(), "");
        scanned(&mut f, 2, other.dir.path());
        assert_eq!(f.rows(), "cd");
        scanned(&mut f, 1, &old);
        assert_eq!(f.rows(), "cd");
    }

    #[test]
    fn opening_the_same_folder_scans_it_again() {
        let mut f = Fixture::new("ab");
        let dir = f.dir.path().to_owned();
        f.send(Message::Search("a".into()));
        open(&mut f, &dir.join(""));
        assert_eq!(f.app.state.scan, ScanStatus::Scanning);
        assert_eq!((f.rows(), f.app.scan_request), ("a".into(), 1));
        // That scan is good enough.
        open(&mut f, &dir);
        assert_eq!(f.app.scan_request, 1);
    }

    #[test]
    fn a_folder_that_cannot_be_opened_replaces_the_library() {
        let mut f = Fixture::new("ab");
        let old = f.dir.path().to_owned();
        let gone = old.join("gone");
        f.send(Message::PlayRow(0));
        open(&mut f, &gone);
        scanned(&mut f, 1, &gone);
        assert!(matches!(&f.app.state.scan, ScanStatus::Failed(why) if why.contains("gone")));
        assert!(f.app.state.library.is_empty() && f.app.state.rows.is_empty());
        assert_eq!((f.current(), f.status()), ("a".into(), PlayStatus::Playing));
        open(&mut f, &old);
        scanned(&mut f, 2, &old);
        assert_eq!(f.rows(), "ab");
    }

    #[test]
    fn requests_name_the_exact_folder() {
        for name in [
            b"/m\xff/100% #1 \xc3\xa9".as_slice(),
            b"/a/%41",
            b"/a/../b",
            b"/a\n",
        ] {
            let dir = PathBuf::from(OsString::from_vec(name.to_vec()));
            let message = sent(&Flags::open(dir.clone()));
            assert_eq!(folder_to_open(&message.msg), Some(dir));
        }
    }

    #[test]
    fn other_requests_change_nothing() {
        use dbus_activation::Details;
        let mut f = Fixture::new("ab");
        let action = |action: &str, args: &[&str]| Details::ActivateAction {
            action: action.into(),
            args: args.iter().map(ToString::to_string).collect(),
        };
        let without_folder = Flags {
            music_dir: "/default".into(),
            open: None,
        };
        for message in [
            sent(&without_folder),
            request(Details::Open { url: Vec::new() }),
            request(action("quit", &["/a"])),
            request(action(OPEN_FOLDER, &[])),
            request(action(OPEN_FOLDER, &[""])),
            request(action(OPEN_FOLDER, &["a"])),
            request(action(OPEN_FOLDER, &["%", "/a"])),
        ] {
            _ = f.app.dbus_activation(message);
            assert_eq!(f.app.state.music_dir, f.dir.path());
            assert_eq!((f.rows(), f.app.scan_request), ("ab".into(), 0));
        }
        // No such folder can exist.
        _ = f
            .app
            .dbus_activation(request(action(OPEN_FOLDER, &["/a%00"])));
        scanned(&mut f, 1, Path::new("/a\0"));
        assert!(matches!(f.app.state.scan, ScanStatus::Failed(_)));
    }

    /// Pretends to carry out the jobs that are due, and returns how many there were.
    fn covers_requested(f: &mut Fixture) -> usize {
        let jobs = f.app.cover_jobs();
        let count = jobs.len();
        for job in jobs {
            f.send(Message::CoversLoaded(job.nothing()));
        }
        count
    }

    #[test]
    fn covers_load_for_the_rows_in_view() {
        let mut f = Fixture::new("abcdef");
        assert_eq!(covers_requested(&mut f), 0);
        // Set directly, as `send` would start the jobs itself.
        f.app.in_view = 1..2;
        assert_eq!(covers_requested(&mut f), 1);
        assert_eq!(covers_requested(&mut f), 0, "known to have none");
        // More than the list has since a search.
        f.app.in_view = 4..100;
        f.app.state.rows.truncate(5);
        assert_eq!(covers_requested(&mut f), 1);
        f.app.state.rows.clear();
        assert_eq!(covers_requested(&mut f), 0);
        // Files may have changed after a scan.
        f.app.in_view = 0..0;
        f.send(Message::LibraryLoaded(0, library::scan(f.dir.path())));
        f.app.in_view = 1..2;
        assert_eq!(covers_requested(&mut f), 1);
        // Missing files have none to look for.
        f.app.state.rows[2].available = false;
        f.app.in_view = 2..3;
        assert_eq!(covers_requested(&mut f), 0);
    }

    #[test]
    fn queue_page_follows_the_play_order() {
        let mut f = Fixture::new("abcdef");
        f.send(Message::PlayRow(3));
        f.send(Message::Open(Page::Queue));
        f.send(Message::ToggleShuffle);
        assert_eq!(f.app.state.playback.queue_index, Some(0));
        assert!(f.rows().starts_with('d'));
        f.send(Message::PlayNext(f.id("a")));
        assert_eq!(&f.rows()[..2], "da");
        f.send(Message::RemoveFromQueue(0));
        assert_eq!((f.current(), f.status()), ("a".into(), PlayStatus::Playing));
        f.send(Message::PlayPause);
        f.send(Message::RemoveFromQueue(0));
        assert_eq!(f.status(), PlayStatus::Stopped);
        assert_eq!(f.current(), f.rows()[..1]);
        f.send(Message::ToggleShuffle);
        assert_eq!(f.rows(), "abcef");
        f.send(Message::ClearQueue);
        assert_eq!((f.current(), f.rows()), (String::new(), String::new()));
        // With an empty queue, play what the library has.
        f.send(Message::Open(Page::Albums));
        f.send(Message::PlayPause);
        assert_eq!((f.current(), f.status()), ("a".into(), PlayStatus::Playing));
    }

    #[test]
    fn lyrics_load_only_while_open() {
        let mut f = Fixture::new("abc");
        let found = |text: &str| {
            let line = lyrics::Line {
                text: text.into(),
                time: Some(Duration::from_secs(1)..Duration::from_secs(2)),
                words: Vec::new(),
            };
            let source = lyrics::Source::Local;
            let lines = vec![line];
            LyricsStatus::Ready(lyrics::Lyrics { source, lines })
        };
        let answer = |f: &mut Fixture, request, text| {
            let LyricsStatus::Ready(lyrics) = found(text) else {
                unreachable!()
            };
            f.send(Message::LyricsLoaded(request, Ok(Some(lyrics))));
        };
        f.send(Message::PlayRow(0));
        assert_eq!(f.app.lyrics_request, 0);
        f.send(Message::ToggleLyrics);
        assert_eq!(f.app.lyrics_request, 1);
        assert_eq!(f.app.state.lyrics.track, Some(f.id("a")));

        // Too late, another track is playing.
        f.send(Message::Next);
        assert_eq!(f.app.lyrics_request, 2);
        answer(&mut f, 1, "a");
        assert_eq!(f.app.state.lyrics.status, LyricsStatus::Loading);
        answer(&mut f, 2, "b");
        assert_eq!(f.app.state.lyrics.status, found("b"));
        assert_eq!(f.app.lyrics_cues.first(), Some(&Duration::from_secs(1)));

        // Known lyrics are kept while closed, but none are looked up.
        f.send(Message::ToggleLyrics);
        f.send(Message::ToggleLyrics);
        assert_eq!(f.app.lyrics_request, 2);
        f.send(Message::ToggleLyrics);
        f.send(Message::Next);
        assert_eq!(f.app.lyrics_request, 2);
        f.send(Message::ToggleLyrics);
        assert_eq!(f.app.lyrics_request, 3);
        assert!(f.app.lyrics_cues.is_empty());

        // Closing ends the search.
        f.send(Message::Open(Page::Songs));
        assert!(!f.app.state.lyrics.open && f.app.lyrics_search.is_none());
        answer(&mut f, 3, "c");
        assert_eq!(f.app.state.lyrics.status, LyricsStatus::Loading);
        f.send(Message::ToggleLyrics);
        assert_eq!(f.app.lyrics_request, 4);

        f.send(Message::LyricsLoaded(4, Err("offline".into())));
        f.send(Message::RetryLyrics);
        assert_eq!(f.app.lyrics_request, 5);
        f.send(Message::LyricsLoaded(5, Ok(None)));
        assert_eq!(f.app.state.lyrics.status, LyricsStatus::Missing);
        f.send(Message::SetLyricsOnline(false));
        assert_eq!(f.app.lyrics_request, 6);
        f.send(Message::ClearQueue);
        assert_eq!(f.app.state.lyrics.track, None);
        answer(&mut f, 6, "c");
        assert_eq!(f.app.state.lyrics.status, LyricsStatus::Loading);
    }

    #[test]
    fn scrolling_lyrics_stops_following() {
        let mut f = Fixture::new("ab");
        f.send(Message::PlayRow(0));
        f.send(Message::ToggleLyrics);
        assert!(f.app.state.lyrics.following);
        for resume in [
            Message::FollowLyrics,
            Message::SeekTo(Duration::from_secs(1)),
            Message::SeekCommit,
            Message::Next,
        ] {
            f.send(Message::SeekPreview(1.0));
            f.send(Message::LyricsScrolled);
            assert!(!f.app.state.lyrics.following);
            f.send(resume);
            assert!(f.app.state.lyrics.following);
        }
        _ = f.app.on_search();
        assert!(f.app.state.search_active && !f.app.state.lyrics.open);
    }

    #[test]
    fn stale_events_are_ignored() {
        let mut f = Fixture::new("ab");
        f.send(Message::PlayRow(0));
        let generation = f.player().generation();
        f.send(Message::PlayRow(1));
        f.send(Message::Previous);
        assert_eq!(f.current(), "a");
        let going_back = f.app.going_back;
        assert!(going_back.is_some());
        for kind in [
            PlayerEventKind::Position(Duration::from_secs(15)),
            PlayerEventKind::EndOfTrack,
        ] {
            f.send(Message::Player(PlayerEvent { generation, kind }));
            assert_eq!(f.current(), "a");
            assert_eq!(f.app.state.playback.position, Duration::ZERO);
            assert_eq!(f.app.going_back, going_back);
        }
    }

    #[test]
    fn only_the_latest_cover_counts() {
        let mut f = Fixture::new("ab");
        let art = |shade: u8| {
            let handle = widget::image::Handle::from_rgba(1, 1, vec![shade; 4]);
            Some(Art::new(handle))
        };
        let shown = |f: &Fixture| f.app.state.playback.art.as_ref().map(|art| art.cover.id());
        f.send(Message::PlayRow(0));
        let early = f.app.art_request;
        // The same track, but larger.
        f.send(Message::Rescaled(2.0));
        let (small, large) = (art(1), art(2));
        let expected = large.as_ref().map(|art| art.cover.id());
        f.send(Message::ArtLoaded(f.app.art_request, large));
        f.send(Message::ArtLoaded(early, small));
        assert_eq!(shown(&f), expected);
        let late = f.app.art_request;
        f.send(Message::ClearQueue);
        f.send(Message::ArtLoaded(late, art(3)));
        assert_eq!(shown(&f), None);
    }

    #[test]
    fn playlists_are_edited_and_kept() {
        let mut f = Fixture::new("abc");
        f.send(Message::NewPlaylistDialog(Vec::new()));
        f.send(Message::DialogText("  ".into()));
        f.send(Message::DialogConfirm);
        assert!(f.app.state.dialog.is_some(), "blank names are refused");
        f.send(Message::DialogText(" Mix ".into()));
        f.send(Message::DialogConfirm);
        let id = f.app.state.playlists[0].id;
        assert_eq!(f.app.state.page, Page::Playlist(id));
        assert_eq!(f.app.nav.text(f.app.nav.active()), Some("Mix"));

        for name in ["a", "b", "a", "gone"] {
            f.send(Message::AddToPlaylist(id, f.id(name)));
        }
        f.send(Message::MoveInPlaylist(id, 1, -1));
        assert_eq!(f.rows(), "baagone");
        assert!(!f.app.state.rows[3].available);
        f.send(Message::PlayRow(2));
        assert_eq!((f.current(), f.app.queue.len()), ("a".into(), 3));
        assert_eq!(f.app.queue.position(), Some(2));

        let again = Fixture::start(f.dir.path());
        assert_eq!(again.state.playlists, f.app.state.playlists);

        f.send(Message::DeletePlaylistDialog(id));
        f.send(Message::DialogConfirm);
        assert_eq!(f.app.state.page, Page::Songs);
        assert!(f.app.state.playlists.is_empty());
    }

    #[test]
    fn sidebar_ends_with_a_button_for_new_playlists() {
        let mut f = Fixture::new("a");
        // The entries below the pages, and whether there is a line above them.
        let below_pages = |f: &Fixture| -> Vec<(String, bool)> {
            let nav = &f.app.nav;
            nav.iter()
                .skip(4)
                .map(|id| {
                    let line = nav.divider_above(id).unwrap_or(false);
                    (nav.text(id).unwrap().to_owned(), line)
                })
                .collect()
        };
        let button = fl!("new-playlist");
        assert_eq!(below_pages(&f), [(button.clone(), true)]);

        for name in ["One", "Two"] {
            let id = f.app.nav.iter().last().unwrap();
            let active = f.app.nav.active();
            let _ = f.app.on_nav_select(id);
            assert_eq!(
                f.app.state.dialog,
                Some(Dialog::NewPlaylist(String::new(), Vec::new()))
            );
            assert_eq!(f.app.nav.active(), active, "the button is not a page");
            f.send(Message::DialogText(name.into()));
            f.send(Message::DialogConfirm);
            let _ = f.app.on_nav_select(id);
            assert_eq!(f.app.state.dialog, None, "the button from before is gone");
        }
        assert_eq!(
            below_pages(&f),
            [("One".into(), true), ("Two".into(), false), (button, false)]
        );
    }

    #[test]
    fn playlists_that_are_not_open_are_edited() {
        let mut f = Fixture::new("a");
        for name in ["Open", "Other"] {
            f.send(Message::NewPlaylistDialog(vec![f.id("a")]));
            f.send(Message::DialogText(name.into()));
            f.send(Message::DialogConfirm);
        }
        let ids: Vec<_> = f.app.state.playlists.iter().map(|p| p.id).collect();
        f.send(Message::Open(Page::Playlist(ids[0])));
        let names = |f: &Fixture| -> Vec<String> {
            let entries = f.app.nav.iter().skip(4);
            entries
                .filter(|entry| f.app.nav.data::<Page>(*entry).is_some())
                .map(|entry| f.app.nav.text(entry).unwrap().to_owned())
                .collect()
        };

        f.send(Message::RenamePlaylistDialog(ids[1]));
        f.send(Message::DialogText("Renamed".into()));
        f.send(Message::DialogConfirm);
        assert_eq!(names(&f), ["Open", "Renamed"]);

        f.send(Message::DeletePlaylistDialog(ids[1]));
        f.send(Message::DialogCancel);
        assert_eq!(names(&f), ["Open", "Renamed"]);

        f.send(Message::DeletePlaylistDialog(ids[1]));
        f.send(Message::DialogConfirm);
        assert_eq!(names(&f), ["Open"]);
        assert_eq!(f.app.state.page, Page::Playlist(ids[0]));
        assert_eq!(f.app.nav.text(f.app.nav.active()), Some("Open"));
    }

    #[test]
    fn export_dialog_keeps_its_options() {
        let mut f = Fixture::new("a");
        f.send(Message::NewPlaylistDialog(vec![f.id("a")]));
        f.send(Message::DialogText("Mix".into()));
        f.send(Message::DialogConfirm);
        let id = f.app.state.playlists[0].id;
        f.send(Message::ExportPlaylistDialog(id));
        let options = export::Options {
            format: export::Format::Wpl,
            relative: false,
        };
        f.send(Message::DialogExport(options));
        let dialog = Some(Dialog::ExportPlaylist(id, options));
        assert_eq!(f.app.state.dialog, dialog);
        f.send(Message::DialogCancel);
        // Too late, the dialog is gone.
        f.send(Message::DialogExport(options));
        assert_eq!(f.app.state.dialog, None);
    }

    #[test]
    fn imported_playlists_are_added() {
        let mut f = Fixture::new("a");
        let imported = import::Imported {
            name: "Mix".into(),
            tracks: vec![f.id("a").to_path_buf(), f.id("gone").to_path_buf()],
            found: 1,
            missing: 1,
            streams: 0,
        };
        let bad = ("b.pls".to_owned(), Err("broken".to_owned()));
        let good = ("a.pls".to_owned(), Ok(imported));
        f.send(Message::PlaylistsImported(Ok(vec![bad.clone()])));
        f.send(Message::PlaylistsImported(Ok(Vec::new())));
        f.send(Message::PlaylistsImported(Err("no portal".into())));
        assert!(f.app.state.playlists.is_empty());
        assert_eq!(f.app.state.page, Page::Songs);

        // The first one opens, and no other is replaced.
        f.send(Message::PlaylistsImported(Ok(vec![
            bad,
            good.clone(),
            good,
        ])));
        let names: Vec<_> = f.app.state.playlists.iter().map(|p| &p.name).collect();
        assert_eq!(names, ["Mix", "Mix (2)"]);
        assert_eq!(f.app.state.page, Page::Playlist(1));
        assert_eq!(f.rows(), "agone");
        let again = Fixture::start(f.dir.path());
        assert_eq!(again.state.playlists, f.app.state.playlists);
    }

    #[test]
    fn pages_reset_search_and_sorting() {
        let mut f = Fixture::new("abc");
        f.send(Message::Sort(SortKey::Title));
        assert_eq!(f.rows(), "cba");
        f.send(Message::ToggleSearch);
        f.send(Message::Search("B".into()));
        assert_eq!(f.rows(), "b");
        f.send(Message::Open(Page::Artist("x".into())));
        assert_eq!(f.app.state.sort, SortKey::Album);
        assert!(f.app.state.search.is_empty() && !f.app.state.search_active);
        assert_eq!(f.app.nav.text(f.app.nav.active()), Some("Artists"));
        f.send(Message::Sort(SortKey::Duration));
        f.send(Message::Open(Page::Songs));
        assert_eq!(f.rows(), "cba");
    }

    #[test]
    fn settings_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let start = || {
            let path = dir.path().to_owned();
            let file = cosmic_config::Config::with_custom_path(APP_ID, Config::VERSION, path);
            let flags = Flags {
                music_dir: dir.path().to_owned(),
                open: None,
            };
            App::new(Core::default(), flags, None, Some(file.unwrap())).0
        };
        let mut app = start();
        for message in [
            Message::SetVolume(0.2),
            Message::SetVolume(0.3),
            Message::ToggleShuffle,
            Message::CycleRepeat,
            Message::SetLyricsOnline(false),
            Message::Sort(SortKey::Title),
            Message::Sort(SortKey::Title),
        ] {
            _ = app.update(message);
        }
        // Superseded by the later changes.
        _ = app.update(Message::SaveSettings(1));
        assert_eq!(start().config, Config::default());
        _ = app.update(Message::SaveSettings(app.config_revision));
        let again = start();
        assert_eq!(again.config, app.config);
        assert_eq!(again.state.playback.volume, 0.3);
        assert!(again.state.playback.shuffle && again.state.sort_descending);
        assert_eq!(again.state.playback.repeat, RepeatMode::All);
        assert!(!again.state.lyrics.online);
    }

    #[test]
    fn up_next_follows_the_queue() {
        let up_next = |f: &Fixture| -> String {
            let rows = f.app.state.up_next.iter();
            rows.map(|row| row.track.display_title()).collect()
        };
        let position = |f: &Fixture, title: &str| {
            let mut rows = f.app.state.up_next.iter();
            let row = rows.find(|row| row.track.display_title() == title);
            row.unwrap().position
        };
        let mut f = Fixture::new("abcdefg");
        assert_eq!(up_next(&f), "");
        f.send(Message::PlayRow(1));
        assert_eq!(up_next(&f), "cdefg");
        // Neither the page nor a search has a say in it.
        f.send(Message::Open(Page::Queue));
        f.send(Message::Search("a".into()));
        assert_eq!(up_next(&f), "cdefg");

        f.send(Message::RemoveFromQueue(position(&f, "d")));
        assert_eq!((up_next(&f).as_str(), f.current().as_str()), ("cefg", "b"));
        f.send(Message::SkipTo(position(&f, "e")));
        assert_eq!((up_next(&f).as_str(), f.current().as_str()), ("fg", "e"));
        assert_eq!(f.status(), PlayStatus::Playing);

        // It goes on playing, and the button for shuffling shows what happened.
        f.send(Message::Reshuffle);
        assert_eq!((up_next(&f).as_str(), f.current().as_str()), ("gf", "e"));
        assert!(f.app.state.playback.shuffle && f.app.config.shuffle);
        f.send(Message::ToggleShuffle);
        assert_eq!((up_next(&f).as_str(), f.current().as_str()), ("fg", "e"));

        f.send(Message::Next);
        f.send(Message::Next);
        assert_eq!((up_next(&f).as_str(), f.current().as_str()), ("", "g"));
        f.send(Message::SkipTo(99));
        assert_eq!(f.current(), "g");
        f.send(Message::ClearQueue);
        assert_eq!(up_next(&f), "");
    }

    #[test]
    fn up_next_stays_open_only_beside_the_page() {
        for (width, stays) in [(1200.0, true), (400.0, false)] {
            let mut f = Fixture::new("ab");
            f.app.window_width = width;
            f.send(Message::ToggleUpNext);
            assert!(f.app.state.up_next_open);
            f.send(Message::Open(Page::Albums));
            assert_eq!(f.app.state.up_next_open, stays, "{width}");
            f.app.state.up_next_open = true;
            f.send(Message::ToggleLyrics);
            assert!(f.app.state.lyrics.open);
            assert_eq!(f.app.state.up_next_open, stays, "{width}");
            _ = f.app.on_escape();
            _ = f.app.on_escape();
            assert!(!f.app.state.up_next_open && !f.app.state.lyrics.open);
        }
    }

    #[test]
    fn shortcuts_leave_typing_alone() {
        let press = |key: Key, modifiers, status| {
            let event = Event::Keyboard(keyboard::Event::KeyPressed {
                key: key.clone(),
                modified_key: key,
                physical_key: keyboard::key::Physical::Unidentified(
                    keyboard::key::NativeCode::Unidentified,
                ),
                location: keyboard::Location::Standard,
                modifiers,
                text: None,
                repeat: false,
            });
            shortcut(event, status, window::Id::unique())
        };
        let space = || Key::Character(" ".into());
        let none = keyboard::Modifiers::empty();
        assert!(matches!(
            press(space(), none, event::Status::Ignored),
            Some(Message::PlayPause)
        ));
        assert!(press(space(), none, event::Status::Captured).is_none());
        let ctrl = keyboard::Modifiers::CTRL;
        assert!(matches!(
            press(Key::Named(Named::ArrowRight), ctrl, event::Status::Ignored),
            Some(Message::Next)
        ));
    }
}
