// SPDX-License-Identifier: GPL-3.0-only

//! The application: its state, and what each message does to it.

mod backup;
mod browsing;
mod covers;
mod instance;
mod lyrics;
mod nav;
mod playback;
mod playlists;
mod selection;
mod settings;
#[cfg(test)]
mod tests;
mod volume;

pub use instance::Flags;

use instance::folder_to_open;
use nav::NewPlaylistButton;

use crate::config::Config;
use crate::export;
use crate::library::{self, Index};
use crate::library_cache::Cache;
use crate::message::Message;
use crate::model::{
    DIALOG_INPUT, Dialog, Page, PlayStatus, RepeatMode, SEARCH_INPUT, State, VolumeWarning,
};
use crate::player::Player;
use crate::playlists::Store;
use crate::queue::Queue;
use crate::{fl, ui};
use cosmic::app::{Core, Task};
use cosmic::cosmic_config::{self, CosmicConfigEntry};
use cosmic::dbus_activation;
use cosmic::iced::keyboard::{self, Key, Modifiers, key::Named};
use cosmic::iced::{Event, Subscription, event, mouse, task, window};
use cosmic::widget::{self, ContextDrawer, Toast, Toasts, about::About, nav_bar};
use cosmic::{Application, ApplicationExt, Element};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const APP_ID: &str = "com.github.encodedhelmet.Cadence";
const APP_ICON: &[u8] = include_bytes!("../../resources/icons/hicolor/scalable/apps/icon.svg");

pub struct App {
    core: Core,
    about: About,
    nav: nav_bar::Model,
    toasts: Toasts<Message>,
    state: State,

    index: Index,
    /// Counts scans of the music folder.
    scan_request: u64,
    /// The user's music folder and what is known about it. Other folders are not cached.
    library_cache: Option<(PathBuf, Cache)>,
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
    /// The modifier keys that are held now, whatever `State::modifiers` says.
    modifiers: Modifiers,
    /// Whether the left mouse button is down.
    button_held: bool,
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
        app.library_cache = dirs::cache_dir().map(|dir| {
            let cache = Cache::new(dir.join(APP_ID).join("library.json"));
            (library::default_dir(), cache)
        });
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
        let start = Task::batch([load, player, app.scan(false), app.update_title()]);
        (app, start)
    }

    fn nav_model(&self) -> Option<&nav_bar::Model> {
        Some(&self.nav)
    }

    fn nav_bar(&self) -> Element<'_, cosmic::Action<Message>> {
        ui::sidebar(&self.nav, self.core.main_window_id())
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
        Some(ui::footer(&self.state))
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
        } else if !self.state.selection.is_empty() {
            self.state.selection.clear();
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
            event::listen_with(held),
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

impl App {
    fn handle(&mut self, message: Message) -> Task<Message> {
        match message {
            // Playback
            Message::PlayRow(index) => {
                self.state.selection.set_anchor(index);
                return self.play_row(index);
            }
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
            Message::SetVolume(volume) => return self.move_volume(volume),
            Message::SetVolumeWarning(on) => {
                self.state.volume_warning.on = on;
                return self.settings_changed();
            }
            Message::SetVolumeLimit(limit) => {
                self.state.volume_warning.limit =
                    limit.clamp(VolumeWarning::MIN, VolumeWarning::MAX);
                return self.settings_changed();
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
            Message::PlayNext(id) => return self.add_to_queue(vec![id], Queue::play_next),
            Message::Enqueue(id) => return self.add_to_queue(vec![id], Queue::enqueue),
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
            Message::RemoveFromQueue(index) => return self.remove_from_queue(&[index]),
            Message::ClearQueue => {
                self.queue.clear();
                self.stop();
                return self.show_current();
            }

            // Browsing
            Message::Open(page) => self.open(page),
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
                self.state.rows_changed();
                self.refresh();
            }
            Message::Sort(key) => return self.sort(key),
            Message::Rescan => return self.rescan(true),
            Message::OpenFolder(dir) => return self.open_folder(dir),
            Message::Scrolled(rows) => self.in_view = rows,
            Message::ScrollTracks(pixels) => return self.scroll_tracks(pixels),
            Message::UpNextScrolled(rows) => self.up_next_in_view = rows,

            // Selecting
            Message::SelectRow(index) => self.select_row(index),
            Message::SelectTo(index, keep) => self.select_to(index, keep),
            Message::SelectAll => self.select_all(),
            Message::ClearSelection => self.state.selection.clear(),
            Message::PlaySelectedNext => {
                return self.add_to_queue(self.selected_tracks(), Queue::play_next);
            }
            Message::EnqueueSelected => {
                return self.add_to_queue(self.selected_tracks(), Queue::enqueue);
            }
            Message::AddSelectedToPlaylist(id) => {
                return self.add_to_playlist(id, &self.selected_tracks());
            }
            Message::NewPlaylistFromSelected => return self.new_playlist_from_selected(),
            Message::RemoveSelected => return self.remove_selected(),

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
                if let Some(playlist) = self.state.playlist(id) {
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
                return self.add_to_playlist(id, &[track]);
            }
            Message::RemoveFromPlaylist(id, position) => {
                return self.edit_playlists(|all| crate::playlists::remove(all, id, &[position]));
            }
            Message::MoveInPlaylist(id, position, offset) => {
                return self
                    .edit_playlists(|all| crate::playlists::shift(all, id, position, offset));
            }
            Message::MoveTracks(id, positions, gap) => {
                return self.move_tracks(id, &positions, gap);
            }
            Message::ShiftPlaylist(id, offset) => {
                return self
                    .edit_playlists(|all| crate::playlists::shift_playlist(all, id, offset));
            }
            Message::SidebarReordered(event) => {
                if let Some((id, gap)) = self.dropped_playlist(event) {
                    return self.edit_playlists(|all| crate::playlists::move_to(all, id, gap));
                }
            }
            Message::PlaylistExported(name, result) => return self.playlist_exported(name, result),
            Message::ImportPlaylists => return self.import_playlists(),
            Message::PlaylistsImported(result) => return self.playlists_imported(result),

            // Backups
            Message::ExportBackupDialog if self.state.can_export_backup() => {
                self.state.dialog = Some(Dialog::ExportBackup(false));
            }
            Message::ImportBackupDialog if !self.state.backup_running => {
                self.state.dialog = Some(Dialog::ImportBackup);
            }
            Message::ExportBackupDialog | Message::ImportBackupDialog => (),
            Message::DialogBackupMusic(include) => {
                if let Some(Dialog::ExportBackup(include_music)) = &mut self.state.dialog {
                    *include_music = include;
                }
            }
            Message::BackupExported(result) => return self.backup_exported(result),
            Message::BackupImported(result) => return self.backup_imported(result),

            // Window
            Message::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers;
                // Letting go of the key just before the button must not turn the click into
                // another.
                if !self.button_held {
                    self.state.modifiers = modifiers;
                }
            }
            Message::ButtonHeld(held) => {
                self.button_held = held;
                self.state.modifiers = self.modifiers;
            }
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
            Message::ConfigChanged(config) => self.config_changed(config),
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
            library_cache: None,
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
            modifiers: Modifiers::empty(),
            button_held: false,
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
        physical_key,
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
    let ctrl = modifiers == Modifiers::CTRL;
    match key.as_ref() {
        Key::Character(" ") if modifiers.is_empty() => Some(Message::PlayPause),
        Key::Named(Named::ArrowRight) if ctrl => Some(Message::Next),
        Key::Named(Named::ArrowLeft) if ctrl => Some(Message::Previous),
        _ if ctrl && matches!(key.to_latin(physical_key), Some('a' | 'A')) => {
            Some(Message::SelectAll)
        }
        _ => None,
    }
}

/// What a click on a row depends on.
fn held(event: Event, _status: event::Status, _window: window::Id) -> Option<Message> {
    match event {
        Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
            Some(Message::ModifiersChanged(modifiers))
        }
        // Nothing tells when they are released after this.
        Event::Window(window::Event::Unfocused) => {
            Some(Message::ModifiersChanged(Modifiers::empty()))
        }
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
            Some(Message::ButtonHeld(true))
        }
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
            Some(Message::ButtonHeld(false))
        }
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

impl App {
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
