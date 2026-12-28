// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::backup::Restored;

fn restored(f: &Fixture) -> Restored {
    let tracks = ["b", "a"].map(|name| f.id(name).to_path_buf());
    Restored {
        config: Config {
            volume: 0.9,
            volume_limit: 45,
            repeat: RepeatMode::All,
            sort: SortKey::Title,
            sort_descending: true,
            lyrics_online: false,
            ..Config::default()
        },
        playlists: vec![("Mix".into(), tracks.into())],
        copied: 0,
        extras: 0,
        failed: 0,
    }
}

#[test]
fn a_backup_is_added_to_what_there_is() {
    let mut f = Fixture::new("ab");
    f.send(Message::SetVolume(0.3));
    f.send(Message::NewPlaylistDialog(vec![f.id("a")]));
    f.send(Message::DialogText("Mix".into()));
    f.send(Message::DialogConfirm);

    f.send(Message::ImportBackupDialog);
    f.send(Message::DialogConfirm);
    assert!(f.app.state.backup_running && f.app.state.dialog.is_none());
    f.send(Message::BackupImported(Ok(Some(restored(&f)))));
    assert!(!f.app.state.backup_running);
    let names = |f: &Fixture| {
        let all = f.app.state.playlists.iter();
        all.map(|p| p.name.clone()).collect::<Vec<_>>()
    };
    assert_eq!(names(&f), ["Mix", "Mix (2)"]);
    assert_eq!(f.app.state.playlists[0].tracks.len(), 1);
    assert_eq!(f.rows(), "ba");
    assert_eq!(f.app.state.playback.repeat, RepeatMode::All);
    assert_eq!(f.app.state.volume_warning.limit, 45);
    assert!(!f.app.state.lyrics.online);
    assert_eq!(f.app.state.playback.volume, 0.3, "never louder");
    assert_eq!(f.app.config.volume, 0.3);
    assert!(f.app.config_unsaved);

    let again = Fixture::start(f.dir.path());
    assert_eq!(again.state.playlists, f.app.state.playlists);
}

#[test]
fn an_imported_playlist_is_not_added_twice() {
    let mut f = Fixture::new("ab");
    for _ in 0..2 {
        f.send(Message::BackupImported(Ok(Some(restored(&f)))));
    }
    assert_eq!(f.app.state.playlists.len(), 1);
}

#[test]
fn new_songs_are_looked_for() {
    let mut f = Fixture::new("a");
    let request = f.app.scan_request;
    f.send(Message::BackupImported(Ok(Some(restored(&f)))));
    assert_eq!(f.app.scan_request, request);
    f.send(Message::BackupImported(Ok(Some(Restored {
        copied: 1,
        ..restored(&f)
    }))));
    assert_eq!(f.app.scan_request, request + 1);
}

#[test]
fn one_backup_at_a_time() {
    let mut f = Fixture::new("a");
    f.send(Message::ExportBackupDialog);
    f.send(Message::DialogBackupMusic(true));
    assert_eq!(f.app.state.dialog, Some(Dialog::ExportBackup(true)));
    f.send(Message::DialogConfirm);
    assert!(f.app.state.backup_running);
    f.send(Message::ImportBackupDialog);
    assert!(f.app.state.dialog.is_none());
    let before = f.app.config.clone();
    f.send(Message::BackupExported(Err("no".into())));
    assert!(!f.app.state.backup_running);
    f.send(Message::BackupImported(Ok(None)));
    f.send(Message::BackupImported(Err("no".into())));
    assert_eq!(f.app.config, before);
}

#[test]
fn exporting_waits_for_the_scan() {
    let mut f = Fixture::new("a");
    f.send(Message::Rescan);
    f.send(Message::ExportBackupDialog);
    assert!(f.app.state.dialog.is_none());
    let request = f.app.scan_request;
    let tracks = library::scan(f.dir.path());
    f.send(Message::LibraryLoaded(request, tracks));
    f.send(Message::ExportBackupDialog);
    assert!(f.app.state.dialog.is_some());
}
