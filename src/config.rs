// SPDX-License-Identifier: GPL-3.0-only

//! The settings, which cosmic-config keeps.

use crate::model::{RepeatMode, SortKey};
use cosmic::cosmic_config::{self, CosmicConfigEntry, cosmic_config_derive::CosmicConfigEntry};

/// Settings kept between runs.
#[derive(Debug, Clone, CosmicConfigEntry, PartialEq)]
#[version = 1]
pub struct Config {
    pub volume: f64,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub sort: SortKey,
    pub sort_descending: bool,
    /// Whether to look for lyrics online too.
    pub lyrics_online: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            volume: 0.8,
            shuffle: false,
            repeat: RepeatMode::default(),
            sort: SortKey::default(),
            sort_descending: false,
            lyrics_online: true,
        }
    }
}
