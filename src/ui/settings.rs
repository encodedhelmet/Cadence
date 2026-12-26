// SPDX-License-Identifier: GPL-3.0-only

//! The settings in the context drawer.

use crate::fl;
use crate::message::Message;
use crate::model::State;
use cosmic::{Element, widget};

pub fn view(state: &State) -> Element<'_, Message> {
    widget::settings::section()
        .title(fl!("lyrics"))
        .add(
            widget::settings::item::builder(fl!("lyrics-online"))
                .description(fl!("lyrics-online-description"))
                .toggler(state.lyrics.online, Message::SetLyricsOnline),
        )
        .into()
}
