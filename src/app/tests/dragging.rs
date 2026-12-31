// SPDX-License-Identifier: GPL-3.0-only

//! Dragging tracks in the real page, with everything that the pointer and the page do to each other.

use super::*;
use crate::model::{PlaylistId, Track};
use cosmic::iced::advanced::widget::Id;
use cosmic::iced::advanced::widget::operation::{Operation, Scrollable};
use cosmic::iced::keyboard::key::{Code, Physical};
use cosmic::iced::runtime::{self, task::into_stream};
use cosmic::iced::{Rectangle, Vector, futures::FutureExt, futures::StreamExt};
use mouse::Button::{Left, Right};
use mouse::Event::{ButtonPressed, ButtonReleased, CursorLeft, CursorMoved, WheelScrolled};

const SIZE: Size = Size::new(700.0, 500.0);
/// The height of a row in a window of this size.
const ROW: f32 = 40.0;

/// Finds the list of tracks.
#[derive(Default)]
struct FindList {
    /// What is in view, and all of it, for the offset.
    found: Option<(Rectangle, Rectangle, Vector)>,
}

impl Operation for FindList {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        offset: Vector,
        _state: &mut dyn Scrollable,
    ) {
        self.found = Some((bounds, content, offset));
    }
}

/// The page in a window, run the way that iced and libcosmic do.
struct Window {
    f: Fixture,
    playlist: PlaylistId,
    renderer: Renderer,
    cache: Option<Cache>,
    pointer: Point,
    now: Instant,
}

impl Window {
    /// Opens a playlist of these tracks, one letter each. Those that are not files are missing.
    async fn new(files: &str, tracks: &str) -> Self {
        let f = Fixture::new(files);
        let tracks = tracks.chars().map(|name| f.id(&name.to_string()));
        let tracks = tracks.collect();
        Self::with(f, tracks).await
    }

    async fn with(f: Fixture, tracks: Vec<TrackId>) -> Self {
        let renderer = Renderer::new(Font::default(), Pixels(14.0), Some("tiny-skia")).await;
        let mut window = Self {
            f,
            playlist: 0,
            renderer: renderer.unwrap(),
            cache: Some(Cache::new()),
            pointer: Point::ORIGIN,
            now: Instant::now(),
        };
        // Coming from another page, which leaves its state behind.
        window.frames(2);
        let f = &mut window.f;
        f.send(Message::NewPlaylistDialog(tracks));
        f.send(Message::DialogText("Mix".into()));
        f.send(Message::DialogConfirm);
        window.playlist = f.app.state.playlists[0].id;
        f.send(Message::Open(Page::Playlist(window.playlist)));
        // The first frame builds the rows.
        window.frames(2);
        window
    }

    fn with_page<T>(
        &mut self,
        run: impl FnOnce(&mut UserInterface<'_, Message, cosmic::Theme, Renderer>, &mut Renderer) -> T,
    ) -> T {
        let page = ui::content(&self.f.app.state);
        let cache = self.cache.take().unwrap();
        let mut page = UserInterface::build(page, SIZE, cache, &mut self.renderer);
        let result = run(&mut page, &mut self.renderer);
        self.cache = Some(page.into_cache());
        result
    }

    /// Delivers what has come since the last frame, all with the pointer where it is now.
    fn deliver(&mut self, events: &[Event]) {
        let mut messages = Vec::new();
        let cursor = mouse::Cursor::Available(self.pointer);
        let statuses = self.with_page(|page, renderer| {
            let clipboard = &mut clipboard::Null;
            let (_, statuses) = page.update(events, cursor, renderer, clipboard, &mut messages);
            statuses
        });
        let held =
            |event: &Event| held(event.clone(), event::Status::Ignored, window::Id::unique());
        messages.extend(events.iter().filter_map(held));
        for message in messages {
            let task = self.f.app.update(message);
            self.run(task);
        }
        let escape = Key::Named(Named::Escape);
        for (event, status) in events.iter().zip(statuses) {
            if status == event::Status::Ignored
                && matches!(event, Event::Keyboard(keyboard::Event::KeyPressed { key, .. }) if *key == escape)
            {
                _ = self.f.app.on_escape();
            }
        }
    }

    /// Does what a task asks of the page. Slow work is not waited for.
    fn run(&mut self, task: Task<Message>) {
        let Some(mut actions) = into_stream(task) else {
            return;
        };
        while let Some(Some(action)) = actions.next().now_or_never() {
            if let runtime::Action::Widget(mut operation) = action {
                self.operate(operation.as_mut());
            }
        }
    }

    fn operate(&mut self, operation: &mut dyn Operation) {
        self.with_page(|page, renderer| page.operate(renderer, operation));
    }

    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.now += Duration::from_millis(16);
            let redraw = window::Event::RedrawRequested(self.now);
            self.deliver(&[Event::Window(redraw)]);
        }
    }

    fn send(&mut self, event: Event) {
        self.deliver(&[event]);
        self.frames(1);
    }

    fn mouse(&mut self, event: mouse::Event) {
        self.send(Event::Mouse(event));
    }

    fn move_to(&mut self, position: Point) {
        self.pointer = position;
        self.mouse(CursorMoved { position });
    }

    fn escape(&mut self) {
        let key = Key::Named(Named::Escape);
        self.send(Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Code(Code::Escape),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::empty(),
            text: None,
            repeat: false,
        }));
    }

    /// What is in view of the list, how far it is scrolled, and the height of a row.
    fn list(&mut self) -> (Rectangle, f32, f32) {
        let mut list = FindList::default();
        self.operate(&mut list);
        let (bounds, content, offset) = list.found.unwrap();
        // A list lower than the view is said to be as high as that.
        let rows = self.f.app.state.rows.len() as f32 * ROW;
        assert_eq!(content.height, rows.max(bounds.height));
        (bounds, offset.y, ROW)
    }

    /// A place on a row, where 0.0 is its top and 1.0 its bottom.
    fn on_row(&mut self, row: usize, part: f32) -> Point {
        let (bounds, scrolled, height) = self.list();
        let y = bounds.y - scrolled + (row as f32 + part) * height;
        Point::new(bounds.x + 100.0, y)
    }

    fn press(&mut self, row: usize) {
        let position = self.on_row(row, 0.5);
        self.move_to(position);
        self.mouse(ButtonPressed(Left));
    }

    /// Takes the pressed row to the space above another. One past the last is the end.
    fn drag_above(&mut self, row: usize) {
        let position = self.on_row(row, -0.2);
        self.move_to(position);
    }

    fn release(&mut self) {
        self.mouse(ButtonReleased(Left));
    }

    fn drag(&mut self, row: usize, above: usize) {
        self.press(row);
        self.drag_above(above);
        self.release();
    }

    fn select(&mut self, rows: &[usize]) {
        self.f.send(Message::ClearSelection);
        for row in rows {
            self.f.send(Message::SelectRow(*row));
        }
    }

    fn selected(&self) -> Vec<usize> {
        self.f.app.state.selection.iter().collect()
    }

    /// The playlist as it is in the file.
    fn saved(&self) -> String {
        let dir = self.f.dir.path();
        let places = Places {
            music: dir.to_owned(),
            home: None,
        };
        let mut store = Store::new(dir.join("playlists.json"), places);
        let tracks = &store.load().unwrap()[0].tracks;
        let names = tracks.iter().filter_map(|path| path.file_stem());
        names.map(|name| name.to_string_lossy()).collect()
    }

    fn assert_silent(&self) {
        assert_eq!(self.f.current(), "", "nothing was played");
    }
}

#[tokio::test]
async fn a_click_that_hardly_moves_still_plays() {
    let mut w = Window::new("abcd", "abcd").await;
    w.press(1);
    w.move_to(w.pointer + Vector::new(3.0, 5.0));
    w.release();
    assert_eq!((w.f.current(), w.saved()), ("b".into(), "abcd".into()));
    w.press(2);
    w.release();
    assert_eq!(w.f.current(), "c");
}

#[tokio::test]
async fn rows_are_dragged_and_not_played() {
    let mut w = Window::new("abcde", "abcde").await;
    for (row, above, expected) in [
        (1, 0, "bacde"),
        (0, 2, "abcde"),
        (0, 5, "bcdea"),
        (4, 0, "abcde"),
        (2, 4, "abdce"),
        // To where they are.
        (2, 2, "abdce"),
        (2, 3, "abdce"),
        (4, 5, "abdce"),
        (0, 0, "abdce"),
    ] {
        w.drag(row, above);
        assert_eq!(w.f.rows(), expected, "{row} above {above}");
        assert_eq!(w.saved(), expected);
        assert!(w.selected().is_empty());
        w.assert_silent();
    }
    // There and back is no click either.
    w.press(1);
    w.drag_above(4);
    let back = w.on_row(1, 0.5);
    w.move_to(back);
    w.release();
    w.assert_silent();
    assert_eq!(w.f.rows(), "abdce");
    // What follows is one.
    w.press(1);
    w.release();
    assert_eq!(w.f.current(), "b");
}

#[tokio::test]
async fn the_row_that_was_pressed_is_dragged_even_if_the_window_lags() {
    let mut w = Window::new("abcde", "abcde").await;
    let [start, end] = [w.on_row(1, 0.5), w.on_row(4, -0.2)];
    let moved = |position| Event::Mouse(CursorMoved { position });
    w.pointer = end;
    w.deliver(&[moved(start), Event::Mouse(ButtonPressed(Left)), moved(end)]);
    w.frames(1);
    w.release();
    assert_eq!(w.saved(), "acdbe");
    // All of it at once, ending where the row was.
    let [start, end] = [w.on_row(4, 0.5), w.on_row(0, 0.1)];
    w.pointer = end;
    w.deliver(&[
        moved(start),
        Event::Mouse(ButtonPressed(Left)),
        moved(end),
        Event::Mouse(ButtonReleased(Left)),
    ]);
    assert_eq!(w.saved(), "eacdb");
    w.assert_silent();
}

#[tokio::test]
async fn missing_files_and_duplicates_are_dragged() {
    let mut w = Window::new("ab", "axbab").await;
    w.drag(1, 5);
    assert_eq!(w.saved(), "ababx");
    w.drag(4, 0);
    assert_eq!(w.saved(), "xabab");
    w.drag(3, 1);
    assert_eq!(w.saved(), "xaabb");
    w.assert_silent();
}

#[tokio::test]
async fn a_selected_row_takes_the_others_along() {
    let mut w = Window::new("abcdef", "abcdef").await;
    w.select(&[0, 2, 5]);
    w.drag(2, 4);
    assert_eq!((w.saved(), w.selected()), ("bdacfe".into(), vec![2, 3, 4]));
    // Dropped inside of what moves.
    w.drag(4, 3);
    assert_eq!((w.saved(), w.selected()), ("bdacfe".into(), vec![2, 3, 4]));
    // Another row moves by itself, and then the selection does not fit any more.
    w.drag(5, 0);
    assert_eq!((w.saved(), w.selected()), ("ebdacf".into(), vec![]));
    w.assert_silent();
}

#[tokio::test]
async fn escape_ends_a_drag_and_keeps_the_selection() {
    let mut w = Window::new("abcd", "abcd").await;
    w.select(&[0, 1]);
    for row in [0, 3] {
        w.press(row);
        w.drag_above(2);
        w.escape();
        // The key may repeat.
        w.escape();
        w.drag_above(4);
        w.release();
        assert_eq!((w.saved(), w.selected()), ("abcd".into(), vec![0, 1]));
        w.assert_silent();
    }
    w.escape();
    assert!(w.selected().is_empty(), "there is no drag now");
    w.drag(0, 2);
    assert_eq!(w.saved(), "bacd");
}

#[tokio::test]
async fn drags_end_without_a_release() {
    for end in [
        Event::Mouse(CursorLeft),
        Event::Window(window::Event::Unfocused),
    ] {
        let mut w = Window::new("abcd", "abcd").await;
        w.select(&[0]);
        w.press(1);
        w.drag_above(3);
        w.send(end);
        w.drag_above(4);
        w.release();
        assert_eq!(w.saved(), "abcd");
        w.assert_silent();
        w.escape();
        assert!(w.selected().is_empty());
        w.drag(0, 2);
        assert_eq!(w.saved(), "bacd");
    }
}

#[tokio::test]
async fn a_release_beside_the_list_moves_nothing_but_above_and_below_does() {
    let mut w = Window::new("abcd", "abcd").await;
    for x in [-50.0, SIZE.width + 50.0] {
        w.press(1);
        let y = w.on_row(4, 0.0).y;
        w.move_to(Point::new(x, y));
        w.release();
        assert_eq!(w.saved(), "abcd");
    }
    for (y, expected) in [(-90.0, "bacd"), (SIZE.height + 90.0, "bcda")] {
        w.press(1);
        w.move_to(Point::new(200.0, y));
        w.release();
        assert_eq!(w.saved(), expected);
    }
    w.assert_silent();
}

#[tokio::test]
async fn other_presses_do_not_drag() {
    let mut w = Window::new("abcd", "abcd").await;
    // On the menu button.
    let (bounds, ..) = w.list();
    let y = w.on_row(0, 0.5).y;
    w.move_to(Point::new(bounds.x + bounds.width - 20.0 - 24.0, y));
    w.mouse(ButtonPressed(Left));
    w.drag_above(3);
    w.release();
    assert_eq!(w.saved(), "abcd");
    w.escape();

    // With a key held, they select.
    for modifiers in [Modifiers::CTRL, Modifiers::SHIFT] {
        w.f.send(Message::ModifiersChanged(modifiers));
        w.drag(0, 3);
        assert_eq!(w.saved(), "abcd");
    }
    w.f.send(Message::ModifiersChanged(Modifiers::empty()));

    // Another button during a drag opens no menu, and ends nothing.
    w.press(0);
    w.drag_above(3);
    w.mouse(ButtonPressed(Right));
    w.mouse(ButtonReleased(Right));
    w.release();
    assert_eq!(w.saved(), "bcad");
    w.drag(0, 3);
    assert_eq!(w.saved(), "cabd", "no menu is in the way");
    w.assert_silent();
}

#[tokio::test]
async fn drags_end_when_the_rows_change() {
    let mut w = Window::new("abcd", "abcd").await;
    let id = w.playlist;
    let library = library::scan(w.f.dir.path());
    // A scan that finds the same does not matter.
    w.press(0);
    w.drag_above(2);
    w.f.send(Message::LibraryLoaded(0, library));
    w.release();
    assert_eq!(w.saved(), "bacd");
    for (change, expected) in [
        (Message::RemoveFromPlaylist(id, 3), "bac"),
        (Message::MoveInPlaylist(id, 0, 1), "abc"),
        (Message::Search("b".into()), "abc"),
        (Message::ToggleSearch, "abc"),
        (Message::Open(Page::Playlist(id)), "abc"),
        (Message::Open(Page::Songs), "abc"),
    ] {
        let case = format!("{change:?}");
        w.press(0);
        w.drag_above(2);
        w.f.send(change);
        w.frames(1);
        w.release();
        assert_eq!(w.saved(), expected, "{case}");
        w.assert_silent();
        if !w.f.app.state.search.is_empty() {
            continue;
        }
        w.f.send(Message::Open(Page::Playlist(id)));
        w.frames(2);
    }
}

#[tokio::test]
async fn only_playlists_that_are_not_searched_are_arranged() {
    let mut w = Window::new("abc", "abac").await;
    w.f.send(Message::PlayRow(0));
    for (change, rows) in [
        (Message::Search("a".into()), "aa"),
        (Message::Open(Page::Queue), "abac"),
        (Message::Open(Page::Songs), "abc"),
    ] {
        w.f.send(change);
        w.frames(2);
        assert_eq!(w.f.rows(), rows);
        w.drag(0, 2);
        assert_eq!((w.f.rows(), w.saved()), (rows.into(), "abac".into()));
        assert_eq!(w.f.current(), "a");
    }
}

#[tokio::test]
async fn the_list_scrolls_while_the_pointer_rests_at_its_edge() {
    let tracks = "abcdefghijklmnopqrstuvwxyz";
    let mut w = Window::new("ab", tracks).await;
    let (bounds, _, height) = w.list();
    let end = 26.0 * height - bounds.height;
    assert!(end > 5.0 * height, "far enough for the row to be gone");
    let below = Point::new(200.0, bounds.y + bounds.height - 2.0);
    let above = Point::new(200.0, bounds.y + 2.0);

    w.press(1);
    w.move_to(below);
    w.frames(20);
    let (_, scrolled, _) = w.list();
    assert!(scrolled > 0.0 && scrolled < end, "{scrolled}");
    // Away from the edge, it stops.
    w.move_to(Point::new(200.0, bounds.center_y()));
    let (_, scrolled, _) = w.list();
    w.frames(20);
    assert_eq!(w.list().1, scrolled);
    w.move_to(below);
    w.frames(1000);
    assert!((w.list().1 - end).abs() < 1.0, "at the end");
    w.release();
    let expected = "acdefghijklmnopqrstuvwxyzb";
    assert_eq!(w.saved(), expected);
    w.frames(20);

    // Back up, with the wheel for a part of the way.
    w.press(25);
    w.move_to(above);
    let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: height };
    let (_, before, _) = w.list();
    w.mouse(WheelScrolled { delta });
    assert!(w.list().1 <= before - height);
    w.frames(1000);
    assert_eq!(w.list().1, 0.0);
    w.release();
    assert_eq!(w.saved(), "bacdefghijklmnopqrstuvwxyz");

    // No longer after the drag, or without one.
    w.press(0);
    w.move_to(below);
    w.escape();
    let (_, scrolled, _) = w.list();
    w.frames(20);
    w.release();
    w.frames(20);
    assert_eq!(w.list().1, scrolled);
    w.assert_silent();
}

#[tokio::test]
async fn rows_are_dragged_in_a_scrolled_list() {
    let mut w = Window::new("ab", "abcdefghijklmnopqrstuvwxyz").await;
    let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: -330.0 };
    w.press(0);
    w.release();
    w.mouse(WheelScrolled { delta });
    w.frames(2);
    assert_eq!(w.list().1, 330.0);
    w.drag(12, 14);
    assert_eq!(w.saved(), "abcdefghijklnmopqrstuvwxyz");
}

#[tokio::test]
async fn thousands_of_tracks_are_dragged_at_once() {
    let f = Fixture::new("a");
    let id = |i: usize| -> TrackId { f.dir.path().join(format!("{i}.wav")).into() };
    let tracks: Vec<TrackId> = (0..10_000).map(id).collect();
    let mut w = Window::with(f, tracks.clone()).await;
    w.f.send(Message::SelectAll);
    // All but the third.
    w.f.send(Message::SelectRow(2));
    w.drag(0, 4);
    let names = |w: &Window| -> Vec<String> {
        let rows = w.f.app.state.rows.iter();
        rows.map(|row| row.track.display_title()).collect()
    };
    let title = |i: usize| Track::untagged(&tracks[i]).display_title();
    // The third is above the space that the others went to.
    let expected: Vec<String> = [2, 0, 1].into_iter().chain(3..10_000).map(title).collect();
    assert!(names(&w) == expected);
    assert_eq!(w.selected().len(), 9_999);
    assert!(!w.f.app.state.selection.contains(0));
}
