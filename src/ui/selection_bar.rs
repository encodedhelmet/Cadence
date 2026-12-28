// SPDX-License-Identifier: GPL-3.0-only

//! The bar below a list of tracks while some are selected: how many, and what to do with them.

use super::{ellipsized, icon_button, icons, menus};
use crate::fl;
use crate::message::Message;
use crate::model::{Page, State};
use cosmic::cosmic_theme::Layer;
use cosmic::iced::{Alignment, Length, Padding};
use cosmic::{Element, theme, widget};

/// `None` if nothing is selected.
pub fn view(state: &State) -> Option<Element<'_, Message>> {
    if state.selection.is_empty() {
        return None;
    }
    let spacing = theme::spacing();
    let count = fl!("selected-count", count = state.selection.len());
    // Missing files can only be removed.
    let playable = state.selected_rows().any(|row| row.available);
    let button = |icon, label, message| icon_button(icon, label, message).padding(8);
    let remove = matches!(state.page, Page::Queue | Page::Playlist(_)).then(|| {
        button(
            icons::REMOVE_SELECTED,
            fl!("remove-from-playlist"),
            Some(Message::RemoveSelected),
        )
    });
    let content = widget::row::with_capacity(6)
        .push(ellipsized(widget::text::body(count)).width(Length::Fill))
        .push(button(
            icons::ADD_NEXT,
            fl!("play-next"),
            playable.then_some(Message::PlaySelectedNext),
        ))
        .push(button(
            icons::QUEUE,
            fl!("add-to-queue"),
            playable.then_some(Message::EnqueueSelected),
        ))
        .push_maybe(playable.then(|| {
            menus::icon_menu(
                icons::ADD,
                fl!("add-to-playlist"),
                menus::playlists_for_selection(state),
                menus::WIDTH,
            )
        }))
        .push_maybe(remove)
        .push(button(
            icons::REMOVE,
            fl!("clear-selection"),
            Some(Message::ClearSelection),
        ))
        .spacing(spacing.space_xxs)
        .align_y(Alignment::Center);
    let bar = widget::layer_container(content)
        .layer(Layer::Primary)
        .padding([spacing.space_xxxs, spacing.space_xs])
        .width(Length::Fill);
    // As far from the bar below as the navigation bar is.
    let bar = widget::container(bar).padding(Padding::ZERO.bottom(8.0));
    Some(bar.into())
}
