// SPDX-License-Identifier: GPL-3.0-only

use crate::fl;
use crate::message::Message;
use crate::model::{DIALOG_INPUT, Dialog, PlaylistId, State};
use cosmic::{Element, theme, widget};

const MAX_WIDTH: f32 = 420.0;

pub fn view(state: &State) -> Option<Element<'_, Message>> {
    let name = |id: PlaylistId| {
        state
            .playlists
            .iter()
            .find(|playlist| playlist.id == id)
            .map(|playlist| playlist.name.clone())
            .unwrap_or_default()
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
