// SPDX-License-Identifier: GPL-3.0-only

//! Starts the application, or passes a folder to the one that is already running.

mod app;
mod config;
mod covers;
mod export;
mod files;
mod i18n;
mod import;
mod library;
mod library_cache;
mod lyrics;
mod message;
mod metadata;
mod model;
mod player;
mod playlists;
mod queue;
mod ui;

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

    let flags = match argument {
        // Tracks are identified by absolute paths, and an instance that is already running may
        // have another working directory.
        Some(dir) => match std::path::absolute(&dir) {
            Ok(dir) => app::Flags::open(dir),
            Err(why) => {
                eprintln!("cadence: cannot open {}: {why}", dir.display());
                std::process::exit(1);
            }
        },
        None => {
            let dir = library::default_dir();
            app::Flags {
                music_dir: std::path::absolute(&dir).unwrap_or(dir),
                open: None,
            }
        }
    };

    let settings = cosmic::app::Settings::default().size_limits(
        cosmic::iced::Limits::NONE
            .min_width(360.0)
            .min_height(320.0),
    );
    cosmic::app::run_single_instance::<app::App>(settings, flags)
}
