// SPDX-License-Identifier: GPL-3.0-only

//! Audio output through GStreamer.

use std::time::Duration;

#[derive(Debug, Clone)]
pub enum PlayerEvent {
    EndOfTrack,
    Duration(Duration),
    Error(String),
}
