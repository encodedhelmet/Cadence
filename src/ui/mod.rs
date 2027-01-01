// SPDX-License-Identifier: GPL-3.0-only

//! Views. Each is a pure function of `State`.

mod artwork;
mod browse;
mod details;
mod dialogs;
mod follow;
mod format;
mod header;
pub mod icons;
mod lyric_row;
mod lyric_sheet;
mod lyric_timing;
mod lyrics;
mod menus;
mod motion;
mod now_playing;
mod placeholder;
mod reorder;
mod seek_steps;
mod selection_bar;
mod settings;
mod sidebar;
mod tracks;
mod up_next;
mod virtual_list;

use crate::message::Message;
use crate::model::{ContextPage, Page, State, Track};
use cosmic::iced::core::text::{Ellipsize, EllipsizeHeightLimit, Wrapping};
use cosmic::iced::{Background, Color, Length, Padding, Size};
use cosmic::widget::{self, ContextDrawer, Text};
use cosmic::{Element, Renderer, Theme, theme};

/// The size of the largest cover of the current track.
pub const LARGEST_COVER: f32 = up_next::WIDTH;

/// Below this width of the content area, the list of what is up next takes the place of the page.
pub const SPLIT_WIDTH: f32 = 640.0;

pub use dialogs::view as dialog;
pub use header::{end as header_end, start as header_start};
pub use lyric_timing::cues as lyrics_cues;
pub use now_playing::view as footer;
pub use sidebar::view as sidebar;

/// The main content area.
pub fn content(state: &State) -> Element<'_, Message> {
    if !state.up_next_open {
        return page(state);
    }
    widget::responsive(|size| {
        if size.width < SPLIT_WIDTH {
            return up_next::view(state, size);
        }
        widget::row::with_capacity(2)
            .push(widget::container(page(state)).width(Length::Fill))
            .push(up_next::view(state, Size::new(up_next::WIDTH, size.height)))
            .spacing(theme::spacing().space_xxs)
            .into()
    })
    .into()
}

fn page(state: &State) -> Element<'_, Message> {
    match state.page {
        _ if state.lyrics.open => lyrics::view(state),
        Page::Albums => browse::albums(state),
        Page::Artists => browse::artists(state),
        _ => tracks::view(state),
    }
}

pub fn context_drawer<'a>(
    state: &'a State,
    about: &'a widget::about::About,
) -> ContextDrawer<'a, Message> {
    let close = Message::ToggleContext(state.context_page.clone());
    match &state.context_page {
        ContextPage::About => widget::context_drawer(
            widget::about(about, |url| Message::LaunchUrl(url.to_string())),
            close,
        ),
        ContextPage::TrackDetails(id) => {
            widget::context_drawer(details::view(state, id.as_ref()), close)
                .title(crate::fl!("track-details"))
        }
        ContextPage::Settings => {
            widget::context_drawer(settings::view(state), close).title(crate::fl!("settings"))
        }
    }
}

/// Keep text on one line and mark where it is cut off.
fn ellipsized(text: Text<'_, Theme, Renderer>) -> Text<'_, Theme, Renderer> {
    text.wrapping(Wrapping::None)
        .ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)))
}

/// An icon button whose label is shown as a tooltip and read by screen readers.
fn icon_button<'a>(
    icon: &'static str,
    label: String,
    message: Option<Message>,
) -> widget::IconButton<'a, Message> {
    widget::button::icon(widget::icon::from_name(icon))
        .name(label.clone())
        .tooltip(label)
        .on_press_maybe(message)
}

fn with_tooltip<'a>(
    content: impl Into<Element<'a, Message>>,
    label: String,
) -> Element<'a, Message> {
    let position = widget::tooltip::Position::Top;
    widget::tooltip(content, widget::text::body(label), position).into()
}

/// The artist and album, as far as they are known.
fn subtitle(track: &Track) -> String {
    format::join([&track.artist, &track.album].map(|text| text.clone().unwrap_or_default()))
}

/// The style of a list row that can be pressed.
fn row_class() -> theme::Button {
    theme::Button::ListItem(theme::active().cosmic().corner_radii.radius_s)
}

/// The same for a selected row, whose color sets it apart from the current track.
fn selected_row_class() -> theme::Button {
    let style = |theme: &Theme, focused: bool, strength: f32| {
        let cosmic = theme.cosmic();
        let accent = Color::from(cosmic.accent.base);
        let mut style = widget::button::Style::new();
        // Weak enough for the text of every kind of row to be readable on it.
        style.background = Some(Background::Color(accent.scale_alpha(strength)));
        style.border_radius = cosmic.corner_radii.radius_s.into();
        if focused {
            // As libcosmic does for its own styles.
            style.outline_width = 1.0;
            style.outline_color = accent;
            style.border_width = 2.0;
        }
        style
    };
    theme::Button::Custom {
        active: Box::new(move |focused, theme| style(theme, focused, 0.25)),
        disabled: Box::new(move |theme| style(theme, false, 0.25)),
        hovered: Box::new(move |focused, theme| style(theme, focused, 0.35)),
        pressed: Box::new(move |focused, theme| style(theme, focused, 0.45)),
    }
}

/// Space around a page. The window already has a margin of its own.
fn page_padding() -> Padding {
    let spacing = theme::spacing();
    Padding::ZERO.top(spacing.space_xxs).left(spacing.space_xxs)
}

/// Keeps rows clear of the scrollbar, which is drawn above the content.
fn scroll_gutter() -> Padding {
    Padding::ZERO.right(20.0)
}
