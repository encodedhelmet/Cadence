# Warning about loud volume: plan

**Spec:** `docs/superpowers/specs/2026-12-28-volume-warning-design.md`

One pull request, branch `volume-warning`. The rules in `CLAUDE.md` apply. Tests first.

- `model.rs`: `VolumeWarning { on, limit }` in `State`, the limit in percent; `Playback::percent()`,
  0 while muted; `Dialog::LoudVolume(u8)` with the percentage aimed for. Compare whole percentages,
  as the slider's steps are not exact.
- `config.rs`: `volume_warning: bool`, `volume_limit: u8`. A limit out of range is clamped.
- `ui/seek_steps.rs` becomes `ui/slider_steps.rs`, and gives the slider's own message to `on_step`
  too, so that the volume slider can tell steps from dragging.
- Messages: `SetVolume` (dragging), `VolumeReleased`, `StepVolume`, `SetVolumeWarning`,
  `SetVolumeLimit`. The logic is in `app/volume.rs`.
- `ui/now_playing.rs`, `ui/settings.rs`, `ui/dialogs.rs`, the texts, `README.md`, `CLAUDE.md`.

Tests, in `app/tests/volume.rs`: off by default; holding, confirming and cancelling; asking only on
release; dragging back; free movement above, and asking again; steps; muted; limits that are not
exact in binary; start above and below the limit; settings kept.

Then look at it with the `ui-test` skill at 360, 700, 860 and 1100 px.
