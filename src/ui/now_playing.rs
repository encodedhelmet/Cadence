// SPDX-License-Identifier: GPL-3.0-only

//! The bar at the bottom of the window.

use super::seek_steps::SeekSteps;
use super::{artwork, ellipsized, format, icon_button, icons};
use crate::fl;
use crate::message::Message;
use crate::model::{ContextPage, PlayStatus, RepeatMode, State};
use cosmic::cosmic_theme::Layer;
use cosmic::iced::widget::svg;
use cosmic::iced::{Alignment, Length};
use cosmic::{Element, theme, widget};
use std::rc::Rc;
use std::time::Duration;

/// From this width the bar is a single row with a volume slider.
const WIDE: f32 = 860.0;
/// Below this width the buttons stay small at any interface density, or the slider would vanish.
const NARROW: f32 = 480.0;
const VOLUME_WIDTH: f32 = 96.0;
const TIME_WIDTH: f32 = 44.0;

pub fn view(state: &State, up_next_open: bool) -> Element<'_, Message> {
    let spacing = theme::spacing();
    let bar = widget::responsive(move |size| {
        if size.width >= WIDE {
            wide(state, up_next_open)
        } else {
            compact(state, up_next_open, size.width < NARROW)
        }
    })
    .height(Length::Shrink);
    widget::layer_container(bar)
        .layer(Layer::Primary)
        .padding([spacing.space_xxs, spacing.space_xs])
        .width(Length::Fill)
        .into()
}

/// Track on the left, transport in the middle, modes and volume on the right.
fn wide(state: &State, up_next_open: bool) -> Element<'_, Message> {
    let spacing = theme::spacing();
    let transport = widget::column::with_capacity(2)
        .push(transport(state, false))
        .push(seek(state))
        .align_x(Alignment::Center)
        .width(Length::FillPortion(1));
    let options = widget::row::with_capacity(5)
        .push(widget::space::horizontal())
        .push(panels(state, up_next_open, false))
        .push(modes(state, false))
        .push(volume_slider(state))
        .spacing(spacing.space_xxs)
        .align_y(Alignment::Center)
        .width(Length::FillPortion(1));
    widget::row::with_capacity(3)
        .push(widget::container(track(state, 56.0)).width(Length::FillPortion(1)))
        .push(transport)
        .push(options)
        .spacing(spacing.space_s)
        .align_y(Alignment::Center)
        .into()
}

/// Two rows: track and transport, then the slider and the modes.
fn compact(state: &State, up_next_open: bool, narrow: bool) -> Element<'_, Message> {
    let spacing = theme::spacing();
    let top = widget::row::with_capacity(3)
        .push(widget::container(track(state, 40.0)).width(Length::Fill))
        // The slider needs the room more than the title does.
        .push_maybe(narrow.then(|| panels(state, up_next_open, narrow)))
        .push(transport(state, narrow))
        .spacing(spacing.space_xs)
        .align_y(Alignment::Center);
    let bottom = widget::row::with_capacity(3)
        .push(seek(state))
        .push_maybe((!narrow).then(|| panels(state, up_next_open, narrow)))
        .push(modes(state, narrow))
        .spacing(spacing.space_xs)
        .align_y(Alignment::Center);
    widget::column::with_capacity(2)
        .push(top)
        .push(bottom)
        .spacing(spacing.space_xxxs)
        .into()
}

/// Cover, title, artist and album. Opens the track's details.
fn track(state: &State, cover: f32) -> Element<'_, Message> {
    let spacing = theme::spacing();
    let playback = &state.playback;
    let art = artwork::cover(playback.art.as_ref(), icons::TRACK, cover);
    let Some(track) = &playback.current else {
        return widget::row::with_capacity(2)
            .push(art)
            .push(ellipsized(widget::text::body(fl!("nothing-playing"))))
            .spacing(spacing.space_xs)
            .align_y(Alignment::Center)
            .into();
    };

    let subtitle = format::join([
        track.artist.clone().unwrap_or_default(),
        track.album.clone().unwrap_or_default(),
    ]);
    let text = widget::column::with_capacity(2)
        .push(ellipsized(widget::text::heading(track.display_title())))
        .push_maybe((!subtitle.is_empty()).then(|| ellipsized(widget::text::caption(subtitle))));
    let button = widget::button::custom(
        widget::row::with_capacity(2)
            .push(art)
            .push(text)
            .spacing(spacing.space_xs)
            .align_y(Alignment::Center),
    )
    .padding(0)
    .class(theme::Button::MenuRoot)
    .on_press(Message::ToggleContext(ContextPage::TrackDetails(Some(
        track.id.clone(),
    ))));
    widget::tooltip(
        button,
        widget::text::body(fl!("track-details")),
        widget::tooltip::Position::Top,
    )
    .into()
}

/// Padding and spacing of the icon buttons.
fn button_metrics(narrow: bool) -> (u16, u16) {
    let spacing = theme::spacing();
    if narrow {
        (spacing.space_xxs.min(8), spacing.space_xxxs.min(4))
    } else {
        (spacing.space_xxs, spacing.space_xxxs)
    }
}

fn transport(state: &State, narrow: bool) -> Element<'_, Message> {
    let (padding, spacing) = button_metrics(narrow);
    let playback = &state.playback;
    let loaded = playback.current.is_some();
    let playing = playback.status == PlayStatus::Playing;
    let play = state.can_play().then_some(Message::PlayPause);
    let (icon, label) = if playing {
        (icons::PAUSE, fl!("pause"))
    } else {
        (icons::PLAY, fl!("play"))
    };
    widget::row::with_capacity(3)
        .push(
            icon_button(
                icons::PREVIOUS,
                fl!("previous"),
                loaded.then_some(Message::Previous),
            )
            .padding(padding),
        )
        .push(
            icon_button(icon, label, play)
                .icon_size(20)
                .padding(padding),
        )
        .push(
            icon_button(icons::NEXT, fl!("next"), loaded.then_some(Message::Next)).padding(padding),
        )
        .spacing(spacing)
        .align_y(Alignment::Center)
        .into()
}

/// Elapsed time, slider, total time.
fn seek(state: &State) -> Element<'_, Message> {
    let playback = &state.playback;
    let time = |duration: Option<Duration>, align| {
        widget::text::caption(duration.map(format::clock).unwrap_or_default())
            .width(Length::Fixed(TIME_WIDTH))
            .align_x(align)
    };
    let length = playback
        .duration
        .filter(|length| playback.status != PlayStatus::Stopped && !length.is_zero());
    let slider: Element<_> = match length {
        Some(length) => {
            let length = length.as_secs_f64();
            let slider = widget::slider(
                0.0..=length,
                playback.position.as_secs_f64().min(length),
                Message::SeekPreview,
            )
            .step(0.1)
            .on_release(Message::SeekCommit)
            .name(fl!("seek"));
            SeekSteps::new(slider, Message::SeekStep).into()
        }
        // There is nowhere to seek to, so show the rail alone at the slider's height.
        None => widget::container(widget::determinate_linear(0.0).width(Length::Fill))
            .center_y(Length::Fixed(26.0))
            .into(),
    };
    widget::row::with_capacity(3)
        .push(time(
            playback.current.as_ref().map(|_| playback.position),
            Alignment::End,
        ))
        .push(widget::container(slider).width(Length::Fill))
        .push(time(length, Alignment::Start))
        .spacing(theme::spacing().space_xxs)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
}

/// Opens and closes the lyrics and the list of what is up next.
fn panels(state: &State, up_next_open: bool, narrow: bool) -> Element<'_, Message> {
    let (padding, spacing) = button_metrics(narrow);
    widget::row::with_capacity(2)
        .push(toggle(
            icons::lyrics(),
            fl!("lyrics"),
            state.lyrics.open,
            padding,
            Message::ToggleLyrics,
        ))
        .push(toggle(
            widget::icon::from_name(icons::QUEUE).handle(),
            fl!("up-next"),
            up_next_open,
            padding,
            Message::ToggleContext(ContextPage::UpNext),
        ))
        .spacing(spacing)
        .into()
}

/// Shuffle, repeat and mute.
fn modes(state: &State, narrow: bool) -> Element<'_, Message> {
    let (padding, spacing) = button_metrics(narrow);
    let playback = &state.playback;
    let shuffle = if playback.shuffle {
        fl!("shuffle-on")
    } else {
        fl!("shuffle-off")
    };
    let repeat = match playback.repeat {
        RepeatMode::Off => fl!("repeat-off"),
        RepeatMode::All => fl!("repeat-all"),
        RepeatMode::One => fl!("repeat-one"),
    };
    let mute = if playback.muted {
        fl!("unmute")
    } else {
        fl!("mute")
    };
    widget::row::with_capacity(3)
        .push(toggle(
            widget::icon::from_name(icons::SHUFFLE).handle(),
            shuffle,
            playback.shuffle,
            padding,
            Message::ToggleShuffle,
        ))
        .push(toggle(
            icons::repeat(playback.repeat),
            repeat,
            playback.repeat != RepeatMode::Off,
            padding,
            Message::CycleRepeat,
        ))
        .push(
            icon_button(icons::volume(playback), mute, Some(Message::ToggleMute)).padding(padding),
        )
        .spacing(spacing)
        .into()
}

/// An icon button that stays filled, with an accented icon, while its mode is on.
fn toggle<'a>(
    icon: widget::icon::Handle,
    label: String,
    on: bool,
    padding: u16,
    message: Message,
) -> Element<'a, Message> {
    let mut icon = icon.icon().size(16);
    if on {
        icon = icon.class(theme::Svg::Custom(Rc::new(|theme| svg::Style {
            color: Some(theme.cosmic().accent_text_color().into()),
        })));
    }
    let button = widget::button::custom(icon)
        .name(label.clone())
        .padding(padding)
        .class(if on {
            theme::Button::Standard
        } else {
            theme::Button::Icon
        })
        .on_press(message);
    widget::tooltip(
        button,
        widget::text::body(label),
        widget::tooltip::Position::Top,
    )
    .into()
}

fn volume_slider(state: &State) -> Element<'_, Message> {
    let playback = &state.playback;
    let shown = if playback.muted { 0.0 } else { playback.volume };
    widget::slider(0.0..=1.0, shown, Message::SetVolume)
        .step(0.01)
        .width(Length::Fixed(VOLUME_WIDTH))
        .name(fl!("volume"))
        .into()
}
