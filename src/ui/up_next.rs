// SPDX-License-Identifier: GPL-3.0-only

//! What the queue plays next: a panel beside the page, or in place of it in a narrow window.

use super::virtual_list::VirtualList;
use super::{artwork, ellipsized, format, icon_button, icons, placeholder, row_class};
use crate::covers::BANNER_RATIO;
use crate::fl;
use crate::message::Message;
use crate::model::{PlayStatus, RepeatMode, State, Track};
use cosmic::cosmic_theme::Layer;
use cosmic::iced::widget::text::Style as TextStyle;
use cosmic::iced::widget::{stack, svg};
use cosmic::iced::{Alignment, Color, ContentFit, Length, Padding, Size};
use cosmic::{Element, Theme, theme, widget};
use std::rc::Rc;
use std::time::Duration;

pub const WIDTH: f32 = 320.0;
/// The cover of the current track goes across the top, unless the panel is lower than this, as the
/// list matters more, or wider than that, as the cover would be too large.
const SHORT: f32 = 440.0;
const WIDE: f32 = 440.0;
const COVER: f32 = 40.0;
const ROW_HEIGHT: f32 = 56.0;
/// Room for the button that removes a row, which lies on top of it.
const REMOVE_WIDTH: f32 = 28.0;

pub fn view(state: &State, size: Size) -> Element<'_, Message> {
    let spacing = theme::spacing();
    let banner = state
        .playback
        .current
        .as_deref()
        .filter(|_| size.height >= SHORT && size.width <= WIDE)
        .map(|track| banner(state, track, size.width));
    let list: Element<_> = if state.up_next.is_empty() {
        empty(state)
    } else {
        let list = VirtualList::new(state.up_next.len(), ROW_HEIGHT, |index| row(state, index))
            .on_scroll(Message::UpNextScrolled);
        // Clear of the scrollbar on the right, and as far from the edge on the left.
        widget::scrollable(widget::container(list).padding([0, 12]))
            .id(widget::Id::new("up-next"))
            .height(Length::Fill)
            .into()
    };
    let content = widget::column::with_capacity(3)
        .push_maybe(banner)
        .push(widget::container(heading(state)).padding(Padding {
            top: spacing.space_s.into(),
            right: 12.0,
            bottom: spacing.space_xxs.into(),
            left: 20.0,
        }))
        .push(list);
    let panel = widget::layer_container(content)
        .layer(Layer::Primary)
        .width(Length::Fixed(size.width))
        .height(Length::Fill);
    // As far from the bar below as the navigation bar is.
    widget::container(panel)
        .padding(Padding::ZERO.bottom(8.0))
        .into()
}

/// The current track on its cover, which fades into the panel.
fn banner<'a>(state: &'a State, track: &'a Track, width: f32) -> Element<'a, Message> {
    let height = width / BANNER_RATIO;
    let [top_left, top_right, ..] = theme::active().cosmic().corner_radii.radius_s;
    let art: Element<_> = match &state.playback.art {
        Some(art) => widget::image(art.banner.clone())
            .width(width)
            .height(height)
            .content_fit(ContentFit::Fill)
            .border_radius([top_left, top_right, 0.0, 0.0])
            .into(),
        None => widget::container(widget::icon::from_name(icons::TRACK).size(64))
            .center_x(width)
            .center_y(height * 0.7)
            .into(),
    };
    let label = if state.playback.status == PlayStatus::Playing {
        fl!("now-playing")
    } else {
        fl!("up-next-current")
    };
    let subtitle = subtitle(track);
    let text = widget::column::with_capacity(3)
        .push(widget::text::caption_heading(label).class(theme::Text::Accent))
        .push(ellipsized(widget::text::title4(track.display_title())))
        .push_maybe((!subtitle.is_empty()).then(|| ellipsized(widget::text::caption(subtitle))));
    let text = widget::container(text)
        .padding([0, 20])
        .align_y(Alignment::End)
        .width(width)
        .height(height);
    stack![art, text].into()
}

/// Title, summary and actions, which stay in place above the list.
fn heading(state: &State) -> Element<'_, Message> {
    let rows = &state.up_next;
    let length: Duration = rows.iter().filter_map(|row| row.track.duration).sum();
    let summary = if rows.is_empty() {
        String::new()
    } else if state.playback.repeat == RepeatMode::One && state.playback.current.is_some() {
        fl!("up-next-after-repeat")
    } else if length.is_zero() {
        format::track_count(rows.len())
    } else {
        format::join([format::track_count(rows.len()), format::total(length)])
    };
    let text = widget::column::with_capacity(2)
        .push(ellipsized(widget::text::heading(fl!("up-next"))))
        .push_maybe(
            (!summary.is_empty())
                .then(|| ellipsized(widget::text::caption(summary)).class(muted_text())),
        )
        .width(Length::Fill);
    let reshuffle = (rows.len() > 1).then(|| {
        widget::button::text(fl!("reshuffle"))
            .leading_icon(widget::icon::from_name(icons::SHUFFLE))
            .on_press(Message::Reshuffle)
    });
    widget::row::with_capacity(3)
        .push(text)
        .push_maybe(reshuffle)
        .push(
            icon_button(
                icons::REMOVE,
                fl!("up-next-close"),
                Some(Message::ToggleUpNext),
            )
            .padding(8),
        )
        .align_y(Alignment::Center)
        .into()
}

fn empty(state: &State) -> Element<'_, Message> {
    let body = match state.playback.repeat {
        _ if state.playback.current.is_none() => fl!("empty-queue-body"),
        RepeatMode::Off => fl!("up-next-last"),
        RepeatMode::All => fl!("up-next-repeat-all"),
        RepeatMode::One => fl!("up-next-repeat-one"),
    };
    let icon = widget::icon::from_name(icons::QUEUE).size(48).into();
    placeholder::view(icon, fl!("up-next-empty"), body, None)
}

fn row(state: &State, index: usize) -> Element<'_, Message> {
    let spacing = theme::spacing();
    let entry = &state.up_next[index];
    let track = &entry.track;
    let subtitle = subtitle(track);
    let text = widget::column::with_capacity(2)
        .push(ellipsized(widget::text::body(track.display_title())))
        .push_maybe(
            (!subtitle.is_empty())
                .then(|| ellipsized(widget::text::caption(subtitle)).class(muted_text())),
        )
        .width(Length::Fill);
    let length = track.duration.map(format::clock).unwrap_or_default();
    let content = widget::row::with_capacity(4)
        .push(artwork::cover(
            state.covers.get(&track.id),
            icons::TRACK,
            COVER,
        ))
        .push(text)
        .push(widget::text::caption(length).class(muted_text()))
        .push(widget::space::horizontal().width(REMOVE_WIDTH - f32::from(spacing.space_xxs)))
        .spacing(spacing.space_xs)
        .align_y(Alignment::Center)
        .height(Length::Fill);
    let skip = widget::button::custom(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding([0, 8])
        .class(row_class())
        .on_press_maybe(entry.available.then_some(Message::SkipTo(entry.position)));
    // On top of the row's button rather than in it, as a press would reach both.
    let icon = widget::icon::from_name(icons::REMOVE)
        .size(12)
        .icon()
        .class(theme::Svg::Custom(Rc::new(|theme| svg::Style {
            color: Some(muted(theme)),
        })));
    let label = fl!("remove-from-queue");
    let remove = widget::button::custom(icon)
        .name(label.clone())
        .padding(8)
        .class(theme::Button::Icon)
        .on_press(Message::RemoveFromQueue(entry.position));
    let remove = widget::container(widget::tooltip(
        remove,
        widget::text::body(label),
        widget::tooltip::Position::Top,
    ))
    .padding([0, 4])
    .align_x(Alignment::End)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .height(Length::Fill);
    stack![skip, remove].into()
}

fn subtitle(track: &Track) -> String {
    format::join([
        track.artist.clone().unwrap_or_default(),
        track.album.clone().unwrap_or_default(),
    ])
}

/// For what matters less than the titles.
fn muted_text() -> theme::Text {
    theme::Text::Custom(|theme: &Theme| TextStyle {
        color: Some(muted(theme)),
        ..Default::default()
    })
}

fn muted(theme: &Theme) -> Color {
    Color {
        a: 0.7,
        ..theme.current_container().on.into()
    }
}
