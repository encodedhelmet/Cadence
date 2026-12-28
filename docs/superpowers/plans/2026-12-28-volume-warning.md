# Warning about loud volume: plan

**Spec:** `docs/superpowers/specs/2026-12-28-volume-warning-design.md`

One pull request, branch `volume-warning`. The rules in `CLAUDE.md` apply. Tests first.

- `model.rs`: `VolumeWarning { on, limit }` in `State`, the limit in percent; `Playback::percent()`,
  0 while muted; `Dialog::LoudVolume(u8)` with the percentage aimed for. Compare whole percentages,
  as the slider's steps are not exact.
- `config.rs`: `volume_warning: bool`, `volume_limit: u8`. A limit out of range is clamped.
- Messages: `SetVolume`, `SetVolumeWarning`, `SetVolumeLimit`. The logic is in `app/volume.rs`.
- The volume slider is reset while the dialog is open, so that it does not stay dragged.
- `ui/now_playing.rs`, `ui/settings.rs`, `ui/dialogs.rs`, the texts, `README.md`, `CLAUDE.md`.

Tests, in `app/tests/volume.rs`: off by default; holding, confirming and cancelling; asking at
once; letting go of the slider; free movement above, and asking again; muted; limits that are not
exact in binary; start above and below the limit; settings kept.

Then look at it with the `ui-test` skill at 360, 700, 860 and 1100 px.
