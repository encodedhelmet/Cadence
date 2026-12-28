// SPDX-License-Identifier: GPL-3.0-only

//! Every page that lists tracks: Songs, Queue, a playlist, an album and an artist.

use super::reorder::Reorder;
use super::virtual_list::VirtualList;
use super::{
    artwork, ellipsized, format, icon_button, icons, menus, page_padding, placeholder, row_class,
    scroll_gutter, selected_row_class, selection_bar,
};
use crate::fl;
use crate::message::Message;
use crate::model::{Page, PlayStatus, Row, SortKey, State, TRACK_LIST};
use cosmic::iced::keyboard::Modifiers;
use cosmic::iced::widget::text::Style as TextStyle;
use cosmic::iced::{Alignment, Length, Size};
use cosmic::{Element, Theme, theme, widget};
use std::time::Duration;

/// Line heights of the body and caption typography, which row heights build on.
const BODY_LINE: f32 = 21.0;
const CAPTION_LINE: f32 = 17.0;
/// Column for the playing indicator or the track's number.
const LEAD_WIDTH: f32 = 28.0;
/// Least space above and below a cover.
const COVER_MARGIN: f32 = 4.0;
const LENGTH_WIDTH: f32 = 72.0;
const LENGTH_WIDTH_STACKED: f32 = 52.0;
const MENU_WIDTH: f32 = 32.0;
/// Below this page height the heading shrinks to one line, to leave room for tracks.
const SHORT: f32 = 280.0;
/// Below this page width a menu opened at the pointer could not fit its submenu.
const NARROW: f32 = 400.0;

/// How much a page of this width can show.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Columns {
    /// Title, artist, album, length.
    All,
    /// Title, artist, length.
    NoAlbum,
    /// Title above artist and album, then length.
    Stacked,
}

impl Columns {
    fn for_page(page: &Page, width: f32) -> Self {
        if width >= 720.0 {
            match page {
                // The heading already names the album.
                Page::Album(..) => Self::NoAlbum,
                _ => Self::All,
            }
        } else if width >= 520.0 {
            Self::NoAlbum
        } else {
            Self::Stacked
        }
    }

    /// Width and height of the covers.
    fn cover_size(self) -> f32 {
        match self {
            Self::Stacked => artwork::ROW_SIZE,
            Self::All | Self::NoAlbum => artwork::SMALL_ROW_SIZE,
        }
    }
}

pub fn view(state: &State) -> Element<'_, Message> {
    widget::responsive(|size| page(state, size)).into()
}

fn page(state: &State, size: Size) -> Element<'_, Message> {
    let spacing = theme::spacing();
    let columns = Columns::for_page(&state.page, size.width);
    let short = size.height < SHORT;
    let narrow = size.width < NARROW;

    let body: Element<_> = if state.rows.is_empty() {
        placeholder::tracks(state)
    } else {
        let text_height = match columns {
            Columns::Stacked => BODY_LINE + CAPTION_LINE,
            Columns::All | Columns::NoAlbum => BODY_LINE,
        } + 2.0 * f32::from(spacing.space_xxs);
        let row_height = text_height.max(columns.cover_size() + 2.0 * COVER_MARGIN);
        let list = VirtualList::new(state.rows.len(), row_height, move |index| {
            row(state, index, columns, narrow)
        })
        .menu_kind(|index| menus::row_kind(state, index))
        .on_scroll(Message::Scrolled);
        let list = match reorder(state) {
            Some(reorder) => list.reorder(reorder),
            None => list,
        };
        widget::column::with_capacity(2)
            .push_maybe((columns != Columns::Stacked).then(|| column_headings(state, columns)))
            .push(
                widget::scrollable(widget::container(list).padding(scroll_gutter()))
                    .id(widget::Id::new(TRACK_LIST))
                    .height(Length::Fill),
            )
            .spacing(spacing.space_xxxs)
            .into()
    };

    widget::column::with_capacity(3)
        .push_maybe(heading(state, columns, short))
        .push(body)
        // Below the list, so that its rows stay under the pointer.
        .push_maybe(selection_bar::view(state))
        .spacing(if short {
            spacing.space_xxs
        } else {
            spacing.space_s
        })
        .padding(page_padding())
        .into()
}

/// How rows are dragged into another order, on pages where that is possible.
fn reorder(state: &State) -> Option<Reorder<'_, Message>> {
    let Page::Playlist(id) = state.page else {
        return None;
    };
    // Neighbours are hidden while searching, so nobody could tell where a track goes.
    if !state.search.is_empty() {
        return None;
    }
    let selection = &state.selection;
    Some(Reorder {
        revision: state.rows_revision,
        // Other clicks select.
        enabled: state.modifiers.is_empty(),
        end: MENU_WIDTH + f32::from(theme::spacing().space_xxs),
        moves: Box::new(|dragged, row| {
            row == dragged || (selection.contains(dragged) && selection.contains(row))
        }),
        on_drop: Box::new(move |dragged, gap| {
            let position = |row: &Row| row.position;
            let positions = if selection.contains(dragged) {
                state.selected_rows().map(position).collect()
            } else {
                state.rows.get(dragged).map(position).into_iter().collect()
            };
            Message::MoveTracks(id, positions, gap)
        }),
        on_edge: Message::ScrollTracks,
    })
}

/// Title, summary and actions of the page. `None` when a placeholder says it all.
fn heading(state: &State, columns: Columns, short: bool) -> Option<Element<'_, Message>> {
    let spacing = theme::spacing();
    let rows = &state.rows;
    let mut details = Vec::new();
    let mut back = None;
    let mut actions: Vec<Element<_>> = Vec::new();

    let title = match &state.page {
        Page::Songs if rows.is_empty() => return None,
        Page::Queue => {
            if !rows.is_empty() {
                actions.push(
                    icon_button(icons::DELETE, fl!("clear-queue"), Some(Message::ClearQueue))
                        .into(),
                );
            }
            fl!("queue")
        }
        Page::Album(album, artist) => {
            back = Some((fl!("back-to-albums"), Page::Albums));
            details.extend(artist.clone());
            details.extend(
                rows.iter()
                    .find_map(|row| row.track.year)
                    .map(|year| year.to_string()),
            );
            album.clone()
        }
        Page::Artist(artist) => {
            back = Some((fl!("back-to-artists"), Page::Artists));
            artist.clone()
        }
        Page::Playlist(id) => {
            let playlist = state.playlist(*id);
            actions.push(
                icon_button(
                    icons::RENAME,
                    fl!("rename-playlist"),
                    Some(Message::RenamePlaylistDialog(*id)),
                )
                .into(),
            );
            // The rows may be empty because of a search, which does not matter here.
            let exportable = playlist.is_some_and(|playlist| !playlist.tracks.is_empty());
            actions.push(
                icon_button(
                    icons::EXPORT,
                    fl!("export-playlist"),
                    exportable.then_some(Message::ExportPlaylistDialog(*id)),
                )
                .into(),
            );
            actions.push(
                icon_button(
                    icons::DELETE,
                    fl!("delete-playlist"),
                    Some(Message::DeletePlaylistDialog(*id)),
                )
                .into(),
            );
            playlist
                .map(|playlist| playlist.name.clone())
                .unwrap_or_default()
        }
        Page::Songs | Page::Albums | Page::Artists => fl!("songs"),
    };

    if !rows.is_empty() {
        details.push(format::track_count(rows.len()));
    }
    let length: Duration = rows.iter().filter_map(|row| row.track.duration).sum();
    if !length.is_zero() {
        details.push(format::total(length));
    }

    let text = widget::column::with_capacity(2)
        .push(ellipsized(if short {
            widget::text::title4(title)
        } else {
            widget::text::title3(title)
        }))
        .push_maybe(
            (!short && !details.is_empty())
                .then(|| ellipsized(widget::text::caption(format::join(details)))),
        )
        .width(Length::Fill);
    let title_row = widget::row::with_capacity(2)
        .push_maybe(back.map(|(label, page)| {
            icon_button("go-previous-symbolic", label, Some(Message::Open(page)))
        }))
        .push(text)
        .spacing(spacing.space_xxs)
        .align_y(Alignment::Center);

    let two_lines = columns == Columns::Stacked && !short;
    // On two lines, the icons stand beside the title, as the second line may lack the room.
    let (title_row, actions) = if two_lines {
        (title_row.extend(actions), Vec::new())
    } else {
        (title_row, actions)
    };

    let playable = rows.iter().any(|row| row.available);
    let play = playable.then_some(Message::PlayAll);
    let shuffle = playable.then_some(Message::ShuffleAll);
    let (play, shuffle): (Element<_>, Element<_>) = if short {
        (
            icon_button(icons::PLAY, fl!("play"), play).into(),
            icon_button(icons::SHUFFLE, fl!("shuffle"), shuffle).into(),
        )
    } else {
        (
            widget::button::suggested(fl!("play"))
                .leading_icon(widget::icon::from_name(icons::PLAY))
                .on_press_maybe(play)
                .into(),
            widget::button::standard(fl!("shuffle"))
                .leading_icon(widget::icon::from_name(icons::SHUFFLE))
                .on_press_maybe(shuffle)
                .into(),
        )
    };
    let buttons = (!rows.is_empty() || !actions.is_empty()).then(|| {
        widget::row::with_capacity(2 + actions.len())
            .push_maybe((!rows.is_empty()).then_some(play))
            .push_maybe((!rows.is_empty()).then_some(shuffle))
            .extend(actions)
            .spacing(spacing.space_xxs)
            .align_y(Alignment::Center)
    });

    let heading: Element<_> = if two_lines {
        widget::column::with_capacity(2)
            .push(title_row)
            .push_maybe(buttons)
            .spacing(spacing.space_xxs)
            .into()
    } else {
        widget::row::with_capacity(2)
            .push(title_row)
            .push_maybe(buttons)
            .spacing(spacing.space_s)
            .align_y(Alignment::Center)
            .into()
    };
    Some(
        widget::container(heading)
            .padding([0, spacing.space_xxs])
            .into(),
    )
}

fn column_headings(state: &State, columns: Columns) -> Element<'_, Message> {
    let heading = |label: String, key: SortKey| -> Element<'_, Message> {
        let text = ellipsized(widget::text::heading(label));
        if !menus::sortable(&state.page) {
            return text.into();
        }
        let arrow = (state.sort == key).then(|| {
            widget::icon::from_name(if state.sort_descending {
                "pan-up-symbolic"
            } else {
                "pan-down-symbolic"
            })
            .size(16)
        });
        widget::button::custom(
            widget::row::with_capacity(2)
                .push(text)
                .push_maybe(arrow)
                .spacing(theme::spacing().space_xxxs)
                .align_y(Alignment::Center),
        )
        .padding(0)
        .class(theme::Button::MenuRoot)
        .on_press(Message::Sort(key))
        .into()
    };

    // The same cells as in `row`, so that the columns line up.
    let headings = cells(
        columns,
        Some(widget::space::horizontal().into()),
        widget::space::horizontal().into(),
        heading(fl!("title"), SortKey::Title),
        || heading(fl!("artist"), SortKey::Artist),
        || heading(fl!("album"), SortKey::Album),
        heading(fl!("length"), SortKey::Duration),
    );
    widget::container(widget::container(headings).padding([0, theme::spacing().space_xxs]))
        .padding(scroll_gutter())
        .into()
}

/// Lay out the cells of a row or of the headings, with space for the menu button at the end.
fn cells<'a>(
    columns: Columns,
    lead: Option<Element<'a, Message>>,
    cover: Element<'a, Message>,
    title: Element<'a, Message>,
    artist: impl FnOnce() -> Element<'a, Message>,
    album: impl FnOnce() -> Element<'a, Message>,
    length: Element<'a, Message>,
) -> widget::Row<'a, Message, Theme> {
    widget::row::with_capacity(7)
        .push_maybe(lead.map(|lead| widget::container(lead).center_x(LEAD_WIDTH)))
        .push(widget::container(cover).width(columns.cover_size()))
        .push(widget::container(title).width(Length::FillPortion(4)))
        .push_maybe(
            (columns != Columns::Stacked)
                .then(|| widget::container(artist()).width(Length::FillPortion(3))),
        )
        .push_maybe(
            (columns == Columns::All)
                .then(|| widget::container(album()).width(Length::FillPortion(3))),
        )
        .push(
            widget::container(length)
                .width(if columns == Columns::Stacked {
                    LENGTH_WIDTH_STACKED
                } else {
                    LENGTH_WIDTH
                })
                .align_x(Alignment::End),
        )
        .push(widget::space::horizontal().width(MENU_WIDTH))
        .spacing(theme::spacing().space_xs)
        .align_y(Alignment::Center)
}

fn row(state: &State, index: usize, columns: Columns, narrow: bool) -> Element<'_, Message> {
    let spacing = theme::spacing();
    let entry = &state.rows[index];
    let track = &entry.track;
    let current = is_current(state, entry);
    let text_class = if !entry.available {
        theme::Text::Custom(disabled_text)
    } else if current {
        theme::Text::Accent
    } else {
        theme::Text::Default
    };
    let body = |text: String| ellipsized(widget::text::body(text)).class(text_class);

    let number = match state.page {
        Page::Queue | Page::Playlist(_) => Some(entry.position as u64 + 1),
        Page::Album(..) => track.track_number.map(u64::from),
        _ => None,
    };
    let indicator = || {
        widget::icon::from_name(if state.playback.status == PlayStatus::Playing {
            "audio-volume-high-symbolic"
        } else {
            icons::PAUSE
        })
        .size(16)
    };
    let stacked = columns == Columns::Stacked;
    // Stacked rows on pages without numbers have no room to spare for an empty column.
    let numbered = matches!(
        state.page,
        Page::Queue | Page::Playlist(_) | Page::Album(..)
    );
    let inline = stacked && !numbered;
    let lead: Option<Element<_>> = if inline {
        None
    } else if current {
        Some(indicator().into())
    } else if let Some(number) = number {
        Some(
            ellipsized(widget::text::caption(number.to_string()))
                .class(text_class)
                .into(),
        )
    } else {
        Some(widget::space::horizontal().into())
    };

    let artist = || track.artist.clone().unwrap_or_default();
    let album = || match state.page {
        Page::Album(..) => String::new(),
        _ => track.album.clone().unwrap_or_default(),
    };
    let title: Element<_> = if stacked {
        let title = widget::row::with_capacity(2)
            .push_maybe((inline && current).then(indicator))
            .push(body(track.display_title()))
            .spacing(spacing.space_xxs)
            .align_y(Alignment::Center);
        let subtitle = format::join([artist(), album()]);
        widget::column::with_capacity(2)
            .push(title)
            .push_maybe(
                (!subtitle.is_empty())
                    .then(|| ellipsized(widget::text::caption(subtitle)).class(text_class)),
            )
            .into()
    } else {
        body(track.display_title()).into()
    };
    let length = body(track.duration.map(format::clock).unwrap_or_default());

    let menu = menus::row(state, index);
    let cover = artwork::cover(
        state.covers.get(&track.id),
        icons::TRACK,
        columns.cover_size(),
    );
    let content = cells(
        columns,
        lead,
        cover,
        title,
        || body(artist()).into(),
        || body(album()).into(),
        length.into(),
    )
    .height(Length::Fill);
    let button = widget::button::custom(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding([0, spacing.space_xxs])
        .class(if state.selection.contains(index) {
            selected_row_class()
        } else {
            row_class()
        })
        .selected(current)
        .on_press_maybe(on_press(state.modifiers, index, entry.available));
    // On top of the row's button rather than in it: buttons misplace the overlays of their content.
    let more = widget::container(menus::icon_menu(
        icons::MORE,
        fl!("more-actions"),
        menu.clone(),
        if narrow {
            menus::NARROW_ROW_WIDTH
        } else {
            menus::WIDTH
        },
    ))
    .padding([0, spacing.space_xxs])
    .align_x(Alignment::End)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .height(Length::Fill);
    let content = cosmic::iced::widget::stack![button, more];
    if narrow {
        content.into()
    } else {
        menus::context(content, menu)
    }
}

/// What a click on a row does. A missing file cannot be played, but it can be selected.
fn on_press(modifiers: Modifiers, index: usize, available: bool) -> Option<Message> {
    if modifiers.shift() {
        Some(Message::SelectTo(index, modifiers.control()))
    } else if modifiers.control() {
        Some(Message::SelectRow(index))
    } else {
        available.then_some(Message::PlayRow(index))
    }
}

fn is_current(state: &State, row: &Row) -> bool {
    let playback = &state.playback;
    let Some(current) = &playback.current else {
        return false;
    };
    match (&state.page, playback.queue_index) {
        // The queue may hold a track twice, but only one entry is playing.
        (Page::Queue, Some(index)) => row.position == index,
        _ => row.available && current.id == row.track.id,
    }
}

fn disabled_text(theme: &Theme) -> TextStyle {
    TextStyle {
        color: Some(theme.current_container().component.on_disabled.into()),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_decide_what_a_click_does() {
        let press = |modifiers, available| on_press(modifiers, 3, available);
        let (ctrl, shift) = (Modifiers::CTRL, Modifiers::SHIFT);
        let plain = Modifiers::empty();
        assert!(matches!(press(plain, true), Some(Message::PlayRow(3))));
        assert!(press(plain, false).is_none());
        for available in [true, false] {
            assert!(matches!(
                press(ctrl, available),
                Some(Message::SelectRow(3))
            ));
            assert!(matches!(
                press(shift, available),
                Some(Message::SelectTo(3, false))
            ));
            assert!(matches!(
                press(ctrl | shift, available),
                Some(Message::SelectTo(3, true))
            ));
        }
    }
}
