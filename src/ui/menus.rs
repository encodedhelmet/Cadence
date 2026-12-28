// SPDX-License-Identifier: GPL-3.0-only

//! Menus. Built from `menu::Tree` directly, because `menu::items` needs `Copy` actions and ours
//! carry track paths.

use super::virtual_list::MenuKind;
use super::{ellipsized, icons, with_tooltip};
use crate::fl;
use crate::message::Message;
use crate::model::{ContextPage, Page, PlaylistId, ScanStatus, SortKey, State};
use cosmic::iced::Length;
use cosmic::widget::menu::{self, Tree};
use cosmic::widget::{self, RcElementWrapper, nav_bar};
use cosmic::{Element, theme};

pub const WIDTH: u16 = 200;
/// Widths at which a menu and its submenu fit side by side in a window of 360 pixels.
pub const NARROW_ROW_WIDTH: u16 = 160;
const NARROW_HEADER_WIDTH: u16 = 144;

pub fn item<M: Clone + 'static>(label: String, message: Option<M>) -> Tree<M> {
    item_button(label, message).into()
}

fn item_button<M: Clone + 'static>(label: String, message: Option<M>) -> Element<'static, M> {
    let mut button = menu::menu_button(vec![ellipsized(widget::text::body(label)).into()]);
    if let Some(message) = message {
        button = button.on_press(message);
    }
    button.into()
}

fn check_item(label: String, checked: bool, message: Option<Message>) -> Tree<Message> {
    let check: Element<'static, Message> = if checked {
        widget::icon::from_name("object-select-symbolic")
            .size(16)
            .icon()
            .into()
    } else {
        widget::space::horizontal().width(16).into()
    };
    let mut button = menu::menu_button(vec![
        check,
        widget::space::horizontal()
            .width(theme::spacing().space_xxs)
            .into(),
        ellipsized(widget::text::body(label)).into(),
    ]);
    if let Some(message) = message {
        button = button.on_press(message);
    }
    Element::from(button).into()
}

fn divider() -> Tree<Message> {
    Element::from(widget::divider::horizontal::light()).into()
}

fn folder(label: String, children: Vec<Tree<Message>>) -> Tree<Message> {
    let button = menu::menu_button(vec![
        ellipsized(widget::text::body(label))
            .width(Length::Fill)
            .into(),
        widget::icon::from_name("pan-end-symbolic")
            .size(16)
            .icon()
            .into(),
    ])
    .class(theme::Button::MenuFolder);
    Tree::with_children(RcElementWrapper::new(button.into()), children)
}

/// A button showing an icon that opens a menu.
pub fn icon_menu(
    icon: &'static str,
    tooltip: String,
    children: Vec<Tree<Message>>,
    width: u16,
) -> Element<'static, Message> {
    let button = widget::button::icon(widget::icon::from_name(icon))
        .name(tooltip.clone())
        // Fits the header and the shortest rows at every interface density.
        .padding(super::header::BUTTON_PADDING)
        .class(theme::Button::MenuRoot);
    let root = Tree::with_children(RcElementWrapper::new(button.into()), children);
    with_tooltip(bar(vec![root], width), tooltip)
}

fn bar(roots: Vec<Tree<Message>>, width: u16) -> menu::MenuBar<Message> {
    menu::bar(roots)
        .item_width(menu::ItemWidth::Uniform(width))
        .item_height(menu::ItemHeight::Dynamic(40))
}

/// The menus at the start of the header, for as much width as there is.
pub fn header(state: &State, width: f32) -> Element<'static, Message> {
    // Tracks are looked up in the library, so that has to be complete for an import.
    let idle = state.scan != ScanStatus::Scanning;
    let mut library = vec![
        item(
            fl!("new-playlist"),
            Some(Message::NewPlaylistDialog(Vec::new())),
        ),
        item(
            fl!("import-playlist"),
            idle.then_some(Message::ImportPlaylists),
        ),
        item(fl!("rescan"), idle.then_some(Message::Rescan)),
    ];
    let narrow = width < 160.0;
    if narrow {
        library.push(folder(fl!("sort"), sort(state)));
    }
    library.extend([
        divider(),
        item(
            fl!("settings"),
            Some(Message::ToggleContext(ContextPage::Settings)),
        ),
        item(
            fl!("about"),
            Some(Message::ToggleContext(ContextPage::About)),
        ),
    ]);
    if narrow {
        return icon_menu(icons::MENU, fl!("menu"), library, NARROW_HEADER_WIDTH);
    }

    let root = |label: String, children| {
        Tree::with_children(RcElementWrapper::new(menu::root(label).into()), children)
    };
    let roots = vec![
        root(fl!("library"), library),
        root(fl!("sort"), sort(state)),
    ];
    bar(roots, WIDTH).into()
}

/// Whether the user can choose the order of the page's tracks.
pub fn sortable(page: &Page) -> bool {
    matches!(page, Page::Songs | Page::Album(..) | Page::Artist(_))
}

fn sort(state: &State) -> Vec<Tree<Message>> {
    let enabled = sortable(&state.page);
    let key = |label, key: SortKey| {
        let checked = enabled && state.sort == key;
        // Sorting by the current key again would flip the direction.
        let message = (enabled && !checked).then_some(Message::Sort(key));
        check_item(label, checked, message)
    };
    let direction = |label, descending| {
        let checked = enabled && state.sort_descending == descending;
        let message = (enabled && !checked).then_some(Message::Sort(state.sort));
        check_item(label, checked, message)
    };
    vec![
        key(fl!("title"), SortKey::Title),
        key(fl!("artist"), SortKey::Artist),
        key(fl!("album"), SortKey::Album),
        key(fl!("length"), SortKey::Duration),
        divider(),
        direction(fl!("ascending"), false),
        direction(fl!("descending"), true),
    ]
}

/// Playlists to add tracks to.
fn playlists(
    state: &State,
    create: Message,
    add: impl Fn(PlaylistId) -> Message,
) -> Vec<Tree<Message>> {
    let mut items = vec![item(fl!("new-playlist"), Some(create))];
    if !state.playlists.is_empty() {
        items.push(divider());
    }
    let playlists = state.playlists.iter();
    items.extend(playlists.map(|playlist| item(playlist.name.clone(), Some(add(playlist.id)))));
    items
}

pub fn playlists_for_selection(state: &State) -> Vec<Tree<Message>> {
    playlists(
        state,
        Message::NewPlaylistFromSelected,
        Message::AddSelectedToPlaylist,
    )
}

/// Which menu the row at this index has.
pub fn row_kind(state: &State, index: usize) -> MenuKind {
    let selection = state.selection.len() > 1 && state.selection.contains(index);
    MenuKind {
        selection,
        playable: if selection {
            state.selected_rows().any(|row| row.available)
        } else {
            state.rows[index].available
        },
        playlists: state.playlists.len(),
    }
}

/// The menu of the rows that are selected.
fn selection(state: &State, playable: bool) -> Vec<Tree<Message>> {
    let mut items = Vec::new();
    if playable {
        items.extend([
            item(fl!("play-next"), Some(Message::PlaySelectedNext)),
            item(fl!("add-to-queue"), Some(Message::EnqueueSelected)),
            folder(fl!("add-to-playlist"), playlists_for_selection(state)),
        ]);
    }
    if matches!(state.page, Page::Queue | Page::Playlist(_)) {
        if !items.is_empty() {
            items.push(divider());
        }
        items.push(item(
            fl!("remove-from-playlist"),
            Some(Message::RemoveSelected),
        ));
    }
    items
}

/// The menu of the row at this index. It acts on all selected rows if this is one of several.
pub fn row(state: &State, index: usize) -> Vec<Tree<Message>> {
    let kind = row_kind(state, index);
    if kind.selection {
        return selection(state, kind.playable);
    }
    let row = &state.rows[index];
    let id = &row.track.id;
    let mut items = Vec::new();
    if kind.playable {
        let playlists = playlists(
            state,
            Message::NewPlaylistDialog(vec![id.clone()]),
            |playlist| Message::AddToPlaylist(playlist, id.clone()),
        );
        items.extend([
            item(fl!("play-next"), Some(Message::PlayNext(id.clone()))),
            item(fl!("add-to-queue"), Some(Message::Enqueue(id.clone()))),
            folder(fl!("add-to-playlist"), playlists),
            divider(),
            item(
                fl!("track-details"),
                Some(Message::ToggleContext(ContextPage::TrackDetails(Some(
                    id.clone(),
                )))),
            ),
        ]);
    }

    if !items.is_empty() && matches!(state.page, Page::Queue | Page::Playlist(_)) {
        items.push(divider());
    }
    match state.page {
        Page::Queue => {
            items.push(item(
                fl!("remove-from-queue"),
                Some(Message::RemoveFromQueue(row.position)),
            ));
        }
        Page::Playlist(playlist) => {
            let len = state.playlist(playlist).map_or(0, |p| p.tracks.len());
            // Neighbours are hidden while searching, so moving by one would look like nothing.
            let movable = state.search.is_empty();
            let move_by = |offset| Message::MoveInPlaylist(playlist, row.position, offset);
            items.extend([
                item(
                    fl!("move-up"),
                    (movable && row.position > 0).then(|| move_by(-1)),
                ),
                item(
                    fl!("move-down"),
                    (movable && row.position + 1 < len).then(|| move_by(1)),
                ),
                item(
                    fl!("remove-from-playlist"),
                    Some(Message::RemoveFromPlaylist(playlist, row.position)),
                ),
            ]);
        }
        _ => {}
    }
    items
}

/// The menus of the navigation entries: one for each entry, in the same order.
///
/// Every entry has its own, which names its playlist, so it does not matter which entry the
/// application believes was clicked, nor whether the list has changed since.
pub fn navigation(nav: &nav_bar::Model) -> Vec<Tree<cosmic::Action<Message>>> {
    // Never shown. The widgets of all these menus keep their state in one list, by position, and
    // an open menu keeps its positions when a playlist is added. They have to be of one kind, or
    // it would find the state of another kind of widget there and panic.
    let menu = |children| {
        let button = item_button(String::new(), None);
        Tree::with_children(RcElementWrapper::new(button), children)
    };
    let action = |label, message| item(label, Some(cosmic::Action::App(message)));
    let playlist = |entry| match nav.data(entry) {
        Some(Page::Playlist(id)) => Some(*id),
        _ => None,
    };
    let first = nav.iter().find_map(playlist);
    let last = nav.iter().filter_map(playlist).last();
    let menus = nav
        .iter()
        .map(|entry| {
            let items = match playlist(entry) {
                Some(id) => {
                    let move_by = |offset| cosmic::Action::App(Message::ShiftPlaylist(id, offset));
                    vec![
                        item(fl!("move-up"), (first != Some(id)).then(|| move_by(-1))),
                        item(fl!("move-down"), (last != Some(id)).then(|| move_by(1))),
                        action(fl!("rename"), Message::RenamePlaylistDialog(id)),
                        action(fl!("delete"), Message::DeletePlaylistDialog(id)),
                    ]
                }
                None => Vec::new(),
            };
            menu(items)
        })
        .collect();
    vec![menu(menus)]
}

/// Wrap a row so that a right click opens the same menu as its button.
pub fn context<'a>(
    content: impl Into<Element<'a, Message>>,
    items: Vec<Tree<Message>>,
) -> Element<'a, Message> {
    widget::context_menu(content, Some(items))
        .item_width(menu::ItemWidth::Uniform(WIDTH))
        .into()
}
