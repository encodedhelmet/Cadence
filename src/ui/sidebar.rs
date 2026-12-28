// SPDX-License-Identifier: GPL-3.0-only

//! The sidebar: libcosmic's navigation bar, with playlists that can be dragged among themselves.
//!
//! The bar below libcosmic's can reorder its entries, but takes any of them for a playlist, and
//! ends a drag in the gaps between them, which is where its marker points. `Arrangeable` keeps
//! drags to the playlists, and moves the pointer to the nearest place where one can go.

use super::menus;
use crate::message::Message;
use crate::model::Page;
use cosmic::app::Action as Shared;
use cosmic::iced::advanced::clipboard::DndDestinationRectangles;
use cosmic::iced::advanced::layout::{Limits, Node};
use cosmic::iced::advanced::widget::{Operation, Tree, tree};
use cosmic::iced::advanced::{Clipboard, Layout, Shell, Widget, overlay, renderer};
use cosmic::iced::clipboard::dnd::{DndEvent, OfferEvent};
use cosmic::iced::{Event, Length, Rectangle, Size, Vector, mouse, window};
use cosmic::widget::{self, nav_bar, segmented_button};
use cosmic::{Action, Element, Renderer, Theme, theme};

/// What a dragged entry is offered as. No other application knows it, so none accepts a drop.
const MIME: &str = "application/x-com.github.encodedhelmet.Cadence.sidebar-entry";

/// Looks and behaves like the bar that `cosmic::Application::nav_bar` makes, and can be arranged.
pub fn view(nav: &nav_bar::Model, window: Option<window::Id>) -> Element<'_, Action<Message>> {
    let spacing = theme::spacing();
    let bar = segmented_button::vertical(nav)
        .on_activate(|id| Action::Cosmic(Shared::NavBar(id)))
        .on_context(|id| Action::Cosmic(Shared::NavBarContext(id)))
        .context_menu(Some(menus::navigation(nav)))
        .window_id_maybe(window)
        .on_surface_action(|action| Action::Surface(action.flatten()))
        .enable_tab_drag(MIME.to_owned())
        .on_reorder(|event| Action::App(Message::SidebarReordered(event)))
        // As in libcosmic's `widget/nav_bar.rs`.
        .button_height(32)
        .button_padding([
            spacing.space_s,
            spacing.space_xxs,
            spacing.space_s,
            spacing.space_xxs,
        ])
        .button_spacing(spacing.space_xxs)
        .spacing(spacing.space_xxs)
        .style(theme::SegmentedButton::NavBar);
    let bar = Arrangeable {
        bar: bar.into(),
        entries: nav
            .iter()
            .map(|id| Entry {
                movable: matches!(nav.data(id), Some(Page::Playlist(_))),
                line_above: nav.divider_above(id).unwrap_or(false),
            })
            .collect(),
        spacing: f32::from(spacing.space_xxs),
    };
    let bar = widget::container(Element::from(bar)).padding(spacing.space_xxs);
    let bar = widget::scrollable(bar)
        .class(cosmic::style::iced::Scrollable::Minimal)
        .height(Length::Fill);
    widget::container(bar)
        .height(Length::Fill)
        .class(theme::Container::custom(nav_bar::nav_bar_style))
        .into()
}

struct Entry {
    movable: bool,
    line_above: bool,
}

struct Arrangeable<'a, Message> {
    bar: Element<'a, Message>,
    entries: Vec<Entry>,
    spacing: f32,
}

#[derive(Default)]
struct State {
    /// The left button went down on a playlist and is still held.
    may_drag: bool,
}

impl<Message> Arrangeable<'_, Message> {
    /// The top and bottom of each playlist, for the bounds of the bar.
    fn movable(&self, bounds: Rectangle) -> impl Iterator<Item = (f32, f32)> {
        let gap = |(i, entry): (usize, &Entry)| match entry.line_above {
            _ if i == 0 => 0.0,
            true => 2.0 * self.spacing + 1.0,
            false => self.spacing,
        };
        let gaps: f32 = self.entries.iter().enumerate().map(gap).sum();
        let height = (bounds.height - gaps) / self.entries.len().max(1) as f32;
        let mut bottom = bounds.y;
        self.entries.iter().enumerate().filter_map(move |entry| {
            let top = bottom + gap(entry);
            bottom = top + height;
            entry.1.movable.then_some((top, bottom))
        })
    }

    /// The nearest height that is on a playlist.
    fn snap(&self, bounds: Rectangle, y: f64) -> f64 {
        self.movable(bounds)
            // The bottom itself is no longer on the entry.
            .map(|(top, bottom)| y.clamp(f64::from(top), f64::from(bottom) - 0.5))
            .min_by(|a, b| (a - y).abs().total_cmp(&(b - y).abs()))
            .unwrap_or(y)
    }
}

impl<Message> Widget<Message, Theme, Renderer> for Arrangeable<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.bar)]
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.bar));
    }

    fn size(&self) -> Size<Length> {
        self.bar.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        let bar = self.bar.as_widget_mut();
        bar.layout(&mut tree.children[0], renderer, limits)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let state = tree.state.downcast_mut::<State>();
        let mut event = event.clone();
        match &mut event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                state.may_drag = cursor.position_over(bounds).is_some_and(|position| {
                    self.movable(bounds)
                        .any(|(top, bottom)| (top..bottom).contains(&position.y))
                });
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.may_drag = false;
            }
            // The bar starts a drag on this event alone, for any entry, and even after a click,
            // when the button is no longer held. It looks at the pointer for all else.
            Event::Mouse(moved @ mouse::Event::CursorMoved { .. }) if !state.may_drag => {
                *moved = mouse::Event::CursorEntered;
            }
            Event::Dnd(DndEvent::Offer(
                _,
                OfferEvent::Enter { y, .. } | OfferEvent::Motion { y, .. },
            )) => {
                *y = self.snap(bounds, *y);
                // The bar forgets to when its marker only changes sides of an entry.
                shell.request_redraw();
            }
            _ => (),
        }
        self.bar.as_widget_mut().update(
            &mut tree.children[0],
            &event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.bar.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.bar.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let bar = self.bar.as_widget_mut();
        bar.operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.bar.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }

    /// The bar takes drops on its entries, of any type. This one takes them in the gaps too, but
    /// only its own.
    fn drag_destinations(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        destinations: &mut DndDestinationRectangles,
    ) {
        let mut entries = DndDestinationRectangles::new();
        self.bar
            .as_widget()
            .drag_destinations(&tree.children[0], layout, renderer, &mut entries);
        if let Some(mut destination) = entries.into_rectangles().into_iter().next() {
            let bounds = layout.bounds();
            destination.rectangle.x = f64::from(bounds.x);
            destination.rectangle.y = f64::from(bounds.y);
            destination.rectangle.width = f64::from(bounds.width);
            destination.rectangle.height = f64::from(bounds.height);
            destination.mime_types = vec![MIME.into()];
            destinations.push(destination);
        }
    }
}

impl<'a, Message: 'a> From<Arrangeable<'a, Message>> for Element<'a, Message> {
    fn from(bar: Arrangeable<'a, Message>) -> Self {
        Element::new(bar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cosmic::iced::advanced::clipboard::{self, DndSource, DynIconSurface};
    use cosmic::iced::advanced::renderer::Headless;
    use cosmic::iced::clipboard::dnd::DndAction;
    use cosmic::iced::clipboard::mime::AsMimeTypes;
    use cosmic::iced::runtime::user_interface::{self, Cache, UserInterface};
    use cosmic::iced::{Font, Pixels, Point};
    use cosmic::widget::segmented_button::{InsertPosition, ReorderEvent};
    use mouse::Button::Left;
    use mouse::Event::{ButtonPressed, ButtonReleased, CursorMoved};

    /// Counts the drags that were started.
    #[derive(Default)]
    struct Drags(usize);

    impl Clipboard for Drags {
        fn read(&self, _: clipboard::Kind) -> Option<String> {
            None
        }

        fn write(&mut self, _: clipboard::Kind, _: String) {}

        fn start_dnd(
            &mut self,
            _internal: bool,
            _source: Option<DndSource>,
            _icon: Option<DynIconSurface>,
            _content: Box<dyn AsMimeTypes + Send + 'static>,
            _actions: DndAction,
        ) {
            self.0 += 1;
        }
    }

    struct Bar {
        nav: nav_bar::Model,
        renderer: Renderer,
        cache: Option<Cache>,
        drags: Drags,
        /// What the last event asked for.
        redraw: window::RedrawRequest,
    }

    const SIZE: Size = Size::new(200.0, 600.0);

    /// Two pages, playlists 0 to 2, and a button, in place of what was there.
    fn fill(nav: &mut nav_bar::Model) {
        nav.clear();
        for page in [Page::Songs, Page::Queue] {
            nav.insert().text("Page").data(page);
        }
        for id in 0..3 {
            nav.insert()
                .text("Playlist")
                .data(Page::Playlist(id))
                .divider_above(id == 0);
        }
        nav.insert().text("Button");
    }

    impl Bar {
        async fn new() -> Self {
            let mut nav = nav_bar::Model::default();
            fill(&mut nav);
            let renderer = Renderer::new(Font::default(), Pixels(14.0), Some("tiny-skia")).await;
            Self {
                nav,
                renderer: renderer.unwrap(),
                cache: Some(Cache::new()),
                drags: Drags::default(),
                redraw: window::RedrawRequest::Wait,
            }
        }

        /// The area that takes drops, and its ID.
        fn area(&mut self) -> (u128, Rectangle) {
            let cache = self.cache.take().unwrap();
            let view = view(&self.nav, None);
            let ui = UserInterface::build(view, SIZE, cache, &mut self.renderer);
            let areas = ui.dnd_rectangles(0, &self.renderer).into_rectangles();
            self.cache = Some(ui.into_cache());
            let [area] = &areas[..] else {
                panic!("one area, not {}", areas.len());
            };
            assert_eq!(area.mime_types, [MIME]);
            let bounds = &area.rectangle;
            let [x, y, width, height] =
                [bounds.x, bounds.y, bounds.width, bounds.height].map(|n| n as f32);
            let bounds = Rectangle::new(Point::new(x, y), Size::new(width, height));
            (area.id, bounds)
        }

        /// The middle of an entry.
        fn middle(&mut self, index: usize) -> f32 {
            let (_, area) = self.area();
            let spacing = f32::from(theme::spacing().space_xxs);
            let line = if index < 2 { 0.0 } else { spacing + 1.0 };
            area.y + 16.0 + index as f32 * (32.0 + spacing) + line
        }

        fn send(&mut self, event: Event, y: f32) -> Vec<Action<Message>> {
            let cache = self.cache.take().unwrap();
            let view = view(&self.nav, None);
            let mut ui = UserInterface::build(view, SIZE, cache, &mut self.renderer);
            let mut sent = Vec::new();
            let (state, _) = ui.update(
                &[event],
                mouse::Cursor::Available(Point::new(50.0, y)),
                &mut self.renderer,
                &mut self.drags,
                &mut sent,
            );
            self.redraw = match state {
                user_interface::State::Updated { redraw_request, .. } => redraw_request,
                user_interface::State::Outdated => window::RedrawRequest::NextFrame,
            };
            self.cache = Some(ui.into_cache());
            sent
        }

        fn mouse(&mut self, event: mouse::Event, y: f32) -> Vec<Action<Message>> {
            self.send(Event::Mouse(event), y)
        }

        fn moved(&mut self, y: f32) {
            let position = Point::new(50.0, y);
            self.mouse(CursorMoved { position }, y);
        }

        /// Drops what is being dragged, and returns what the bar makes of it.
        fn drop_at(&mut self, y: f32) -> Option<ReorderEvent> {
            let (id, _) = self.area();
            let mut sent = Vec::new();
            for offer in [
                OfferEvent::Motion {
                    x: 50.0,
                    y: f64::from(y),
                },
                OfferEvent::SelectedAction(DndAction::Move),
                OfferEvent::Drop,
                OfferEvent::Data {
                    data: vec![1],
                    mime_type: MIME.into(),
                },
            ] {
                sent.extend(self.send(Event::Dnd(DndEvent::Offer(Some(id), offer)), y));
            }
            match sent.pop() {
                Some(Action::App(Message::SidebarReordered(event))) => Some(event),
                _ => None,
            }
        }

        fn entry(&self, index: usize) -> nav_bar::Id {
            self.nav.iter().nth(index).unwrap()
        }
    }

    #[tokio::test]
    async fn only_playlists_are_dragged() {
        let mut bar = Bar::new().await;
        for (index, drags) in [(0, 0), (1, 0), (5, 0), (2, 1), (4, 1)] {
            bar.drags.0 = 0;
            let y = bar.middle(index);
            bar.moved(y);
            bar.mouse(ButtonPressed(Left), y);
            bar.moved(y + 3.0);
            assert_eq!(bar.drags.0, 0, "a small movement is a click");
            bar.moved(y + 12.0);
            assert_eq!(bar.drags.0, drags, "entry {index}");
            bar.mouse(ButtonReleased(Left), y + 12.0);
        }
    }

    #[tokio::test]
    async fn a_click_selects_and_starts_no_drag_later() {
        let mut bar = Bar::new().await;
        let y = bar.middle(3);
        bar.moved(y);
        bar.mouse(ButtonPressed(Left), y);
        let sent = bar.mouse(ButtonReleased(Left), y);
        let entry = bar.entry(3);
        assert!(
            matches!(sent[..], [Action::Cosmic(Shared::NavBar(id))] if id == entry),
            "{sent:?}"
        );
        bar.moved(y + 40.0);
        assert_eq!(bar.drags.0, 0);
    }

    #[tokio::test]
    async fn drops_go_to_the_nearest_playlist() {
        let mut bar = Bar::new().await;
        let gap = 16.0 + f32::from(theme::spacing().space_xxs) / 2.0;
        let (first, second, last) = (bar.middle(2), bar.middle(3), bar.middle(4));
        let (_, area) = bar.area();
        use InsertPosition::{After, Before};
        for (y, target, position) in [
            (first - 5.0, 2, Before),
            (first + 5.0, 2, After),
            // In the gap below the first, near either side of it.
            (first + gap - 1.0, 2, After),
            (second - gap + 1.0, 3, Before),
            // On other entries, and on the line above the playlists.
            (area.y, 2, Before),
            (first - gap - 2.0, 2, Before),
        ] {
            let from = last;
            bar.moved(from);
            bar.mouse(ButtonPressed(Left), from);
            bar.moved(from + 12.0);
            let expected = ReorderEvent {
                dragged: bar.entry(4),
                target: bar.entry(target),
                position,
            };
            assert_eq!(bar.drop_at(y), Some(expected), "at {y}");
        }

        bar.moved(first);
        bar.mouse(ButtonPressed(Left), first);
        bar.moved(first + 12.0);
        let bottom = area.y + area.height - 1.0;
        let expected = ReorderEvent {
            dragged: bar.entry(2),
            target: bar.entry(4),
            position: After,
        };
        assert_eq!(bar.drop_at(bottom), Some(expected));
    }

    #[tokio::test]
    async fn the_marker_is_drawn_again_on_the_same_entry() {
        let mut bar = Bar::new().await;
        let (id, _) = bar.area();
        let y = bar.middle(3);
        for y in [y - 5.0, y + 5.0] {
            let motion = OfferEvent::Motion {
                x: 50.0,
                y: f64::from(y),
            };
            bar.send(Event::Dnd(DndEvent::Offer(Some(id), motion)), y);
            assert_eq!(bar.redraw, window::RedrawRequest::NextFrame);
        }
    }

    #[tokio::test]
    async fn an_entry_that_was_replaced_is_not_dropped() {
        let mut bar = Bar::new().await;
        let (from, to) = (bar.middle(4), bar.middle(2));
        bar.moved(from);
        bar.mouse(ButtonPressed(Left), from);
        bar.moved(from + 12.0);
        assert_eq!(bar.drags.0, 1);
        fill(&mut bar.nav);
        assert_eq!(bar.drop_at(to), None);
    }
}
