//! Platform-neutral input event construction and timing helpers.
//!
//! Everything in this module is plain data or std-only logic so the click
//! batches, the macro event builders and the fixed-rate scheduler can be
//! unit-tested on any host (`cargo test` off Windows compiles this module
//! too). The Win32 FFI declarations and the GUI code stay in `windows_app`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

pub const BASE_DPI: u32 = 96;
pub const MAX_BATCH_CLICKS: usize = 64;

// Mouse event flags shared with `windows_app` (macro playback).
pub const MOUSEEVENTF_MOVE: u32 = 0x0001;
pub const MOUSEEVENTF_WHEEL: u32 = 0x0800;
pub const MOUSEEVENTF_ABSOLUTE: u32 = 0x8000;

/// Busy-wait for at most this long before the scheduled deadline instead of
/// sleeping: wake-up granularity makes the final approach to a deadline much
/// more accurate when spinning. 1 ms covers intervals down to ~1000 CPS once
/// the process timer resolution has been raised to 1 ms (see `windows_app`).
const SPIN_WINDOW: Duration = Duration::from_millis(1);
const MAX_SLEEP_SLICE: Duration = Duration::from_millis(5);

const INPUT_MOUSE: u32 = 0;
const INPUT_KEYBOARD: u32 = 1;
const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
const MOUSEEVENTF_RIGHTDOWN: u32 = 0x0008;
const MOUSEEVENTF_RIGHTUP: u32 = 0x0010;
const MOUSEEVENTF_MIDDLEDOWN: u32 = 0x0020;
const MOUSEEVENTF_MIDDLEUP: u32 = 0x0040;
const KEYEVENTF_EXTENDEDKEY: u32 = 0x0001;
const KEYEVENTF_KEYUP: u32 = 0x0002;
const KEYEVENTF_SCAN: u32 = 0x0008;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// Mirrors the Win32 `MOUSEINPUT` structure.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MouseInput {
    dx: i32,
    dy: i32,
    mouse_data: u32,
    flags: u32,
    time: u32,
    extra_info: usize,
}

/// Mirrors the Win32 `KEYBDINPUT` structure.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct KeybdInput {
    vk: u16,
    scan: u16,
    flags: u32,
    time: u32,
    extra_info: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union InputData {
    mouse: MouseInput,
    keyboard: KeybdInput,
    padding: [usize; 4],
}

/// Mirrors the Win32 `INPUT` structure. The layout must stay ABI-compatible
/// with `SendInput`: on x64 the structure is 40 bytes (4-byte type, 4 bytes
/// of padding, 32-byte union).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Input {
    input_type: u32,
    data: InputData,
}

/// Blocks until `deadline`, returning `false` as soon as `running` flips to
/// `false` so a stopped worker thread exits promptly.
pub fn wait_until(deadline: Instant, running: &AtomicBool) -> bool {
    loop {
        if !running.load(Ordering::Acquire) {
            return false;
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }

        let remaining = deadline.saturating_duration_since(now);
        if remaining > SPIN_WINDOW {
            let sleep_for = remaining.saturating_sub(SPIN_WINDOW).min(MAX_SLEEP_SLICE);
            thread::sleep(sleep_for);
        } else {
            std::hint::spin_loop();
        }
    }
}

/// One down/up click pair, ready for `SendInput`.
pub fn click_events(button: MouseButton) -> [Input; 2] {
    let (down, up) = button_flags(button);
    [mouse_input(down), mouse_input(up)]
}

/// Builds a single `SendInput` payload with `MAX_BATCH_CLICKS` complete
/// down/up pairs to amortize Win32 API overhead in maximum mode.
pub fn maximum_click_batch(button: MouseButton) -> [Input; MAX_BATCH_CLICKS * 2] {
    let (down, up) = button_flags(button);
    let mut events = [mouse_input(down); MAX_BATCH_CLICKS * 2];
    for click in 0..MAX_BATCH_CLICKS {
        events[click * 2] = mouse_input(down);
        events[click * 2 + 1] = mouse_input(up);
    }
    events
}

pub fn button_flags(button: MouseButton) -> (u32, u32) {
    match button {
        MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
    }
}

/// A zero-delta mouse event: clicks land wherever the cursor already is and
/// never move it.
pub fn mouse_input(flags: u32) -> Input {
    mouse_event(flags, 0, 0, 0)
}

/// A mouse event with explicit deltas — used for absolute moves and wheel
/// events during macro playback.
pub fn mouse_event(flags: u32, dx: i32, dy: i32, mouse_data: u32) -> Input {
    Input {
        input_type: INPUT_MOUSE,
        data: InputData {
            mouse: MouseInput {
                dx,
                dy,
                mouse_data,
                flags,
                time: 0,
                extra_info: 0,
            },
        },
    }
}

/// A keyboard event for `SendInput`. The recorded hardware scan code is
/// forwarded when present so games that read scancodes see the same input.
pub fn key_input(vk: u16, scan: u16, extended: bool, up: bool) -> Input {
    let mut flags = 0;
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    if scan != 0 {
        flags |= KEYEVENTF_SCAN;
    }
    Input {
        input_type: INPUT_KEYBOARD,
        data: InputData {
            keyboard: KeybdInput {
                vk,
                scan,
                flags,
                time: 0,
                extra_info: 0,
            },
        },
    }
}

/// Maps a physical screen coordinate into the 0..=65535 normalized space
/// `SendInput` expects for `MOUSEEVENTF_ABSOLUTE`, relative to the virtual
/// (multi-monitor) screen bounds.
pub fn absolute_mouse_coords(
    x: i32,
    y: i32,
    virtual_x: i32,
    virtual_y: i32,
    virtual_width: i32,
    virtual_height: i32,
) -> (i32, i32) {
    (
        normalize_axis(
            i64::from(x) - i64::from(virtual_x),
            i64::from(virtual_width),
        ),
        normalize_axis(
            i64::from(y) - i64::from(virtual_y),
            i64::from(virtual_height),
        ),
    )
}

fn normalize_axis(offset: i64, extent: i64) -> i32 {
    if extent <= 1 {
        return 0;
    }
    let scaled = offset.saturating_mul(65535) / (extent - 1);
    scaled.clamp(0, 65535) as i32
}

/// Scales a 96-DPI layout value to `dpi`, rounding to the nearest pixel.
pub fn scale_value(value: i32, dpi: u32) -> i32 {
    let scaled = i64::from(value) * i64::from(dpi);
    let rounding = if scaled >= 0 { 48 } else { -48 };
    ((scaled + rounding) / i64::from(BASE_DPI)) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flags_of(input: &Input) -> u32 {
        // Reading a union field is unsafe; the batches are only ever read
        // back through this helper.
        unsafe { input.data.mouse.flags }
    }

    #[test]
    fn input_matches_the_win32_layout() {
        // The app only targets x64 Windows, where INPUT is 40 bytes and
        // MOUSEINPUT 32; guard the assertion so 32-bit test runs stay valid.
        if std::mem::size_of::<usize>() == 8 {
            assert_eq!(std::mem::size_of::<MouseInput>(), 32);
            assert_eq!(std::mem::size_of::<InputData>(), 32);
            assert_eq!(std::mem::size_of::<Input>(), 40);
        }
    }

    #[test]
    fn maximum_batch_alternates_down_and_up() {
        let cases = [
            (
                MouseButton::Left,
                (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            ),
            (
                MouseButton::Right,
                (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
            ),
        ];
        for (button, (down, up)) in cases {
            let batch = maximum_click_batch(button);
            assert_eq!(batch.len(), MAX_BATCH_CLICKS * 2);
            for (index, input) in batch.iter().enumerate() {
                assert_eq!(input.input_type, INPUT_MOUSE);
                assert_eq!(flags_of(input), if index % 2 == 0 { down } else { up });
            }
        }
    }

    #[test]
    fn click_pair_is_down_then_up() {
        let (down, up) = button_flags(MouseButton::Left);
        let events = click_events(MouseButton::Left);
        assert_eq!(flags_of(&events[0]), down);
        assert_eq!(flags_of(&events[1]), up);
    }

    #[test]
    fn events_never_move_the_cursor() {
        for input in click_events(MouseButton::Right) {
            let mouse = unsafe { input.data.mouse };
            assert_eq!(mouse.dx, 0);
            assert_eq!(mouse.dy, 0);
            assert_eq!(mouse.mouse_data, 0);
            assert_eq!(mouse.time, 0);
            assert_eq!(mouse.extra_info, 0);
        }
    }

    #[test]
    fn button_flags_map_to_the_right_events() {
        assert_eq!(
            button_flags(MouseButton::Left),
            (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
        );
        assert_eq!(
            button_flags(MouseButton::Right),
            (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)
        );
        assert_eq!(
            button_flags(MouseButton::Middle),
            (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP)
        );
    }

    #[test]
    fn keyboard_input_carries_vk_scan_and_flags() {
        let down = key_input(0x41, 30, false, false);
        assert_eq!(down.input_type, INPUT_KEYBOARD);
        let key = unsafe { down.data.keyboard };
        assert_eq!(key.vk, 0x41);
        assert_eq!(key.scan, 30);
        assert_eq!(key.flags, KEYEVENTF_SCAN);
        assert_eq!(key.time, 0);

        let up = key_input(0x28, 0, true, true);
        let key = unsafe { up.data.keyboard };
        assert_eq!(key.flags, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP);
        assert_eq!(key.scan, 0);
    }

    #[test]
    fn absolute_coords_map_the_virtual_screen_to_0_65535() {
        // Single 1920x1080 monitor at the origin.
        assert_eq!(absolute_mouse_coords(0, 0, 0, 0, 1920, 1080), (0, 0));
        assert_eq!(
            absolute_mouse_coords(1919, 1079, 0, 0, 1920, 1080),
            (65535, 65535)
        );
        let (cx, cy) = absolute_mouse_coords(959, 539, 0, 0, 1920, 1080);
        assert!((32_000..33_500).contains(&cx), "got {cx}");
        assert!((32_000..33_500).contains(&cy), "got {cy}");

        // A second monitor to the left: negative virtual-screen origin.
        assert_eq!(
            absolute_mouse_coords(-100, 500, -200, 0, 3840, 1080),
            (1707, 30368)
        );

        // Out-of-range coordinates clamp instead of wrapping.
        assert_eq!(
            absolute_mouse_coords(5000, -500, 0, 0, 1920, 1080),
            (65535, 0)
        );

        // Degenerate extents must not divide by zero.
        assert_eq!(absolute_mouse_coords(10, 10, 0, 0, 0, 0), (0, 0));
    }

    #[test]
    fn scale_value_rounds_to_the_nearest_pixel() {
        assert_eq!(scale_value(0, 96), 0);
        assert_eq!(scale_value(100, 96), 100);
        assert_eq!(scale_value(1, 96), 1);
        assert_eq!(scale_value(36, 144), 54);
        assert_eq!(scale_value(1, 144), 2); // 1.5 px rounds up
        assert_eq!(scale_value(1, 120), 1); // 1.25 px rounds down
        assert_eq!(scale_value(2, 120), 3); // 2.5 px rounds up
        assert_eq!(scale_value(-36, 144), -54);
    }

    #[test]
    fn wait_until_returns_false_when_stopped() {
        let running = AtomicBool::new(false);
        let deadline = Instant::now() + Duration::from_secs(3600);
        assert!(!wait_until(deadline, &running));
    }

    #[test]
    fn wait_until_returns_immediately_for_a_past_deadline() {
        let running = AtomicBool::new(true);
        let deadline = Instant::now() - Duration::from_secs(1);
        assert!(wait_until(deadline, &running));
    }

    #[test]
    fn wait_until_wakes_at_the_deadline() {
        let running = AtomicBool::new(true);
        let start = Instant::now();
        assert!(wait_until(start + Duration::from_millis(30), &running));
        assert!(start.elapsed() >= Duration::from_millis(25));
    }

    #[test]
    fn wait_until_notices_a_stop_mid_wait() {
        let running = AtomicBool::new(true);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(10));
                running.store(false, Ordering::Release);
            });
            let deadline = Instant::now() + Duration::from_secs(3600);
            assert!(!wait_until(deadline, &running));
        });
    }
}
