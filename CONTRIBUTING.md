# Contributing

Thanks for your interest in improving AutoClicker!

## Ground rules

- The project is a single-binary Rust Windows GUI application with **zero
  third-party crates**. Keep it that way unless there is a compelling reason;
  all Win32 interaction is done through `extern "system"` declarations.
- Code comments, UI strings, and documentation are in Russian (the primary
  audience); README also carries an English summary.
- License: contributions are accepted under the [BSL-1.0](LICENSE) of the
  project.

## Development setup

1. Install the stable Rust toolchain from [rustup.rs](https://rustup.rs).
2. On Windows, install **Visual Studio Build Tools** (MSVC + Windows SDK) —
   the app links against `user32`, `gdi32`, `kernel32`, `winmm`, and
   `comdlg32`.
3. Clone and build:

   ```powershell
   cargo test
   cargo build --release
   ```

The GUI only compiles and runs on Windows, but the platform-neutral core
(rate parsing in `src/clicker.rs`, input event builders in `src/input.rs`,
and the macro format in `src/sequence.rs`) is pure `std` Rust and is unit
tested on every OS via `cargo test`.

## Before opening a pull request

- `cargo fmt --all` — CI checks formatting.
- `cargo test` — all platform-neutral tests must pass.
- `cargo clippy --all-targets` — address new warnings where practical; the CI
  lint job currently reports lints without failing.
- Keep changes focused: one bug fix or one feature per pull request.
- Update `CHANGELOG.md` under `[Unreleased]` for user-visible changes.

## Architecture notes

- `src/windows_app.rs` owns all Win32 FFI and the message loop. Low-level
  hook procedures must always call `CallNextHookEx` and must never block:
  they run on the UI thread and the system removes hooks that time out.
- Input event construction lives in `src/input.rs` so it can be tested
  off-Windows; keep that module free of `unsafe` Win32 calls where possible.
- Macro recordings are `MacroSequence` values (`src/sequence.rs`) serialized
  to the `.mac` text format; the format is versioned by its magic line.
- The release workflow (`.github/workflows/windows-release.yml`) builds and
  attaches artifacts for tags matching `v*`.

## Reporting bugs

Use the bug issue template and include:

- Windows version and display scale (DPI) if relevant;
- the exact AutoClicker version or commit;
- steps to reproduce, including whether macros, multiple monitors, or
  high-CPS modes were involved.