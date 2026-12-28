// SPDX-License-Identifier: GPL-3.0-only

//! The dialogs about playlists, loud volume and backups.

use super::format;
use crate::export::{Format, Options};
use crate::fl;
use crate::message::Message;
use crate::model::{DIALOG_INPUT, Dialog, PlaylistId, State};
use cosmic::iced::{Alignment, Length};
use cosmic::{Element, theme, widget};

const MAX_WIDTH: f32 = 420.0;

pub fn view(state: &State) -> Option<Element<'_, Message>> {
    let name = |id: PlaylistId| {
        let playlist = state.playlist(id);
        playlist.map(|p| p.name.clone()).unwrap_or_default()
    };

    let dialog = match state.dialog.as_ref()? {
        Dialog::NewPlaylist(text, tracks) => {
            let dialog = named(fl!("new-playlist-title"), fl!("create"), text);
            if tracks.is_empty() {
                dialog
            } else {
                dialog.body(fl!("new-playlist-body", count = tracks.len()))
            }
        }
        Dialog::RenamePlaylist(_, text) => named(fl!("rename-playlist"), fl!("rename"), text),
        Dialog::DeletePlaylist(id) => widget::dialog()
            .title(fl!("delete-playlist-title"))
            .body(fl!("delete-playlist-body", name = name(*id)))
            .icon(widget::icon::from_name("dialog-warning-symbolic").size(32))
            .primary_action(
                widget::button::destructive(fl!("delete")).on_press(Message::DialogConfirm),
            ),
        Dialog::ExportPlaylist(_, options) => export(*options),
        Dialog::LoudVolume(_) => widget::dialog()
            .title(fl!("loud-volume-title", limit = state.volume_warning.limit))
            .body(fl!("loud-volume-body"))
            .icon(widget::icon::from_name("dialog-warning-symbolic").size(32))
            .primary_action(
                widget::button::suggested(fl!("loud-volume-raise"))
                    .on_press(Message::DialogConfirm),
            ),
        Dialog::ExportBackup(include_music) => export_backup(state, *include_music),
        Dialog::ImportBackup => widget::dialog()
            .title(fl!("backup-import"))
            .body(fl!(
                "backup-import-body",
                folder = state.music_dir.display().to_string()
            ))
            .primary_action(
                widget::button::suggested(fl!("import-choose")).on_press(Message::DialogConfirm),
            ),
    };

    let dialog = dialog
        .secondary_action(widget::button::standard(fl!("cancel")).on_press(Message::DialogCancel))
        .max_width(MAX_WIDTH);
    // Keeps the dialog off the edges of a narrow window.
    Some(
        widget::container(dialog)
            .padding(theme::spacing().space_s)
            .into(),
    )
}

/// A dialog that asks for a playlist name.
fn named<'a>(title: String, confirm: String, text: &'a str) -> widget::Dialog<'a, Message> {
    let valid = !text.trim().is_empty();
    widget::dialog()
        .title(title)
        .control(
            widget::text_input(fl!("playlist-name"), text)
                .id(widget::Id::new(DIALOG_INPUT))
                .on_input(Message::DialogText)
                .on_submit_maybe(valid.then_some(|_| Message::DialogConfirm)),
        )
        .primary_action(
            widget::button::suggested(confirm)
                .on_press_maybe(valid.then_some(Message::DialogConfirm)),
        )
}

fn export<'a>(options: Options) -> widget::Dialog<'a, Message> {
    let format = widget::dropdown(
        &Format::NAMES[..],
        Some(options.format.index()),
        move |index| {
            Message::DialogExport(Options {
                format: Format::ALL[index],
                ..options
            })
        },
    );
    let relative = widget::toggler(options.relative).on_toggle(move |relative| {
        Message::DialogExport(Options {
            relative,
            ..options
        })
    });
    let explanation = if options.relative {
        fl!("relative-paths-on")
    } else {
        fl!("relative-paths-off")
    };
    widget::dialog()
        .title(fl!("export-playlist"))
        .control(
            widget::column::with_capacity(3)
                .push(setting(fl!("format"), format.into()))
                .push(setting(fl!("relative-paths"), relative.into()))
                .push(widget::text::caption(explanation))
                .spacing(theme::spacing().space_s),
        )
        .primary_action(widget::button::suggested(fl!("export")).on_press(Message::DialogConfirm))
}

fn export_backup<'a>(state: &State, include_music: bool) -> widget::Dialog<'a, Message> {
    let explanation = if include_music {
        let size = state.library.values().map(|track| track.file_size).sum();
        fl!(
            "backup-music-on",
            count = state.library.len(),
            size = format::file_size(size)
        )
    } else {
        fl!("backup-music-off")
    };
    let music = widget::toggler(include_music).on_toggle(Message::DialogBackupMusic);
    widget::dialog()
        .title(fl!("backup-export"))
        .control(
            widget::column::with_capacity(2)
                .push(setting(fl!("backup-music"), music.into()))
                .push(widget::text::caption(explanation))
                .spacing(theme::spacing().space_s),
        )
        .primary_action(
            widget::button::suggested(fl!("export"))
                .on_press_maybe(state.can_export_backup().then_some(Message::DialogConfirm)),
        )
}

/// A line with a label and what sets it.
fn setting<'a>(label: String, control: Element<'a, Message>) -> Element<'a, Message> {
    widget::row::with_capacity(2)
        .push(widget::text::body(label).width(Length::Fill))
        .push(control)
        .spacing(theme::spacing().space_s)
        .align_y(Alignment::Center)
        .into()
}
