// SPDX-License-Identifier: GPL-3.0-only

//! What an instance that is started passes to the one already running.

use crate::export::percent_encode;
use crate::import::parse::percent_decode;
use cosmic::app::CosmicFlags;
use cosmic::dbus_activation;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

/// What one instance asks of another over D-Bus. Its argument is a percent-encoded path.
pub(super) const OPEN_FOLDER: &str = "open-folder";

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
            open: Some(percent_encode(&dir)),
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
pub(super) fn folder_to_open(request: &dbus_activation::Details) -> Option<PathBuf> {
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
