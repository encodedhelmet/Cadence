// SPDX-License-Identifier: GPL-3.0-only

//! Cover art, and the tile that stands in for it.

use crate::message::Message;
use cosmic::iced::{ContentFit, Length};
use cosmic::widget::image;
use cosmic::{Element, theme, widget};

/// Size of the tile in a two-line list row: a body line and a caption line.
pub const ROW_SIZE: f32 = crate::covers::SIZE;
/// Size of the tile in a list row of a single line.
pub const SMALL_ROW_SIZE: f32 = 32.0;

/// The cover, or this symbolic icon if there is none.
pub fn cover<'a>(
    art: Option<&image::Handle>,
    icon: &'static str,
    size: f32,
) -> Element<'a, Message> {
    match art {
        Some(handle) => widget::image(handle.clone())
            .width(size)
            .height(size)
            .content_fit(ContentFit::Cover)
            .border_radius(theme::active().cosmic().corner_radii.radius_s)
            .into(),
        None => fallback(icon, size),
    }
}

/// A symbolic icon on a tile that contrasts with the surface below it.
pub fn fallback<'a>(icon: &'static str, size: f32) -> Element<'a, Message> {
    widget::container(widget::icon::from_name(icon).size(if size < 48.0 { 16 } else { 24 }))
        .center(Length::Fixed(size))
        .class(theme::Container::custom(|theme| {
            let cosmic = theme.cosmic();
            let component = &theme.current_container().component;
            widget::container::Style {
                icon_color: Some(component.on.into()),
                background: Some(cosmic::iced::Background::Color(component.base.into())),
                border: cosmic::iced::Border {
                    radius: cosmic.corner_radii.radius_s.into(),
                    ..Default::default()
                },
                ..Default::default()
            }
        }))
        .into()
}
