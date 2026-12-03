# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

Nothing yet — the next release will be listed here.

## [0.5.0] - 2026-12-03

### Added

- Middle mouse button option in the mouse button card.
- Live stat tiles under the power control: total clicks with thousands
  separators (`clicker::format_count`) and the measured CPS.
- Regenerated app icons: multi-size `assets/autoclicker.ico` (16–256 px) and
  `assets/autoclicker-logo.png` redrawn around the new indigo cursor mark.

### Changed

- Redesigned the whole UI from scratch: a dark indigo theme with a painted
  header (app mark, version, colored status pill), three section cards
  (speed / mouse button / macro), segmented owner-drawn buttons, and a large
  circular power control. Every label is painted by the app instead of
  STATIC child controls; the window is a fixed 960×600 client area that
  rescales per-monitor DPI.

## [0.4.0] - 2026-12-03

### Added

- Macro recorder and player: `WH_MOUSE_LL`/`WH_KEYBOARD_LL` hooks capture mouse
  moves, all three mouse buttons, wheel, and keyboard input; a playback worker
  replays recorded timings via `SendInput` with optional looping. Any button or
  key still held when playback is interrupted is released automatically.
- `.mac` text macro format (`src/sequence.rs`): `# AutoClicker macro v1` magic
  line plus `E <offset_ms> <kind> ...` event lines, with strict parsing,
  line-numbered errors, and save/open dialogs.
- `F7` global hotkey to toggle macro recording; Record/Play/Stop/Loop buttons
  in a new macro card in the left panel.
- Single-instance mutex: a second launch explains itself instead of competing
  for the global hotkeys.
- Panic hook that surfaces crashes through a message box instead of dying
  silently under `panic = "abort"`.
- `concurrency` group in the CI workflow so new pushes replace queued runs.
- CHANGELOG, CONTRIBUTING, and GitHub issue templates.

### Changed

- Replaced the legacy `SetProcessDPIAware` with per-monitor v2 DPI awareness
  (`SetProcessDpiAwarenessContext`); `WM_DPICHANGED` re-lays out controls,
  recreates fonts, and resizes the window when it moves between monitors.
- The circular start button now draws a keyboard focus rectangle like the
  other owner-drawn buttons.
- CI lint job reports `cargo fmt` and `clippy` output as run annotations and
  never blocks the build on report-only lints.

### Fixed

- Fixed-rate mode raises the Windows timer resolution to 1 ms, so short sleeps
  no longer overshoot and throttle the requested CPS.
- CPS label truncation slices by `char` instead of bytes, avoiding a panic on
  multi-byte input.
- `build.rs` sorts Windows SDK versions numerically instead of
  lexicographically.

## [0.3.0] - 2026-11-07

### Added

- Circular power-control redesign of the main window.

## [0.2.2] - 2026-11-07

### Changed

- Optimized maximum click throughput (64-click batches per `SendInput` call).

## [0.2.1] - 2026-11-07

### Changed

- Polished minimal UI and DPI-aware typography.

## [0.2.0] - 2026-11-07

### Changed

- Refreshed dark UI; removed the CPS ceiling.

## [0.1.0] - 2026-11-07

### Added

- First packaged Windows x64 release: fixed-rate and maximum-speed clicking
  with a global F6 hotkey.

[Unreleased]: https://github.com/JohnBirlich/AutoClicker/compare/v0.5.0...HEAD
[0.5.0]: https://github.com/JohnBirlich/AutoClicker/releases/tag/v0.5.0
[0.4.0]: https://github.com/JohnBirlich/AutoClicker/releases/tag/v0.4.0
[0.3.0]: https://github.com/JohnBirlich/AutoClicker/releases/tag/v0.3.0
[0.2.2]: https://github.com/JohnBirlich/AutoClicker/releases/tag/v0.2.2
[0.2.1]: https://github.com/JohnBirlich/AutoClicker/releases/tag/v0.2.1
[0.2.0]: https://github.com/JohnBirlich/AutoClicker/releases/tag/v0.2.0
[0.1.0]: https://github.com/JohnBirlich/AutoClicker/releases/tag/v0.1.0