// SPDX-License-Identifier: GPL-3.0-only

//! Menus. Built from `menu::Tree` directly, because `menu::items` needs `Copy` actions and ours
//! carry track paths.

use super::{ellipsized, icons};
use crate::fl;
use crate::message::Message;
use crate::model::{ContextPage, Page, Row, SortKey, State};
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
    let bar = bar(vec![root], width);
    widget::tooltip(
        bar,
        widget::text::body(tooltip),
        widget::tooltip::Position::Top,
    )
    .into()
}

fn bar(roots: Vec<Tree<Message>>, width: u16) -> menu::MenuBar<Message> {
    menu::bar(roots)
        .item_width(menu::ItemWidth::Uniform(width))
        .item_height(menu::ItemHeight::Dynamic(40))
}

/// The menus at the start of the header, for as much width as there is.
pub fn header(state: &State, width: f32) -> Element<'static, Message> {
    let library = vec![
        item(
            fl!("new-playlist"),
            Some(Message::NewPlaylistDialog(Vec::new())),
        ),
        // Tracks are looked up in the library, so that has to be complete.
        item(
            fl!("import-playlist"),
            (state.scan != crate::model::ScanStatus::Scanning).then_some(Message::ImportPlaylists),
        ),
        item(
            fl!("rescan"),
            (state.scan != crate::model::ScanStatus::Scanning).then_some(Message::Rescan),
        ),
    ];
    let settings = item(
        fl!("settings"),
        Some(Message::ToggleContext(ContextPage::Settings)),
    );
    let about = item(
        fl!("about"),
        Some(Message::ToggleContext(ContextPage::About)),
    );

    if width < 160.0 {
        let mut children = library;
        children.push(folder(fl!("sort"), sort(state)));
        children.push(divider());
        children.extend([settings, about]);
        return icon_menu(icons::MENU, fl!("menu"), children, NARROW_HEADER_WIDTH);
    }

    let mut children = library;
    children.push(divider());
    children.extend([settings, about]);
    let root = |label: String, children| {
        Tree::with_children(RcElementWrapper::new(menu::root(label).into()), children)
    };
    bar(
        vec![
            root(fl!("library"), children),
            root(fl!("sort"), sort(state)),
        ],
        WIDTH,
    )
    .into()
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

/// The menu of one track row.
pub fn row(state: &State, row: &Row) -> Vec<Tree<Message>> {
    let id = &row.track.id;
    let mut items = Vec::new();
    if row.available {
        let mut playlists = vec![item(
            fl!("new-playlist"),
            Some(Message::NewPlaylistDialog(vec![id.clone()])),
        )];
        if !state.playlists.is_empty() {
            playlists.push(divider());
        }
        playlists.extend(state.playlists.iter().map(|playlist| {
            item(
                playlist.name.clone(),
                Some(Message::AddToPlaylist(playlist.id, id.clone())),
            )
        }));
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

    match state.page {
        Page::Queue => {
            if !items.is_empty() {
                items.push(divider());
            }
            items.push(item(
                fl!("remove-from-queue"),
                Some(Message::RemoveFromQueue(row.position)),
            ));
        }
        Page::Playlist(playlist) => {
            if !items.is_empty() {
                items.push(divider());
            }
            let len = state
                .playlists
                .iter()
                .find(|p| p.id == playlist)
                .map_or(0, |p| p.tracks.len());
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
    let menus = nav
        .iter()
        .map(|entry| {
            let items = match nav.data(entry) {
                Some(Page::Playlist(id)) => vec![
                    action(fl!("rename"), Message::RenamePlaylistDialog(*id)),
                    action(fl!("delete"), Message::DeletePlaylistDialog(*id)),
                ],
                _ => Vec::new(),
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
