# Warning about loud volume

Approved by the user on 2026-12-28.

## Why

The user wants to be asked before the volume goes past a level that could damage hearing, and to see
how high the volume is.

## What it does

- Settings get a "Volume" section: "Warn about loud volume", off by default, and while that is on
  "Warn above", 60% by default, from 10% to 95% in steps of 5.
- Raising the volume from the limit or below to above it stops at the limit and asks
  whether to go past it, naming the limit. "Raise" goes to the level the slider was
  moved to; "Cancel" and Escape stay at the limit.
- It asks at once, even while the mouse button is still held. That ends the drag.
- Above the limit, after agreeing, the volume moves freely. It asks again after it was at the limit
  or below. Lowering never asks, nor does unmuting. Raising from muted counts as raising from 0.
- While the warning is on, Cadence starts at the limit if the volume was above it. A lower volume is
  kept.
- The percentage is always shown beside the slider: 0% while muted.
  The volume and the buttons beside it take the width they need, so in a narrower single-row bar the
  transport is not quite in the middle.

## Not included

The volume of the system or the loudness at the ear. A slider in windows narrower than 860 px.

## Approaches

- *Raise the volume and only inform*: fewer clicks, but the loud part is heard first. Rejected by the
  user.
- *Hold, and ask on release*: built first, but the user wants to be asked at once.
- *Hold and ask in the middle of dragging*: chosen. A modal dialog takes the release of the mouse
  button from the slider, which would keep following the pointer, so the slider is reset.
