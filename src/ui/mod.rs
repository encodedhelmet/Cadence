// SPDX-License-Identifier: GPL-3.0-only

//! Views. Each is a pure function of `State`.

use crate::fl;
use crate::message::Message;
use crate::model::State;
use cosmic::Element;
use cosmic::app::context_drawer::ContextDrawer;
use cosmic::widget;

/// The main content area.
pub fn content(_state: &State) -> Element<'_, Message> {
    widget::text::title1(fl!("app-title")).into()
}

/// The now-playing bar at the bottom of the window.
pub fn footer(_state: &State) -> Option<Element<'_, Message>> {
    None
}

pub fn header_start(_state: &State) -> Vec<Element<'_, Message>> {
    Vec::new()
}

pub fn header_end(_state: &State) -> Vec<Element<'_, Message>> {
    Vec::new()
}

pub fn dialog(_state: &State) -> Option<Element<'_, Message>> {
    None
}

pub fn context_drawer<'a>(
    _state: &'a State,
    about: &'a widget::about::About,
) -> ContextDrawer<'a, Message> {
    cosmic::app::context_drawer::about(
        about,
        |url| Message::LaunchUrl(url.to_string()),
        Message::ToggleContext(crate::model::ContextPage::About),
    )
}
