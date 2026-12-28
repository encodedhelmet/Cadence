// SPDX-License-Identifier: GPL-3.0-only

//! The settings in the context drawer.

use crate::fl;
use crate::message::Message;
use crate::model::{State, VolumeWarning};
use cosmic::iced::Length;
use cosmic::{Element, theme, widget};

pub fn view(state: &State) -> Element<'_, Message> {
    widget::column::with_capacity(3)
        .push(volume(state.volume_warning))
        .push(lyrics(state))
        .push(backup(state))
        .spacing(theme::spacing().space_m)
        .width(Length::Fill)
        .into()
}

fn volume<'a>(warning: VolumeWarning) -> Element<'a, Message> {
    let limit = warning.on.then(|| {
        widget::settings::item::builder(fl!("volume-limit")).control(widget::spin_button(
            fl!("percent", value = warning.limit),
            fl!("volume-limit"),
            warning.limit,
            VolumeWarning::STEP,
            VolumeWarning::MIN,
            VolumeWarning::MAX,
            Message::SetVolumeLimit,
        ))
    });
    widget::settings::section()
        .title(fl!("volume"))
        .add(
            widget::settings::item::builder(fl!("volume-warning"))
                .description(fl!("volume-warning-description"))
                .toggler(warning.on, Message::SetVolumeWarning),
        )
        .add_maybe(limit)
        .into()
}

fn lyrics(state: &State) -> Element<'_, Message> {
    widget::settings::section()
        .title(fl!("lyrics"))
        .add(
            widget::settings::item::builder(fl!("lyrics-online"))
                .description(fl!("lyrics-online-description"))
                .toggler(state.lyrics.online, Message::SetLyricsOnline),
        )
        .into()
}

fn backup(state: &State) -> Element<'_, Message> {
    let export = state
        .can_export_backup()
        .then_some(Message::ExportBackupDialog);
    let import = (!state.backup_running).then_some(Message::ImportBackupDialog);
    let description = if state.backup_running {
        fl!("backup-running")
    } else {
        fl!("backup-export-description")
    };
    widget::settings::section()
        .title(fl!("backup"))
        .add(
            widget::settings::item::builder(fl!("backup-export"))
                .description(description)
                .control(widget::button::standard(fl!("export")).on_press_maybe(export)),
        )
        .add(
            widget::settings::item::builder(fl!("backup-import"))
                .description(fl!("backup-import-description"))
                .control(widget::button::standard(fl!("import-choose")).on_press_maybe(import)),
        )
        .into()
}
