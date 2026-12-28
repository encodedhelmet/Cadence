// SPDX-License-Identifier: GPL-3.0-only

use super::*;

/// At 30%, with the warning on.
fn fixture() -> Fixture {
    let mut f = Fixture::new("a");
    f.send(Message::SetVolume(0.3));
    f.send(Message::SetVolumeWarning(true));
    f
}

fn drag(f: &mut Fixture, volume: f64) {
    f.send(Message::SetVolume(volume));
    f.send(Message::VolumeReleased);
}

fn volume(f: &Fixture) -> u8 {
    f.app.state.playback.percent()
}

fn asked(f: &Fixture) -> Option<u8> {
    match f.app.state.dialog {
        Some(Dialog::LoudVolume(wanted)) => Some(wanted),
        _ => None,
    }
}

#[test]
fn does_not_ask_by_default() {
    let mut f = Fixture::new("a");
    assert_eq!(f.app.state.volume_warning.limit, 60);
    drag(&mut f, 0.3);
    drag(&mut f, 1.0);
    assert_eq!((volume(&f), asked(&f)), (100, None));
}

#[test]
fn holds_the_volume_until_the_user_agrees() {
    let mut f = fixture();
    drag(&mut f, 0.6);
    assert_eq!((volume(&f), asked(&f)), (60, None));
    drag(&mut f, 0.85);
    assert_eq!((volume(&f), asked(&f)), (60, Some(85)));
    f.send(Message::DialogCancel);
    assert_eq!((volume(&f), asked(&f)), (60, None));
    drag(&mut f, 0.85);
    f.send(Message::DialogConfirm);
    assert_eq!((volume(&f), asked(&f)), (85, None));
}

#[test]
fn asks_once_the_slider_is_released() {
    let mut f = fixture();
    f.send(Message::SetVolume(0.7));
    f.send(Message::SetVolume(0.9));
    assert_eq!((volume(&f), asked(&f)), (60, None));
    f.send(Message::VolumeReleased);
    assert_eq!(asked(&f), Some(90));
    f.send(Message::DialogCancel);

    f.send(Message::SetVolume(0.9));
    drag(&mut f, 0.5);
    assert_eq!((volume(&f), asked(&f)), (50, None));
}

#[test]
fn moves_freely_above_the_limit() {
    let mut f = fixture();
    drag(&mut f, 0.7);
    f.send(Message::DialogConfirm);
    for level in [0.9, 0.65, 0.8, 0.4] {
        drag(&mut f, level);
        assert_eq!((volume(&f), asked(&f)), (percent(level), None));
    }
    drag(&mut f, 0.8);
    assert_eq!((volume(&f), asked(&f)), (60, Some(80)));
}

#[test]
fn asks_at_once_for_steps() {
    let mut f = fixture();
    f.send(Message::StepVolume(0.6));
    assert_eq!(asked(&f), None);
    f.send(Message::StepVolume(0.61));
    assert_eq!((volume(&f), asked(&f)), (60, Some(61)));
}

#[test]
fn muting_counts_as_silence() {
    let mut f = fixture();
    drag(&mut f, 0.8);
    f.send(Message::DialogConfirm);
    f.send(Message::ToggleMute);
    assert_eq!(volume(&f), 0);
    f.send(Message::ToggleMute);
    assert_eq!((volume(&f), asked(&f)), (80, None));
    f.send(Message::ToggleMute);
    drag(&mut f, 0.9);
    assert_eq!((volume(&f), asked(&f)), (60, Some(90)));
}

#[test]
fn every_limit_can_be_reached() {
    let mut f = fixture();
    for limit in (10..=95).step_by(5) {
        f.send(Message::SetVolumeLimit(limit));
        drag(&mut f, 0.0);
        // As the slider calculates it.
        drag(&mut f, f64::from(limit) * 0.01);
        assert_eq!((volume(&f), asked(&f)), (limit, None));
        drag(&mut f, f64::from(limit + 1) * 0.01);
        assert_eq!((volume(&f), asked(&f)), (limit, Some(limit + 1)));
        f.send(Message::DialogCancel);
    }
}

#[test]
fn starts_no_louder_than_the_limit() {
    let start = |on, limit, volume| {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_owned();
        let file = cosmic_config::Config::with_custom_path(APP_ID, Config::VERSION, path).unwrap();
        let config = Config {
            volume,
            volume_warning: on,
            volume_limit: limit,
            ..Config::default()
        };
        config.write_entry(&file).unwrap();
        let flags = Flags {
            music_dir: dir.path().to_owned(),
            open: None,
        };
        let app = App::new(Core::default(), flags, None, Some(file)).0;
        assert_eq!(app.state.volume_warning.on, on);
        app.state.playback.percent()
    };
    assert_eq!(start(true, 60, 0.8), 60);
    assert_eq!(start(true, 40, 0.8), 40);
    assert_eq!(start(true, 60, 0.3), 30);
    assert_eq!(start(false, 60, 0.8), 80);
    // Not a limit that the settings offer.
    assert_eq!(start(true, 0, 0.8), 10);
}
