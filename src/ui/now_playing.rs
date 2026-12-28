// SPDX-License-Identifier: GPL-3.0-only

//! The bar at the bottom of the window.

use super::seek_steps::SeekSteps;
use super::{artwork, ellipsized, format, icon_button, icons, subtitle, with_tooltip};
use crate::fl;
use crate::message::Message;
use crate::model::{ContextPage, Dialog, PlayStatus, RepeatMode, State};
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
/// Of the icons in the buttons for panels and modes.
const ICON_SIZE: u16 = 16;
const VOLUME_WIDTH: f32 = 96.0;
/// Fits "100%", so that the slider stays in place.
const PERCENT_WIDTH: f32 = 36.0;
const TIME_WIDTH: f32 = 44.0;

pub fn view(state: &State) -> Element<'_, Message> {
    let spacing = theme::spacing();
    let bar = widget::responsive(|size| {
        if size.width >= WIDE {
            wide(state, size.width)
        } else {
            compact(state, size.width < NARROW)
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
fn wide(state: &State, width: f32) -> Element<'_, Message> {
    let spacing = theme::spacing();
    // A third each keeps the transport in the middle, unless the options need more than that.
    let third = (width - 2.0 * f32::from(spacing.space_s)) / 3.0;
    let options_width = if third < options_width() {
        Length::Shrink
    } else {
        Length::FillPortion(1)
    };
    let transport = widget::column::with_capacity(2)
        .push(transport(state, false))
        .push(seek(state))
        .align_x(Alignment::Center)
        .width(Length::FillPortion(1));
    let options = widget::row::with_capacity(4)
        .push_maybe((options_width != Length::Shrink).then(widget::space::horizontal))
        .push(panels(state, false))
        .push(modes(state, false))
        .push(volume_slider(state))
        .spacing(spacing.space_xxs)
        .align_y(Alignment::Center)
        .width(options_width);
    widget::row::with_capacity(3)
        .push(widget::container(track(state, 56.0)).width(Length::FillPortion(1)))
        .push(transport)
        .push(options)
        .spacing(spacing.space_s)
        .align_y(Alignment::Center)
        .into()
}

/// What the panels, the modes and the volume take up in the wide bar.
fn options_width() -> f32 {
    let (padding, spacing) = button_metrics(false);
    let buttons = 5 * (ICON_SIZE + 2 * padding) + 3 * spacing;
    f32::from(buttons + 2 * theme::spacing().space_xxs) + VOLUME_WIDTH + PERCENT_WIDTH
}

/// Two rows: track and transport, then the slider and the modes.
fn compact(state: &State, narrow: bool) -> Element<'_, Message> {
    let spacing = theme::spacing();
    let top = widget::row::with_capacity(3)
        .push(widget::container(track(state, 40.0)).width(Length::Fill))
        // The slider needs the room more than the title does.
        .push_maybe(narrow.then(|| panels(state, narrow)))
        .push(transport(state, narrow))
        .spacing(spacing.space_xs)
        .align_y(Alignment::Center);
    let bottom = widget::row::with_capacity(3)
        .push(seek(state))
        .push_maybe((!narrow).then(|| panels(state, narrow)))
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
    let art = artwork::cover(
        playback.art.as_ref().map(|art| &art.cover),
        icons::TRACK,
        cover,
    );
    let Some(track) = &playback.current else {
        return widget::row::with_capacity(2)
            .push(art)
            .push(ellipsized(widget::text::body(fl!("nothing-playing"))))
            .spacing(spacing.space_xs)
            .align_y(Alignment::Center)
            .into();
    };

    let subtitle = subtitle(track);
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
    with_tooltip(button, fl!("track-details"))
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
fn panels(state: &State, narrow: bool) -> Element<'_, Message> {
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
            state.up_next_open,
            padding,
            Message::ToggleUpNext,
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
    let mut icon = icon.icon().size(ICON_SIZE);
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
    with_tooltip(button, label)
}

/// The slider and its percentage.
fn volume_slider(state: &State) -> Element<'_, Message> {
    let playback = &state.playback;
    let shown = if playback.muted { 0.0 } else { playback.volume };
    let slider = widget::slider(0.0..=1.0, shown, Message::SetVolume)
        .step(0.01)
        .width(Length::Fixed(VOLUME_WIDTH))
        .name(fl!("volume"));
    // The dialog keeps the release of the mouse button from the slider, which would go on following
    // the pointer afterwards. As another widget it starts anew, and forgets that it is dragged.
    let slider: Element<_> = if matches!(state.dialog, Some(Dialog::LoudVolume(_))) {
        widget::mouse_area(slider).into()
    } else {
        slider.into()
    };
    let percent = widget::text::caption(fl!("percent", value = playback.percent()))
        .width(Length::Fixed(PERCENT_WIDTH))
        .align_x(Alignment::End);
    widget::row::with_capacity(2)
        .push(slider)
        .push(percent)
        .align_y(Alignment::Center)
        .into()
}
