// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::app::instance::OPEN_FOLDER;
use cosmic::app::CosmicFlags;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

/// What a running instance receives from one started with these flags.
fn sent(flags: &Flags) -> dbus_activation::Message {
    let args = flags.args().into_iter().map(Into::into).collect();
    request(match flags.action() {
        Some(action) => dbus_activation::Details::ActivateAction {
            action: action.to_string(),
            args,
        },
        None => dbus_activation::Details::Activate,
    })
}

fn request(msg: dbus_activation::Details) -> dbus_activation::Message {
    dbus_activation::Message {
        activation_token: None,
        desktop_startup_id: None,
        msg,
    }
}

fn open(f: &mut Fixture, dir: &Path) {
    _ = f.app.dbus_activation(sent(&Flags::open(dir.to_owned())));
}

/// Delivers the result of the scan with this number.
fn scanned(f: &mut Fixture, request: u64, dir: &Path) {
    f.send(Message::LibraryLoaded(request, library::scan(dir)));
}

#[test]
fn opens_the_folder_another_instance_was_given() {
    let mut f = Fixture::new("ab");
    let other = Fixture::new("cd");
    f.send(Message::PlayRow(0));
    f.send(Message::Open(Page::Artist("x".into())));
    open(&mut f, other.dir.path());
    assert_eq!(f.app.state.music_dir, other.dir.path());
    assert_eq!(f.app.state.scan, ScanStatus::Scanning);
    assert!(f.app.state.library.is_empty());
    scanned(&mut f, 1, other.dir.path());
    assert_eq!((f.rows(), &f.app.state.page), ("cd".into(), &Page::Songs));

    // The music goes on, although it is not in the library any more.
    assert_eq!((f.current(), f.status()), ("a".into(), PlayStatus::Playing));
    f.send(Message::Open(Page::Queue));
    assert_eq!(f.rows(), "ab");
    assert!(f.app.state.rows.iter().all(|row| !row.available));
    f.end_track();
    assert_eq!((f.current(), f.status()), ("b".into(), PlayStatus::Playing));
}

#[test]
fn only_the_latest_scan_counts() {
    let mut f = Fixture::new("ab");
    let old = f.dir.path().to_owned();
    let other = Fixture::new("cd");
    f.send(Message::Rescan);
    open(&mut f, other.dir.path());
    scanned(&mut f, 1, &old);
    assert_eq!(f.app.state.scan, ScanStatus::Scanning);
    assert_eq!(f.rows(), "");
    scanned(&mut f, 2, other.dir.path());
    assert_eq!(f.rows(), "cd");
    scanned(&mut f, 1, &old);
    assert_eq!(f.rows(), "cd");
}

#[test]
fn opening_the_same_folder_scans_it_again() {
    let mut f = Fixture::new("ab");
    let dir = f.dir.path().to_owned();
    f.send(Message::Search("a".into()));
    open(&mut f, &dir.join(""));
    assert_eq!(f.app.state.scan, ScanStatus::Scanning);
    assert_eq!((f.rows(), f.app.scan_request), ("a".into(), 1));
    // That scan is good enough.
    open(&mut f, &dir);
    assert_eq!(f.app.scan_request, 1);
}

#[test]
fn a_folder_that_cannot_be_opened_replaces_the_library() {
    let mut f = Fixture::new("ab");
    let old = f.dir.path().to_owned();
    let gone = old.join("gone");
    f.send(Message::PlayRow(0));
    open(&mut f, &gone);
    scanned(&mut f, 1, &gone);
    assert!(matches!(&f.app.state.scan, ScanStatus::Failed(why) if why.contains("gone")));
    assert!(f.app.state.library.is_empty() && f.app.state.rows.is_empty());
    assert_eq!((f.current(), f.status()), ("a".into(), PlayStatus::Playing));
    open(&mut f, &old);
    scanned(&mut f, 2, &old);
    assert_eq!(f.rows(), "ab");
}

#[test]
fn requests_name_the_exact_folder() {
    for name in [
        b"/m\xff/100% #1 \xc3\xa9".as_slice(),
        b"/a/%41",
        b"/a/../b",
        b"/a\n",
    ] {
        let dir = PathBuf::from(OsString::from_vec(name.to_vec()));
        let message = sent(&Flags::open(dir.clone()));
        assert_eq!(folder_to_open(&message.msg), Some(dir));
    }
}

#[test]
fn other_requests_change_nothing() {
    use dbus_activation::Details;
    let mut f = Fixture::new("ab");
    let action = |action: &str, args: &[&str]| Details::ActivateAction {
        action: action.into(),
        args: args.iter().map(ToString::to_string).collect(),
    };
    let without_folder = Flags {
        music_dir: "/default".into(),
        open: None,
    };
    for message in [
        sent(&without_folder),
        request(Details::Open { url: Vec::new() }),
        request(action("quit", &["/a"])),
        request(action(OPEN_FOLDER, &[])),
        request(action(OPEN_FOLDER, &[""])),
        request(action(OPEN_FOLDER, &["a"])),
        request(action(OPEN_FOLDER, &["%", "/a"])),
    ] {
        _ = f.app.dbus_activation(message);
        assert_eq!(f.app.state.music_dir, f.dir.path());
        assert_eq!((f.rows(), f.app.scan_request), ("ab".into(), 0));
    }
    // No such folder can exist.
    _ = f
        .app
        .dbus_activation(request(action(OPEN_FOLDER, &["/a%00"])));
    scanned(&mut f, 1, Path::new("/a\0"));
    assert!(matches!(f.app.state.scan, ScanStatus::Failed(_)));
}
