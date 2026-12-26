// SPDX-License-Identifier: GPL-3.0-only

mod app;
mod config;
mod covers;
mod export;
mod i18n;
mod import;
mod library;
// Until `load` finds any, nothing makes a `Source`.
#[allow(dead_code)]
mod lyrics;
mod message;
mod metadata;
mod model;
mod player;
mod playlists;
mod queue;
mod ui;

use std::path::PathBuf;

const USAGE: &str = "Usage: cadence [DIR]

Plays the music in DIR, or in your music folder.";

fn main() -> cosmic::iced::Result {
    let argument = std::env::args_os().nth(1);
    match argument.as_ref().and_then(|a| a.to_str()) {
        Some("-h" | "--help") => {
            println!("{USAGE}");
            return Ok(());
        }
        Some("-V" | "--version") => {
            println!("cadence {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        _ => (),
    }

    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    i18n::init(&i18n_embed::DesktopLanguageRequester::requested_languages());

    let dir = argument.map_or_else(library::default_dir, PathBuf::from);
    // Tracks are identified by absolute paths.
    let music_dir = std::path::absolute(&dir).unwrap_or(dir);

    let settings = cosmic::app::Settings::default().size_limits(
        cosmic::iced::Limits::NONE
            .min_width(360.0)
            .min_height(320.0),
    );
    cosmic::app::run_single_instance::<app::App>(settings, app::Flags { music_dir })
}
