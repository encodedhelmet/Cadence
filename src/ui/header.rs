// SPDX-License-Identifier: GPL-3.0-only

//! What goes in the window's header bar.

use super::{icon_button, icons, menus};
use crate::fl;
use crate::message::Message;
use crate::model::{SEARCH_INPUT, ScanStatus, State};
use cosmic::iced::{Alignment, Length};
use cosmic::{Element, theme, widget};

/// Width of the search field where there is room for it.
const SEARCH_WIDTH: f32 = 240.0;
/// The header's height is the same at every interface density, and so are its buttons.
pub const BUTTON_PADDING: u16 = 8;
/// Header width taken by the window buttons, the navigation toggle and the menu button.
const RESERVED: f32 = 200.0;
/// Below this header width, the search field replaces the rescan button.
const NARROW: f32 = 560.0;

pub fn start(state: &State) -> Vec<Element<'_, Message>> {
    vec![
        widget::responsive(|size| menus::header(state, size.width))
            .width(Length::Shrink)
            .height(Length::Shrink)
            .into(),
    ]
}

pub fn end(state: &State) -> Vec<Element<'_, Message>> {
    vec![
        widget::responsive(|size| actions(state, size.width))
            .width(Length::Shrink)
            .height(Length::Shrink)
            .into(),
    ]
}

fn actions(state: &State, width: f32) -> Element<'_, Message> {
    let narrow = width < NARROW;

    let search: Element<_> = if state.search_active {
        widget::search_input(fl!("search-placeholder"), state.search.as_str())
            .id(widget::Id::new(SEARCH_INPUT))
            .width(Length::Fixed((width - RESERVED).clamp(96.0, SEARCH_WIDTH)))
            .on_input(Message::Search)
            .on_clear(Message::ToggleSearch)
            .into()
    } else {
        icon_button(icons::SEARCH, fl!("search"), Some(Message::ToggleSearch))
            .padding(BUTTON_PADDING)
            .into()
    };

    let rescan = (!(narrow && state.search_active)).then(|| {
        let idle = state.scan != ScanStatus::Scanning;
        icon_button(
            icons::RESCAN,
            if idle { fl!("rescan") } else { fl!("scanning") },
            idle.then_some(Message::Rescan),
        )
        .padding(BUTTON_PADDING)
    });

    widget::row::with_capacity(2)
        .push(search)
        .push_maybe(rescan)
        .spacing(theme::spacing().space_xxs)
        .align_y(Alignment::Center)
        .into()
}
