// SPDX-License-Identifier: GPL-3.0-only

//! Names of the symbolic icons, all of which exist in the Cosmic icon theme.

use crate::model::{Playback, RepeatMode};
use cosmic::widget::icon;

pub const ADD: &str = "list-add-symbolic";
pub const ADD_NEXT: &str = "go-jump-symbolic";
pub const ALBUM: &str = "media-optical-symbolic";
pub const ARTIST: &str = "system-users-symbolic";
pub const DELETE: &str = "edit-delete-symbolic";
pub const EXPORT: &str = "document-save-as-symbolic";
pub const MENU: &str = "open-menu-symbolic";
pub const MORE: &str = "view-more-symbolic";
pub const NEXT: &str = "media-skip-forward-symbolic";
pub const PAUSE: &str = "media-playback-pause-symbolic";
pub const PLAY: &str = "media-playback-start-symbolic";
pub const PLAYLIST: &str = "playlist-symbolic";
pub const PREVIOUS: &str = "media-skip-backward-symbolic";
pub const QUEUE: &str = "playlist-symbolic";
pub const REMOVE: &str = "window-close-symbolic";
pub const REMOVE_SELECTED: &str = "list-remove-symbolic";
pub const RENAME: &str = "edit-symbolic";
pub const RESCAN: &str = "view-refresh-symbolic";
pub const SEARCH: &str = "system-search-symbolic";
pub const SETTINGS: &str = "preferences-system-symbolic";
pub const SHUFFLE: &str = "media-playlist-shuffle-symbolic";
pub const TRACK: &str = "audio-x-generic-symbolic";

/// The Cosmic icon theme has no icon for repeating one track, so that one is our own.
pub fn repeat(mode: RepeatMode) -> icon::Handle {
    match mode {
        RepeatMode::Off | RepeatMode::All => {
            icon::from_name("media-playlist-repeat-symbolic").handle()
        }
        RepeatMode::One => icon::from_svg_bytes(include_bytes!(
            "../../resources/icons/repeat-one-symbolic.svg"
        ))
        .symbolic(true),
    }
}

/// The Cosmic icon theme has none for this either.
pub fn lyrics() -> icon::Handle {
    icon::from_svg_bytes(include_bytes!("../../resources/icons/lyrics-symbolic.svg")).symbolic(true)
}

pub fn volume(playback: &Playback) -> &'static str {
    if playback.muted || playback.volume <= 0.0 {
        "audio-volume-muted-symbolic"
    } else if playback.volume < 0.34 {
        "audio-volume-low-symbolic"
    } else if playback.volume < 0.67 {
        "audio-volume-medium-symbolic"
    } else {
        "audio-volume-high-symbolic"
    }
}
