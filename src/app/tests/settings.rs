// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn settings_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let start = || {
        let path = dir.path().to_owned();
        let file = cosmic_config::Config::with_custom_path(APP_ID, Config::VERSION, path);
        let flags = Flags {
            music_dir: dir.path().to_owned(),
            open: None,
        };
        App::new(Core::default(), flags, None, Some(file.unwrap())).0
    };
    let mut app = start();
    for message in [
        Message::SetVolume(0.2),
        Message::SetVolume(0.3),
        Message::SetVolumeWarning(true),
        Message::SetVolumeLimit(45),
        Message::ToggleShuffle,
        Message::CycleRepeat,
        Message::SetLyricsOnline(false),
        Message::Sort(SortKey::Title),
        Message::Sort(SortKey::Title),
    ] {
        _ = app.update(message);
    }
    // Superseded by the later changes.
    _ = app.update(Message::SaveSettings(1));
    assert_eq!(start().config, Config::default());
    _ = app.update(Message::SaveSettings(app.config_revision));
    let again = start();
    assert_eq!(again.config, app.config);
    assert_eq!(again.state.playback.volume, 0.3);
    assert!(again.state.volume_warning.on);
    assert_eq!(again.state.volume_warning.limit, 45);
    assert!(again.state.playback.shuffle && again.state.sort_descending);
    assert_eq!(again.state.playback.repeat, RepeatMode::All);
    assert!(!again.state.lyrics.online);
}
