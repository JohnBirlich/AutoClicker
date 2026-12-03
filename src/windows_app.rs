#![allow(non_camel_case_types)]

use crate::clicker::{format_count, parse_cps, SpeedMode};
use crate::input::{
    absolute_mouse_coords, button_flags, click_events, key_input, maximum_click_batch, mouse_event,
    mouse_input, scale_value, wait_until, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_MOVE,
    MOUSEEVENTF_WHEEL,
};
use crate::input::{Input, MouseButton, BASE_DPI};
use crate::sequence::{MacroEvent, MacroSequence, MACRO_FILE_DESCRIPTION, MACRO_FILE_EXTENSION};
use std::ffi::{c_void, OsString};
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[allow(clippy::upper_case_acronyms)]
type HWND = *mut c_void;
type HINSTANCE = *mut c_void;
type HICON = *mut c_void;
type HCURSOR = *mut c_void;
type HBRUSH = *mut c_void;
type HPEN = *mut c_void;
type HFONT = *mut c_void;
type HDC = *mut c_void;
type HGDIOBJ = *mut c_void;
type HMENU = *mut c_void;
type HHOOK = *mut c_void;
type WPARAM = usize;
type LPARAM = isize;
type LRESULT = isize;
type UINT = u32;
type BOOL = i32;

type WindowProc = unsafe extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT;
type HookProc = Option<unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT>;

#[repr(C)]
struct WndClassW {
    style: u32,
    lpfn_wnd_proc: Option<WindowProc>,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: HINSTANCE,
    h_icon: HICON,
    h_cursor: HCURSOR,
    hbr_background: HBRUSH,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
struct Msg {
    hwnd: HWND,
    message: UINT,
    w_param: WPARAM,
    l_param: LPARAM,
    time: u32,
    pt: Point,
    l_private: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct DrawItemStruct {
    ctl_type: u32,
    ctl_id: u32,
    item_id: u32,
    item_action: u32,
    item_state: u32,
    hwnd_item: HWND,
    hdc: HDC,
    rc_item: Rect,
    item_data: usize,
}

#[repr(C)]
struct PaintStruct {
    hdc: HDC,
    erase: BOOL,
    paint_rect: Rect,
    restore: BOOL,
    inc_update: BOOL,
    reserved: [u8; 32],
}

/// Mirrors the Win32 `MSLLHOOKSTRUCT` payload of `WH_MOUSE_LL` hooks.
#[repr(C)]
#[derive(Clone, Copy)]
struct MsLLHookStruct {
    pt: Point,
    mouse_data: u32,
    flags: u32,
    time: u32,
    extra_info: usize,
}

/// Mirrors the Win32 `KBDLLHOOKSTRUCT` payload of `WH_KEYBOARD_LL` hooks.
#[repr(C)]
#[derive(Clone, Copy)]
struct KbdLLHookStruct {
    vk_code: u32,
    scan_code: u32,
    flags: u32,
    time: u32,
    extra_info: usize,
}

/// Mirrors the Win32 `OPENFILENAMEW` structure used by the legacy file
/// dialogs. The `struct_size` field guards against layout mismatches.
#[repr(C)]
struct OpenFileNameW {
    struct_size: UINT,
    owner: HWND,
    instance: HINSTANCE,
    filter: *const u16,
    custom_filter: *const u16,
    max_custom_filter: UINT,
    filter_index: UINT,
    file: *mut u16,
    max_file: UINT,
    file_title: *const u16,
    max_file_title: UINT,
    initial_dir: *const u16,
    title: *const u16,
    flags: UINT,
    file_offset: u16,
    file_extension: u16,
    default_extension: *const u16,
    cust_data: LPARAM,
    hook_proc: *const c_void,
    template_name: *const u16,
    reserved: *mut c_void,
    reserved2: UINT,
    flags_ex: UINT,
}

#[link(name = "user32")]
extern "system" {
    fn SetProcessDpiAwarenessContext(context: *mut c_void) -> BOOL;
    fn GetDpiForWindow(window: HWND) -> u32;
    fn GetDC(window: HWND) -> HDC;
    fn ReleaseDC(window: HWND, dc: HDC) -> i32;
    fn RegisterClassW(class: *const WndClassW) -> u16;
    fn UnregisterClassW(class_name: *const u16, instance: HINSTANCE) -> BOOL;
    fn CreateWindowExW(
        ex_style: u32,
        class_name: *const u16,
        window_name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: HWND,
        menu: HMENU,
        instance: HINSTANCE,
        param: *mut c_void,
    ) -> HWND;
    fn DefWindowProcW(hwnd: HWND, message: UINT, w_param: WPARAM, l_param: LPARAM) -> LRESULT;
    fn ShowWindow(hwnd: HWND, command: i32) -> BOOL;
    fn UpdateWindow(hwnd: HWND) -> BOOL;
    fn GetMessageW(message: *mut Msg, hwnd: HWND, min: UINT, max: UINT) -> BOOL;
    fn TranslateMessage(message: *const Msg) -> BOOL;
    fn DispatchMessageW(message: *const Msg) -> LRESULT;
    fn PostQuitMessage(exit_code: i32);
    fn RegisterHotKey(hwnd: HWND, id: i32, modifiers: UINT, virtual_key: UINT) -> BOOL;
    fn UnregisterHotKey(hwnd: HWND, id: i32) -> BOOL;
    fn SetTimer(
        hwnd: HWND,
        id: usize,
        elapsed_ms: UINT,
        callback: Option<unsafe extern "system" fn(HWND, UINT, usize, u32)>,
    ) -> usize;
    fn KillTimer(hwnd: HWND, id: usize) -> BOOL;
    fn SetWindowTextW(hwnd: HWND, text: *const u16) -> BOOL;
    fn GetWindowTextW(hwnd: HWND, text: *mut u16, max_count: i32) -> i32;
    fn EnableWindow(hwnd: HWND, enable: BOOL) -> BOOL;
    fn MoveWindow(hwnd: HWND, x: i32, y: i32, width: i32, height: i32, repaint: BOOL) -> BOOL;
    fn SendMessageW(hwnd: HWND, message: UINT, w_param: WPARAM, l_param: LPARAM) -> LRESULT;
    fn LoadCursorW(instance: HINSTANCE, cursor_name: *const u16) -> HCURSOR;
    fn LoadIconW(instance: HINSTANCE, icon_name: *const u16) -> HICON;
    fn SetWindowLongPtrW(hwnd: HWND, index: i32, value: isize) -> isize;
    fn GetWindowLongPtrW(hwnd: HWND, index: i32) -> isize;
    fn MessageBoxW(hwnd: HWND, text: *const u16, caption: *const u16, flags: UINT) -> i32;
    fn AdjustWindowRect(rect: *mut Rect, style: u32, menu: BOOL) -> BOOL;
    fn GetSystemMetrics(index: i32) -> i32;
    fn WindowFromPoint(point: Point) -> HWND;
    fn GetAncestor(window: HWND, flags: UINT) -> HWND;
    fn GetForegroundWindow() -> HWND;
    fn SetWindowsHookExW(hook_id: i32, proc: HookProc, module: HINSTANCE, thread_id: UINT)
        -> HHOOK;
    fn UnhookWindowsHookEx(hook: HHOOK) -> BOOL;
    fn CallNextHookEx(hook: HHOOK, code: i32, w_param: WPARAM, l_param: LPARAM) -> LRESULT;
    fn LoadImageW(
        instance: HINSTANCE,
        name: *const u16,
        image_type: UINT,
        width: i32,
        height: i32,
        flags: UINT,
    ) -> *mut c_void;
    fn DestroyIcon(icon: HICON) -> BOOL;
    fn SendInput(count: UINT, inputs: *const Input, input_size: i32) -> UINT;
    fn BeginPaint(window: HWND, paint: *mut PaintStruct) -> HDC;
    fn EndPaint(window: HWND, paint: *const PaintStruct) -> BOOL;
    fn InvalidateRect(window: HWND, rect: *const Rect, erase: BOOL) -> BOOL;
    fn DrawIconEx(
        hdc: HDC,
        x: i32,
        y: i32,
        icon: HICON,
        width: i32,
        height: i32,
        step: UINT,
        brush: HBRUSH,
        flags: UINT,
    ) -> BOOL;
    fn GetDlgCtrlID(window: HWND) -> i32;
    fn GetWindowTextLengthW(window: HWND) -> i32;
    fn FillRect(hdc: HDC, rect: *const Rect, brush: HBRUSH) -> i32;
    fn DrawFocusRect(hdc: HDC, rect: *const Rect) -> BOOL;
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(window: HWND, attribute: u32, value: *const c_void, size: u32) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(module_name: *const u16) -> HINSTANCE;
    fn GetModuleFileNameW(module: HINSTANCE, file_name: *mut u16, size: UINT) -> UINT;
    fn GetCurrentThread() -> *mut c_void;
    fn SetThreadPriority(thread: *mut c_void, priority: i32) -> BOOL;
    fn CreateMutexW(
        attributes: *const c_void,
        initially_owned: BOOL,
        name: *const u16,
    ) -> *mut c_void;
    fn GetLastError() -> u32;
}

#[link(name = "comdlg32")]
extern "system" {
    fn GetOpenFileNameW(params: *mut OpenFileNameW) -> BOOL;
    fn GetSaveFileNameW(params: *mut OpenFileNameW) -> BOOL;
}

#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(period: UINT) -> BOOL;
    fn timeEndPeriod(period: UINT) -> BOOL;
}

#[link(name = "gdi32")]
extern "system" {
    fn GetDeviceCaps(hdc: HDC, index: i32) -> i32;
    fn CreateSolidBrush(color: u32) -> HBRUSH;
    fn CreatePen(style: i32, width: i32, color: u32) -> HPEN;
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike_out: u32,
        char_set: u32,
        output_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch_and_family: u32,
        face_name: *const u16,
    ) -> HFONT;
    fn SelectObject(hdc: HDC, object: HGDIOBJ) -> HGDIOBJ;
    fn DeleteObject(object: HGDIOBJ) -> BOOL;
    fn RoundRect(
        hdc: HDC,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        ellipse_width: i32,
        ellipse_height: i32,
    ) -> BOOL;
    fn Ellipse(hdc: HDC, left: i32, top: i32, right: i32, bottom: i32) -> BOOL;
    fn SetTextColor(hdc: HDC, color: u32) -> u32;
    fn SetBkColor(hdc: HDC, color: u32) -> u32;
    fn SetBkMode(hdc: HDC, mode: i32) -> i32;
    fn DrawTextW(hdc: HDC, text: *const u16, count: i32, rect: *mut Rect, format: u32) -> i32;
}

const LOGPIXELSX: i32 = 88;
const CS_VREDRAW: u32 = 0x0001;
const CS_HREDRAW: u32 = 0x0002;
const WS_CAPTION: u32 = 0x00C0_0000;
const WS_SYSMENU: u32 = 0x0008_0000;
const WS_MINIMIZEBOX: u32 = 0x0002_0000;
const WS_CHILD: u32 = 0x4000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_TABSTOP: u32 = 0x0001_0000;
const WS_GROUP: u32 = 0x0002_0000;
const BS_OWNERDRAW: u32 = 0x0000_000B;
const ES_AUTOHSCROLL: u32 = 0x0000_0080;
const ES_NUMBER: u32 = 0x0000_2000;
const SW_SHOW: i32 = 5;
const CW_USEDEFAULT: i32 = 0x8000_0000u32 as i32;

const WM_CREATE: UINT = 0x0001;
const WM_DESTROY: UINT = 0x0002;
const WM_DRAWITEM: UINT = 0x002B;
const WM_CLOSE: UINT = 0x0010;
const WM_ERASEBKGND: UINT = 0x0014;
const WM_PAINT: UINT = 0x000F;
const WM_SETFONT: UINT = 0x0030;
const EM_SETLIMITTEXT: UINT = 0x00C5;
const WM_CTLCOLOREDIT: UINT = 0x0133;
const WM_SETICON: UINT = 0x0080;
const WM_NCDESTROY: UINT = 0x0082;
const WM_TIMER: UINT = 0x0113;
const WM_COMMAND: UINT = 0x0111;
const WM_HOTKEY: UINT = 0x0312;
const WM_DPICHANGED: UINT = 0x02E0;
const WM_KEYDOWN: UINT = 0x0100;
const WM_KEYUP: UINT = 0x0101;
const WM_SYSKEYDOWN: UINT = 0x0104;
const WM_SYSKEYUP: UINT = 0x0105;
const WM_MOUSEMOVE: UINT = 0x0200;
const WM_LBUTTONDOWN: UINT = 0x0201;
const WM_LBUTTONUP: UINT = 0x0202;
const WM_RBUTTONDOWN: UINT = 0x0204;
const WM_RBUTTONUP: UINT = 0x0205;
const WM_MBUTTONDOWN: UINT = 0x0207;
const WM_MBUTTONUP: UINT = 0x0208;
const WM_MOUSEWHEEL: UINT = 0x020A;
const BN_CLICKED: u16 = 0;
const GWLP_USERDATA: i32 = -21;
const ICON_SMALL: usize = 0;
const ICON_BIG: usize = 1;
const MB_OK: UINT = 0x0000_0000;
const MB_ICONERROR: UINT = 0x0000_0010;
const MB_ICONWARNING: UINT = 0x0000_0030;
const MOD_NOREPEAT: UINT = 0x4000;
const VK_F6: UINT = 0x75;
const VK_F7: UINT = 0x76;
const WH_MOUSE_LL: i32 = 14;
const WH_KEYBOARD_LL: i32 = 13;
const HC_ACTION: i32 = 0;
const LLKHF_INJECTED: u32 = 0x0010;
const LLKHF_LOWER_IL_INJECTED: u32 = 0x0002;
const LLKHF_EXTENDED: u32 = 0x0001;
const LLMHF_INJECTED: u32 = 0x0000_0001;
const GA_ROOT: UINT = 2;
const SM_XVIRTUALSCREEN: i32 = 76;
const SM_YVIRTUALSCREEN: i32 = 77;
const SM_CXVIRTUALSCREEN: i32 = 78;
const SM_CYVIRTUALSCREEN: i32 = 79;
const OFN_OVERWRITEPROMPT: UINT = 0x0000_0002;
const OFN_EXPLORER: UINT = 0x0008_0000;
const ERROR_ALREADY_EXISTS: u32 = 183;
// DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 from winuser.h.
const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: *mut c_void = -4isize as *mut c_void;
const IMAGE_ICON: UINT = 1;
const LR_LOADFROMFILE: UINT = 0x0010;
const ODS_SELECTED: u32 = 0x0001;
const ODS_DISABLED: u32 = 0x0004;
const ODS_FOCUS: u32 = 0x0010;
const DT_LEFT: u32 = 0x0000;
const DT_CENTER: u32 = 0x0001;
const DT_RIGHT: u32 = 0x0002;
const DT_VCENTER: u32 = 0x0004;
const DT_SINGLELINE: u32 = 0x0020;
const DT_CALCRECT: u32 = 0x0400;
const GDI_OPAQUE: i32 = 2;
const GDI_TRANSPARENT: i32 = 1;
const PS_SOLID: i32 = 0;
const FW_NORMAL: i32 = 400;
const FW_SEMIBOLD: i32 = 600;
const DEFAULT_CHARSET: u32 = 1;
const OUT_DEFAULT_PRECIS: u32 = 0;
const CLIP_DEFAULT_PRECIS: u32 = 0;
const CLEARTYPE_QUALITY: u32 = 5;
const DEFAULT_PITCH: u32 = 0;
const FF_DONTCARE: u32 = 0;
const fn rgb(red: u32, green: u32, blue: u32) -> u32 {
    red | (green << 8) | (blue << 16)
}

// "Deep indigo" design language: one flat background, raised surface cards,
// indigo accent, and semantic colors for state (green = running, red =
// recording, amber = loop).
const COLOR_BACKGROUND: u32 = rgb(11, 14, 26);
const COLOR_SURFACE: u32 = rgb(20, 26, 46);
const COLOR_SURFACE_2: u32 = rgb(28, 35, 64);
const COLOR_BORDER: u32 = rgb(38, 47, 77);
const COLOR_ACCENT: u32 = rgb(99, 102, 241);
const COLOR_ACCENT_SOFT: u32 = rgb(129, 140, 248);
const COLOR_PRESSED: u32 = rgb(49, 58, 92);
const COLOR_TEXT: u32 = rgb(232, 234, 246);
const COLOR_MUTED: u32 = rgb(139, 147, 184);
const COLOR_GREEN: u32 = rgb(52, 211, 153);
const COLOR_RED: u32 = rgb(248, 113, 113);
const COLOR_AMBER: u32 = rgb(251, 191, 36);

const HOTKEY_ID: i32 = 1;
const HOTKEY_RECORD_ID: i32 = 2;
const TIMER_ID: usize = 1;
const ID_MAXIMUM: u16 = 1001;
const ID_CUSTOM: u16 = 1002;
const ID_LEFT: u16 = 1003;
const ID_RIGHT: u16 = 1004;
const ID_START: u16 = 1005;
const ID_RECORD: u16 = 1006;
const ID_PLAY: u16 = 1007;
const ID_STOP: u16 = 1008;
const ID_LOOP: u16 = 1009;
const ID_MIDDLE: u16 = 1010;
const ID_CPS_EDIT: u16 = 1110;

// Base layout metrics of the redesigned window (scaled by DPI at runtime).
const CLIENT_WIDTH: i32 = 960;
const CLIENT_HEIGHT: i32 = 600;
const STATUS_PILL: Rect = Rect {
    left: 756,
    top: 20,
    right: 936,
    bottom: 56,
};
const STATS_PANEL: Rect = Rect {
    left: 568,
    top: 412,
    right: 928,
    bottom: 488,
};
const THREAD_PRIORITY_NORMAL: i32 = 0;
const THREAD_PRIORITY_ABOVE_NORMAL: i32 = 1;
const CPS_SAMPLE_WINDOW: Duration = Duration::from_secs(1);

struct AppState {
    window: HWND,
    dpi: u32,
    maximum_radio: HWND,
    custom_radio: HWND,
    cps_edit: HWND,
    left_radio: HWND,
    right_radio: HWND,
    middle_radio: HWND,
    record_button: HWND,
    play_button: HWND,
    stop_button: HWND,
    loop_button: HWND,
    start_button: HWND,
    /// Base (unscaled) client rectangles of every child control, used to
    /// re-lay the UI out when the window moves to a monitor with a
    /// different DPI.
    layout: Vec<(HWND, i32, i32, i32, i32)>,
    running: Arc<AtomicBool>,
    click_count: Arc<AtomicU64>,
    worker_failed: Arc<AtomicBool>,
    last_sample_clicks: u64,
    last_sample_at: Instant,
    shown_clicks: u64,
    worker: Option<JoinHandle<()>>,
    recording: bool,
    mouse_hook: HHOOK,
    keyboard_hook: HHOOK,
    macro_sequence: Option<MacroSequence>,
    macro_playback: Option<JoinHandle<()>>,
    macro_running: Arc<AtomicBool>,
    loop_flag: Arc<AtomicBool>,
    loop_enabled: bool,
    /// Painted text that used to live in STATIC child controls; the
    /// redesigned UI draws all labels itself.
    macro_info: String,
    cps_text: String,
    status_text: String,
    status_color: u32,
    hotkey_registered: bool,
    record_hotkey_registered: bool,
    timer_registered: bool,
    is_maximum: bool,
    mouse_button: MouseButton,
    record_brush: HBRUSH,
    amber_brush: HBRUSH,
    background_brush: HBRUSH,
    card_brush: HBRUSH,
    option_brush: HBRUSH,
    accent_brush: HBRUSH,
    stop_brush: HBRUSH,
    border_pen: HPEN,
    accent_pen: HPEN,
    header_font: HFONT,
    section_font: HFONT,
    small_font: HFONT,
    button_font: HFONT,
    value_font: HFONT,
    stat_font: HFONT,
    power_font: HFONT,
    large_icon: HICON,
    small_icon: HICON,
}

pub fn run() {
    install_panic_hook();
    if !acquire_single_instance() {
        return;
    }
    unsafe {
        // Per-monitor v2 DPI awareness keeps the UI crisp on mixed-DPI
        // setups; the legacy SetProcessDPIAware (system DPI) call it
        // replaces cannot adapt when the window moves between monitors.
        // WM_DPICHANGED re-lays out controls and fonts when that happens.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // The default Windows timer interrupt (~15.6 ms) makes short sleeps
        // overshoot badly, which would throttle fixed-rate modes far below the
        // requested CPS. Raising the timer resolution to 1 ms keeps the
        // spin/sleep scheduling in `wait_until` accurate; it is lowered again
        // when the message loop exits.
        let timer_resolution_raised = timeBeginPeriod(1) >= 0;
        let dpi = system_dpi();
        let instance = GetModuleHandleW(null());
        let class_name = wide("AutoClickerMainWindow");
        let window_title = wide("AutoClicker");
        let embedded_icon = LoadIconW(instance, resource_id(1));
        let class_icon = if embedded_icon.is_null() {
            LoadIconW(null_mut(), resource_id(32512))
        } else {
            embedded_icon
        };
        let class_background = CreateSolidBrush(COLOR_BACKGROUND);
        let window_class = WndClassW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfn_wnd_proc: Some(window_proc),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: instance,
            h_icon: class_icon,
            h_cursor: LoadCursorW(null_mut(), resource_id(32512)),
            hbr_background: class_background,
            lpsz_menu_name: null(),
            lpsz_class_name: class_name.as_ptr(),
        };

        if RegisterClassW(&window_class) == 0 {
            DeleteObject(class_background);
            show_message(
                null_mut(),
                "Не удалось зарегистрировать класс главного окна.",
                MB_OK | MB_ICONERROR,
            );
            return;
        }

        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut rect = Rect {
            left: 0,
            top: 0,
            right: scale_value(CLIENT_WIDTH, dpi),
            bottom: scale_value(CLIENT_HEIGHT, dpi),
        };
        AdjustWindowRect(&mut rect, style, 0);

        let window = CreateWindowExW(
            0,
            class_name.as_ptr(),
            window_title.as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            rect.right - rect.left,
            rect.bottom - rect.top,
            null_mut(),
            null_mut(),
            instance,
            null_mut(),
        );

        if window.is_null() {
            UnregisterClassW(class_name.as_ptr(), instance);
            DeleteObject(class_background);
            show_message(
                null_mut(),
                "Не удалось создать главное окно AutoClicker.",
                MB_OK | MB_ICONERROR,
            );
            return;
        }

        ShowWindow(window, SW_SHOW);
        UpdateWindow(window);

        let mut message = Msg {
            hwnd: null_mut(),
            message: 0,
            w_param: 0,
            l_param: 0,
            time: 0,
            pt: Point { x: 0, y: 0 },
            l_private: 0,
        };
        loop {
            let result = GetMessageW(&mut message, null_mut(), 0, 0);
            if result <= 0 {
                break;
            }
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }

        UnregisterClassW(class_name.as_ptr(), instance);
        DeleteObject(class_background);
        if timer_resolution_raised {
            timeEndPeriod(1);
        }
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: UINT,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    match message {
        WM_CREATE => {
            let instance = unsafe { GetModuleHandleW(null()) };
            let dark_mode = 1i32;
            let dark_result = unsafe {
                DwmSetWindowAttribute(
                    window,
                    20,
                    &dark_mode as *const i32 as *const c_void,
                    size_of::<i32>() as u32,
                )
            };
            if dark_result < 0 {
                unsafe {
                    DwmSetWindowAttribute(
                        window,
                        19,
                        &dark_mode as *const i32 as *const c_void,
                        size_of::<i32>() as u32,
                    );
                }
            }
            // Under per-monitor v2 awareness the window is created with the
            // DPI of the monitor it lands on; GetDpiForWindow reports it.
            let window_dpi = unsafe { GetDpiForWindow(window) };
            let dpi = if window_dpi > 0 {
                window_dpi
            } else {
                system_dpi()
            };
            let state = Box::new(AppState::new(window, instance, dpi));
            let state_ptr = Box::into_raw(state);
            unsafe {
                SetWindowLongPtrW(window, GWLP_USERDATA, state_ptr as isize);
            }
            0
        }
        WM_COMMAND => {
            let command_id = (w_param & 0xFFFF) as u16;
            let notification = ((w_param >> 16) & 0xFFFF) as u16;
            if notification == BN_CLICKED {
                let state_ptr = unsafe { app_state_ptr(window) };
                if !state_ptr.is_null() {
                    let state = unsafe { &mut *state_ptr };
                    match command_id {
                        ID_START => state.toggle_clicking(),
                        ID_MAXIMUM | ID_CUSTOM | ID_LEFT | ID_RIGHT | ID_MIDDLE => {
                            state.select_option(command_id);
                        }
                        ID_RECORD => state.toggle_recording(),
                        ID_PLAY => state.start_playback(),
                        ID_STOP => state.stop_macro(),
                        ID_LOOP => state.toggle_loop(),
                        _ => {}
                    }
                }
            }
            0
        }
        WM_DRAWITEM => {
            let state_ptr = unsafe { app_state_ptr(window) };
            if !state_ptr.is_null() && l_param != 0 {
                unsafe { &mut *state_ptr }.draw_item(l_param as *const DrawItemStruct);
            }
            1
        }
        WM_PAINT => {
            let state_ptr = unsafe { app_state_ptr(window) };
            if !state_ptr.is_null() {
                unsafe { &mut *state_ptr }.paint();
                0
            } else {
                unsafe { DefWindowProcW(window, message, w_param, l_param) }
            }
        }
        WM_ERASEBKGND => 1,
        WM_CTLCOLOREDIT => {
            let state_ptr = unsafe { app_state_ptr(window) };
            if !state_ptr.is_null() {
                unsafe { &*state_ptr }.color_edit(w_param as HDC) as LRESULT
            } else {
                0
            }
        }
        WM_HOTKEY => {
            let state_ptr = unsafe { app_state_ptr(window) };
            if !state_ptr.is_null() {
                match w_param {
                    id if id == HOTKEY_ID as usize => {
                        unsafe { &mut *state_ptr }.toggle_clicking();
                    }
                    id if id == HOTKEY_RECORD_ID as usize => {
                        unsafe { &mut *state_ptr }.toggle_recording();
                    }
                    _ => {}
                }
            }
            0
        }
        WM_DPICHANGED => {
            let state_ptr = unsafe { app_state_ptr(window) };
            if !state_ptr.is_null() {
                let new_dpi = (w_param & 0xFFFF) as u32;
                unsafe { &mut *state_ptr }.apply_dpi_change(new_dpi, l_param as *const Rect);
            }
            unsafe { DefWindowProcW(window, message, w_param, l_param) }
        }
        WM_TIMER => {
            if w_param == TIMER_ID {
                let state_ptr = unsafe { app_state_ptr(window) };
                if !state_ptr.is_null() {
                    unsafe { &mut *state_ptr }.refresh();
                }
            }
            0
        }
        WM_CLOSE => {
            unsafe { DestroyWindow(window) };
            0
        }
        WM_DESTROY => {
            let state_ptr = unsafe { app_state_ptr(window) };
            if !state_ptr.is_null() {
                unsafe { &mut *state_ptr }.shutdown();
            }
            unsafe { PostQuitMessage(0) };
            0
        }
        WM_NCDESTROY => {
            let state_ptr = unsafe { app_state_ptr(window) };
            if !state_ptr.is_null() {
                unsafe {
                    SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                    drop(Box::from_raw(state_ptr));
                }
            }
            unsafe { DefWindowProcW(window, message, w_param, l_param) }
        }
        _ => unsafe { DefWindowProcW(window, message, w_param, l_param) },
    }
}

#[link(name = "user32")]
extern "system" {
    fn DestroyWindow(window: HWND) -> BOOL;
}

impl AppState {
    fn new(window: HWND, instance: HINSTANCE, dpi: u32) -> Self {
        let header_font = create_ui_font(-22, FW_SEMIBOLD, dpi);
        let section_font = create_ui_font(-15, FW_SEMIBOLD, dpi);
        let small_font = create_ui_font(-13, FW_NORMAL, dpi);
        let button_font = create_ui_font(-15, FW_SEMIBOLD, dpi);
        let value_font = create_ui_font(-20, FW_SEMIBOLD, dpi);
        let stat_font = create_ui_font(-30, FW_SEMIBOLD, dpi);
        let power_font = create_ui_font_family(-56, FW_NORMAL, dpi, "Segoe UI Symbol");

        let mut state = Self {
            window,
            dpi,
            maximum_radio: null_mut(),
            custom_radio: null_mut(),
            cps_edit: null_mut(),
            left_radio: null_mut(),
            right_radio: null_mut(),
            middle_radio: null_mut(),
            record_button: null_mut(),
            play_button: null_mut(),
            stop_button: null_mut(),
            loop_button: null_mut(),
            start_button: null_mut(),
            layout: Vec::new(),
            running: Arc::new(AtomicBool::new(false)),
            click_count: Arc::new(AtomicU64::new(0)),
            worker_failed: Arc::new(AtomicBool::new(false)),
            last_sample_clicks: 0,
            last_sample_at: Instant::now(),
            shown_clicks: 0,
            worker: None,
            recording: false,
            mouse_hook: null_mut(),
            keyboard_hook: null_mut(),
            macro_sequence: None,
            macro_playback: None,
            macro_running: Arc::new(AtomicBool::new(false)),
            loop_flag: Arc::new(AtomicBool::new(false)),
            loop_enabled: false,
            macro_info: "макрос не загружен".to_owned(),
            cps_text: "—".to_owned(),
            status_text: "● ГОТОВ".to_owned(),
            status_color: COLOR_MUTED,
            hotkey_registered: false,
            record_hotkey_registered: false,
            timer_registered: false,
            is_maximum: true,
            mouse_button: MouseButton::Left,
            record_brush: unsafe { CreateSolidBrush(COLOR_RED) },
            amber_brush: unsafe { CreateSolidBrush(COLOR_AMBER) },
            background_brush: unsafe { CreateSolidBrush(COLOR_BACKGROUND) },
            card_brush: unsafe { CreateSolidBrush(COLOR_SURFACE) },
            option_brush: unsafe { CreateSolidBrush(COLOR_SURFACE_2) },
            accent_brush: unsafe { CreateSolidBrush(COLOR_ACCENT) },
            stop_brush: unsafe { CreateSolidBrush(COLOR_PRESSED) },
            border_pen: unsafe { CreatePen(PS_SOLID, scale_value(1, dpi).max(1), COLOR_BORDER) },
            accent_pen: unsafe { CreatePen(PS_SOLID, scale_value(2, dpi).max(1), COLOR_ACCENT) },
            header_font,
            section_font,
            small_font,
            button_font,
            value_font,
            stat_font,
            power_font,
            large_icon: null_mut(),
            small_icon: null_mut(),
        };

        state.create_controls(instance);
        state.assign_fonts();
        state.load_application_icon();
        state.hotkey_registered =
            unsafe { RegisterHotKey(window, HOTKEY_ID, MOD_NOREPEAT, VK_F6) != 0 };
        state.record_hotkey_registered =
            unsafe { RegisterHotKey(window, HOTKEY_RECORD_ID, MOD_NOREPEAT, VK_F7) != 0 };
        state.timer_registered = unsafe { SetTimer(window, TIMER_ID, 100, None) != 0 };
        state.update_mode_controls();
        state.update_idle_status();
        state.update_macro_controls();
        state.repaint();
        state
    }

    /// Creates the interactive controls of the redesigned layout. Everything
    /// else (labels, cards, pills, stat tiles) is painted in `paint`, so the
    /// only child windows are the ones that need focus or text input.
    fn create_controls(&mut self, instance: HINSTANCE) {
        self.maximum_radio = self.add_control(
            instance,
            "BUTTON",
            "Максимум",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_GROUP | BS_OWNERDRAW,
            ID_MAXIMUM,
            48,
            146,
            228,
            36,
        );
        self.custom_radio = self.add_control(
            instance,
            "BUTTON",
            "Своя частота",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            ID_CUSTOM,
            284,
            146,
            228,
            36,
        );
        self.cps_edit = self.add_control(
            instance,
            "EDIT",
            "1000",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_NUMBER | ES_AUTOHSCROLL,
            ID_CPS_EDIT,
            48,
            228,
            464,
            36,
        );
        self.left_radio = self.add_control(
            instance,
            "BUTTON",
            "Левая",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_GROUP | BS_OWNERDRAW,
            ID_LEFT,
            48,
            342,
            149,
            32,
        );
        self.right_radio = self.add_control(
            instance,
            "BUTTON",
            "Правая",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            ID_RIGHT,
            205,
            342,
            149,
            32,
        );
        self.middle_radio = self.add_control(
            instance,
            "BUTTON",
            "Средняя",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            ID_MIDDLE,
            362,
            342,
            150,
            32,
        );
        self.record_button = self.add_control(
            instance,
            "BUTTON",
            "Запись",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_GROUP | BS_OWNERDRAW,
            ID_RECORD,
            44,
            456,
            112,
            44,
        );
        self.play_button = self.add_control(
            instance,
            "BUTTON",
            "Играть",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            ID_PLAY,
            164,
            456,
            112,
            44,
        );
        self.stop_button = self.add_control(
            instance,
            "BUTTON",
            "Стоп",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            ID_STOP,
            284,
            456,
            112,
            44,
        );
        self.loop_button = self.add_control(
            instance,
            "BUTTON",
            "Цикл",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            ID_LOOP,
            404,
            456,
            112,
            44,
        );
        self.start_button = self.add_control(
            instance,
            "BUTTON",
            "Питание",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            ID_START,
            620,
            112,
            256,
            256,
        );
    }

    fn add_control(
        &mut self,
        instance: HINSTANCE,
        class_name: &str,
        text: &str,
        style: u32,
        id: u16,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> HWND {
        let hwnd = create_control(
            self.window,
            instance,
            self.dpi,
            class_name,
            text,
            style,
            0,
            id,
            x,
            y,
            width,
            height,
        );
        self.layout.push((hwnd, x, y, width, height));
        hwnd
    }

    fn assign_fonts(&self) {
        unsafe {
            SendMessageW(self.cps_edit, EM_SETLIMITTEXT, 0x7FFF_FFFE, 0);
            SendMessageW(self.cps_edit, WM_SETFONT, self.value_font as usize, 1);
        }
    }

    fn toggle_clicking(&mut self) {
        if self.recording {
            self.set_status("● ЗАПИСЬ МАКРОСА", COLOR_RED);
            return;
        }
        if self.macro_playback.is_some() {
            self.set_status("● ВОСПРОИЗВЕДЕНИЕ МАКРОСА", COLOR_ACCENT);
            return;
        }
        if self.worker.is_some() {
            self.finish_worker(false);
            return;
        }

        let speed = if self.is_maximum {
            SpeedMode::Maximum
        } else {
            match parse_cps(&read_text(self.cps_edit)) {
                Ok(rate) => SpeedMode::FixedCps(rate),
                Err(error) => {
                    show_message(self.window, &error.to_string(), MB_OK | MB_ICONWARNING);
                    return;
                }
            }
        };
        let button = self.mouse_button;

        self.click_count.store(0, Ordering::Relaxed);
        self.last_sample_clicks = 0;
        self.last_sample_at = Instant::now();
        self.worker_failed.store(false, Ordering::Relaxed);
        self.running.store(true, Ordering::Release);

        let running = Arc::clone(&self.running);
        let click_count = Arc::clone(&self.click_count);
        let worker_failed = Arc::clone(&self.worker_failed);
        match thread::Builder::new()
            .name("autoclicker-input".to_owned())
            .spawn(move || click_worker(speed, button, running, click_count, worker_failed))
        {
            Ok(worker) => {
                self.worker = Some(worker);
                self.set_running_controls(true);
                self.set_status("● ЗАПУЩЕНО", COLOR_GREEN);
                self.repaint();
            }
            Err(_) => {
                self.running.store(false, Ordering::Release);
                self.set_running_controls(false);
                self.set_status("● ОШИБКА ПОТОКА", COLOR_RED);
                show_message(
                    self.window,
                    "Не удалось запустить рабочий поток автокликера.",
                    MB_OK | MB_ICONERROR,
                );
            }
        }
    }

    fn finish_worker(&mut self, shutting_down: bool) {
        self.running.store(false, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        let failed = self.worker_failed.swap(false, Ordering::AcqRel);
        self.cps_text = "—".to_owned();
        self.set_running_controls(false);

        if !shutting_down {
            if failed {
                self.set_status("● ОШИБКА · ПРАВА", COLOR_RED);
            } else {
                self.update_idle_status();
            }
            self.repaint();
        }
    }

    fn refresh(&mut self) {
        let clicks = self.click_count.load(Ordering::Relaxed);
        // Only invalidate the stat tiles when the value changed: the timer
        // fires every 100 ms and redrawing them ten times per second while
        // the app is idle would be waste.
        if clicks != self.shown_clicks {
            self.shown_clicks = clicks;
            self.invalidate_stats();
        }

        if self.worker.is_some() && self.running.load(Ordering::Acquire) {
            let now = Instant::now();
            let elapsed = now.saturating_duration_since(self.last_sample_at);
            if elapsed >= CPS_SAMPLE_WINDOW {
                let delta = clicks.saturating_sub(self.last_sample_clicks);
                let cps = (u128::from(delta) * 1_000_000_000 / elapsed.as_nanos()) as u64;
                self.set_status(&format!("● {cps} CPS"), COLOR_GREEN);
                self.cps_text = cps.to_string();
                self.invalidate_stats();
                self.last_sample_clicks = clicks;
                self.last_sample_at = now;
            }
        }

        if self.worker.is_some() && !self.running.load(Ordering::Acquire) {
            self.finish_worker(false);
        }

        if self.macro_playback.is_some() && !self.macro_running.load(Ordering::Acquire) {
            if let Some(worker) = self.macro_playback.take() {
                let _ = worker.join();
            }
            self.cps_text = "—".to_owned();
            self.update_macro_controls();
            self.update_idle_status();
            self.repaint();
        }
    }

    fn update_mode_controls(&self) {
        let is_running = self.worker.is_some();
        unsafe {
            EnableWindow(self.cps_edit, win_bool(!self.is_maximum && !is_running));
            EnableWindow(self.maximum_radio, win_bool(!is_running));
            EnableWindow(self.custom_radio, win_bool(!is_running));
            EnableWindow(self.left_radio, win_bool(!is_running));
            EnableWindow(self.right_radio, win_bool(!is_running));
            EnableWindow(self.middle_radio, win_bool(!is_running));
        }
        self.repaint();
    }

    fn select_option(&mut self, command_id: u16) {
        if self.worker.is_some() || self.recording || self.macro_playback.is_some() {
            return;
        }
        match command_id {
            ID_MAXIMUM => self.is_maximum = true,
            ID_CUSTOM => self.is_maximum = false,
            ID_LEFT => self.mouse_button = MouseButton::Left,
            ID_RIGHT => self.mouse_button = MouseButton::Right,
            ID_MIDDLE => self.mouse_button = MouseButton::Middle,
            _ => return,
        }
        self.update_mode_controls();
    }

    fn set_running_controls(&self, is_running: bool) {
        set_control_text(
            self.start_button,
            if is_running {
                "Остановить · F6"
            } else {
                "Запустить · F6"
            },
        );
        unsafe {
            EnableWindow(self.maximum_radio, win_bool(!is_running));
            EnableWindow(self.custom_radio, win_bool(!is_running));
            EnableWindow(self.cps_edit, win_bool(!is_running && !self.is_maximum));
            EnableWindow(self.left_radio, win_bool(!is_running));
            EnableWindow(self.right_radio, win_bool(!is_running));
            EnableWindow(self.middle_radio, win_bool(!is_running));
        }
        self.repaint();
    }

    fn update_idle_status(&mut self) {
        let status = if self.hotkey_registered {
            "● ГОТОВ · F6"
        } else {
            "● ГОТОВ · КНОПКА"
        };
        self.set_status(status, COLOR_MUTED);
    }

    fn toggle_recording(&mut self) {
        if self.recording {
            self.finalize_recording();
            return;
        }
        if self.macro_playback.is_some() {
            self.set_status("● ВОСПРОИЗВЕДЕНИЕ МАКРОСА", COLOR_ACCENT);
            return;
        }
        if self.worker.is_some() {
            self.finish_worker(false);
        }

        {
            let mut context = lock_record_context();
            *context = RecordContext {
                active: true,
                window: self.window as isize,
                start_ms: now_millis(),
                events: Vec::new(),
                last_pos: None,
            };
        }
        let instance = unsafe { GetModuleHandleW(null()) };
        let mouse_hook =
            unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_ll_proc), instance, 0) };
        let keyboard_hook =
            unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_ll_proc), instance, 0) };
        if mouse_hook.is_null() || keyboard_hook.is_null() {
            unsafe {
                if !mouse_hook.is_null() {
                    UnhookWindowsHookEx(mouse_hook);
                }
                if !keyboard_hook.is_null() {
                    UnhookWindowsHookEx(keyboard_hook);
                }
                lock_record_context().active = false;
            }
            show_message(
                self.window,
                "Не удалось установить хуки ввода для записи макроса.",
                MB_OK | MB_ICONERROR,
            );
            return;
        }

        self.mouse_hook = mouse_hook;
        self.keyboard_hook = keyboard_hook;
        self.recording = true;
        self.set_status("● ЗАПИСЬ…", COLOR_RED);
        self.update_macro_controls();
    }

    fn finalize_recording(&mut self) {
        if !self.recording {
            return;
        }
        self.recording = false;
        unsafe {
            if !self.mouse_hook.is_null() {
                UnhookWindowsHookEx(self.mouse_hook);
                self.mouse_hook = null_mut();
            }
            if !self.keyboard_hook.is_null() {
                UnhookWindowsHookEx(self.keyboard_hook);
                self.keyboard_hook = null_mut();
            }
        }
        let events = {
            let mut context = lock_record_context();
            context.active = false;
            std::mem::take(&mut context.events)
        };
        if events.is_empty() {
            self.set_status("● ЗАПИСЬ · ПУСТО", COLOR_MUTED);
            self.update_macro_controls();
            return;
        }

        let sequence = MacroSequence::new(events);
        match self.prompt_save_macro() {
            Some(path) => {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_default();
                match write_macro_file(&path, &sequence) {
                    Ok(()) => {
                        self.macro_info = format!("{name} · {} соб.", sequence.len());
                        self.macro_sequence = Some(sequence);
                        self.set_status("● МАКРОС СОХРАНЁН", COLOR_GREEN);
                    }
                    Err(error) => {
                        self.macro_info = format!("записан · {} соб.", sequence.len());
                        self.macro_sequence = Some(sequence);
                        show_message(
                            self.window,
                            &format!("Макрос записан, но не сохранён: {error}."),
                            MB_OK | MB_ICONWARNING,
                        );
                        self.set_status("● МАКРОС · БЕЗ ФАЙЛА", COLOR_AMBER);
                    }
                }
            }
            None => {
                self.macro_info = format!("записан · {} соб.", sequence.len());
                self.macro_sequence = Some(sequence);
                self.set_status("● МАКРОС · БЕЗ ФАЙЛА", COLOR_AMBER);
            }
        }
        self.update_macro_controls();
        self.repaint();
    }

    fn start_playback(&mut self) {
        if self.recording || self.macro_playback.is_some() {
            return;
        }
        let has_macro = self
            .macro_sequence
            .as_ref()
            .map_or(false, |sequence| !sequence.is_empty());
        if !has_macro {
            let Some(path) = self.prompt_open_macro() else {
                return;
            };
            match read_macro_file(&path) {
                Ok(sequence) if !sequence.is_empty() => {
                    let name = path
                        .file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_default();
                    self.macro_info = format!("{name} · {} соб.", sequence.len());
                    self.macro_sequence = Some(sequence);
                }
                Ok(_) => {
                    show_message(
                        self.window,
                        "В выбранном файле нет событий макроса.",
                        MB_OK | MB_ICONWARNING,
                    );
                    self.set_status("● ФАЙЛ ПУСТ", COLOR_AMBER);
                    return;
                }
                Err(error) => {
                    show_message(
                        self.window,
                        &format!("Не удалось прочитать макрос: {error}"),
                        MB_OK | MB_ICONERROR,
                    );
                    self.set_status("● ОШИБКА ФАЙЛА", COLOR_RED);
                    return;
                }
            }
        }
        let Some(sequence) = self.macro_sequence.clone() else {
            return;
        };
        if self.worker.is_some() {
            self.finish_worker(false);
        }

        self.click_count.store(0, Ordering::Relaxed);
        self.shown_clicks = 0;
        self.last_sample_clicks = 0;
        self.last_sample_at = Instant::now();
        self.macro_running.store(true, Ordering::Release);

        let running = Arc::clone(&self.macro_running);
        let loop_flag = Arc::clone(&self.loop_flag);
        let click_count = Arc::clone(&self.click_count);
        match thread::Builder::new()
            .name("autoclicker-macro".to_owned())
            .spawn(move || macro_worker(sequence, running, loop_flag, click_count))
        {
            Ok(worker) => {
                self.macro_playback = Some(worker);
                self.set_status("● ВОСПРОИЗВЕДЕНИЕ", COLOR_ACCENT);
                self.update_macro_controls();
                self.repaint();
            }
            Err(_) => {
                self.macro_running.store(false, Ordering::Release);
                self.set_status("● ОШИБКА ПОТОКА", COLOR_RED);
                show_message(
                    self.window,
                    "Не удалось запустить поток воспроизведения макроса.",
                    MB_OK | MB_ICONERROR,
                );
            }
        }
    }

    fn stop_macro(&mut self) {
        if self.recording {
            self.finalize_recording();
            return;
        }
        if self.macro_playback.is_some() {
            // The worker releases any held button/keys and exits; `refresh`
            // joins it and restores the idle state.
            self.macro_running.store(false, Ordering::Release);
            self.set_status("● ОСТАНОВЛЕНО", COLOR_MUTED);
        }
    }

    fn toggle_loop(&mut self) {
        if self.recording || self.macro_playback.is_some() {
            return;
        }
        self.loop_enabled = !self.loop_enabled;
        self.loop_flag.store(self.loop_enabled, Ordering::Release);
        self.update_macro_controls();
    }

    fn update_macro_controls(&self) {
        let is_recording = self.recording;
        let is_playing = self.macro_playback.is_some();
        unsafe {
            EnableWindow(self.record_button, win_bool(!is_playing));
            EnableWindow(self.play_button, win_bool(!is_recording && !is_playing));
            EnableWindow(self.stop_button, win_bool(is_recording || is_playing));
            EnableWindow(self.loop_button, win_bool(!is_recording && !is_playing));
        }
        self.repaint();
    }

    fn apply_dpi_change(&mut self, new_dpi: u32, suggested: *const Rect) {
        if new_dpi == 0 || new_dpi == self.dpi {
            return;
        }
        self.dpi = new_dpi;
        self.rebuild_fonts();
        self.layout_controls();
        if !suggested.is_null() {
            let rect = unsafe { *suggested };
            unsafe {
                MoveWindow(
                    self.window,
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    1,
                );
            }
        }
        self.repaint();
    }

    fn rebuild_fonts(&mut self) {
        unsafe {
            for font in [
                self.header_font,
                self.section_font,
                self.small_font,
                self.button_font,
                self.value_font,
                self.stat_font,
                self.power_font,
            ] {
                DeleteObject(font as HGDIOBJ);
            }
        }
        let dpi = self.dpi;
        self.header_font = create_ui_font(-22, FW_SEMIBOLD, dpi);
        self.section_font = create_ui_font(-15, FW_SEMIBOLD, dpi);
        self.small_font = create_ui_font(-13, FW_NORMAL, dpi);
        self.button_font = create_ui_font(-15, FW_SEMIBOLD, dpi);
        self.value_font = create_ui_font(-20, FW_SEMIBOLD, dpi);
        self.stat_font = create_ui_font(-30, FW_SEMIBOLD, dpi);
        self.power_font = create_ui_font_family(-56, FW_NORMAL, dpi, "Segoe UI Symbol");
        self.assign_fonts();
    }

    fn layout_controls(&self) {
        let dpi = self.dpi;
        for &(hwnd, x, y, width, height) in &self.layout {
            unsafe {
                MoveWindow(
                    hwnd,
                    scale_value(x, dpi),
                    scale_value(y, dpi),
                    scale_value(width, dpi),
                    scale_value(height, dpi),
                    1,
                );
            }
        }
    }

    fn prompt_save_macro(&self) -> Option<PathBuf> {
        let filter = wide(&format!(
            "{MACRO_FILE_DESCRIPTION}\0*.{MACRO_FILE_EXTENSION}\0Все файлы\0*.*\0\0"
        ));
        let title = wide("Сохранить макрос");
        let default_extension = wide(MACRO_FILE_EXTENSION);
        let mut file_buffer = vec![0u16; 32_768];
        let mut params = OpenFileNameW {
            struct_size: size_of::<OpenFileNameW>() as UINT,
            owner: self.window,
            instance: null_mut(),
            filter: filter.as_ptr(),
            custom_filter: null(),
            max_custom_filter: 0,
            filter_index: 1,
            file: file_buffer.as_mut_ptr(),
            max_file: file_buffer.len() as UINT,
            file_title: null(),
            max_file_title: 0,
            initial_dir: null(),
            title: title.as_ptr(),
            flags: OFN_OVERWRITEPROMPT | OFN_EXPLORER,
            file_offset: 0,
            file_extension: 0,
            default_extension: default_extension.as_ptr(),
            cust_data: 0,
            hook_proc: null(),
            template_name: null(),
            reserved: null_mut(),
            reserved2: 0,
            flags_ex: 0,
        };
        if unsafe { GetSaveFileNameW(&mut params) } == 0 {
            return None;
        }
        let mut path = PathBuf::from(OsString::from_wide(&wide_buffer(&file_buffer)));
        if path.extension().and_then(|ext| ext.to_str()) != Some(MACRO_FILE_EXTENSION) {
            path.set_extension(MACRO_FILE_EXTENSION);
        }
        Some(path)
    }

    fn prompt_open_macro(&self) -> Option<PathBuf> {
        let filter = wide(&format!(
            "{MACRO_FILE_DESCRIPTION}\0*.{MACRO_FILE_EXTENSION}\0Все файлы\0*.*\0\0"
        ));
        let title = wide("Открыть макрос");
        let mut file_buffer = vec![0u16; 32_768];
        let mut params = OpenFileNameW {
            struct_size: size_of::<OpenFileNameW>() as UINT,
            owner: self.window,
            instance: null_mut(),
            filter: filter.as_ptr(),
            custom_filter: null(),
            max_custom_filter: 0,
            filter_index: 1,
            file: file_buffer.as_mut_ptr(),
            max_file: file_buffer.len() as UINT,
            file_title: null(),
            max_file_title: 0,
            initial_dir: null(),
            title: title.as_ptr(),
            flags: OFN_EXPLORER,
            file_offset: 0,
            file_extension: 0,
            default_extension: null(),
            cust_data: 0,
            hook_proc: null(),
            template_name: null(),
            reserved: null_mut(),
            reserved2: 0,
            flags_ex: 0,
        };
        if unsafe { GetOpenFileNameW(&mut params) } == 0 {
            return None;
        }
        Some(PathBuf::from(OsString::from_wide(&wide_buffer(
            &file_buffer,
        ))))
    }

    fn set_status(&mut self, text: &str, color: u32) {
        self.status_text = text.to_owned();
        self.status_color = color;
        let rect = STATUS_PILL;
        unsafe {
            InvalidateRect(self.window, &rect, 0);
        }
    }

    fn invalidate_stats(&self) {
        let rect = STATS_PANEL;
        unsafe {
            InvalidateRect(self.window, &rect, 0);
        }
    }

    fn repaint(&self) {
        unsafe {
            InvalidateRect(self.window, null(), 1);
            for control in [
                self.maximum_radio,
                self.custom_radio,
                self.left_radio,
                self.right_radio,
                self.middle_radio,
                self.record_button,
                self.play_button,
                self.stop_button,
                self.loop_button,
                self.start_button,
            ] {
                InvalidateRect(control, null(), 0);
            }
        }
    }

    /// Paints the whole redesigned UI: header with status pill, three
    /// surface cards on the left (speed / mouse button / macro), and the
    /// power control with stat tiles on the right.
    fn paint(&self) {
        unsafe {
            let px = |value: i32| scale_value(value, self.dpi);
            let mut paint: PaintStruct = zeroed();
            let hdc = BeginPaint(self.window, &mut paint);
            let client = Rect {
                left: 0,
                top: 0,
                right: px(CLIENT_WIDTH),
                bottom: px(CLIENT_HEIGHT),
            };
            FillRect(hdc, &client, self.background_brush);
            SetBkMode(hdc, GDI_TRANSPARENT);

            // Header: app mark, product name, version, status pill.
            if !self.large_icon.is_null() {
                DrawIconEx(
                    hdc,
                    px(24),
                    px(20),
                    self.large_icon,
                    px(32),
                    px(32),
                    0,
                    null_mut(),
                    0,
                );
            } else {
                let old_brush = SelectObject(hdc, self.accent_brush as HGDIOBJ);
                let old_pen = SelectObject(hdc, self.accent_pen as HGDIOBJ);
                RoundRect(hdc, px(24), px(20), px(56), px(52), px(8), px(8));
                SelectObject(hdc, old_pen);
                SelectObject(hdc, old_brush);
            }

            // The header font is never restored mid-paint: every later
            // block selects its own font before drawing.
            let _ = SelectObject(hdc, self.header_font as HGDIOBJ);
            SetTextColor(hdc, COLOR_TEXT);
            let title = wide("AutoClicker");
            let mut title_rect = Rect {
                left: px(66),
                top: px(16),
                right: px(386),
                bottom: px(54),
            };
            DrawTextW(
                hdc,
                title.as_ptr(),
                -1,
                &mut title_rect,
                DT_VCENTER | DT_SINGLELINE,
            );

            // The version string sits right behind the title; measure it
            // first so it hugs the word instead of a fixed offset.
            let version = wide(&format!("v{}", env!("CARGO_PKG_VERSION")));
            let mut measure = Rect {
                left: 0,
                top: 0,
                right: px(200),
                bottom: px(40),
            };
            DrawTextW(
                hdc,
                version.as_ptr(),
                -1,
                &mut measure,
                DT_CALCRECT | DT_SINGLELINE,
            );
            let version_left = px(66) + (measure.right - measure.left) + px(10);
            let mut version_rect = Rect {
                left: version_left,
                top: px(26),
                right: version_left + px(160),
                bottom: px(48),
            };
            DrawTextW(
                hdc,
                version.as_ptr(),
                -1,
                &mut version_rect,
                DT_LEFT | DT_SINGLELINE,
            );

            // Status pill: surface capsule with the coloured status string.
            let old_brush = SelectObject(hdc, self.option_brush as HGDIOBJ);
            let old_pen = SelectObject(hdc, self.border_pen as HGDIOBJ);
            let pill = STATUS_PILL;
            RoundRect(
                hdc,
                px(pill.left),
                px(pill.top),
                px(pill.right),
                px(pill.bottom),
                px(18),
                px(18),
            );
            SelectObject(hdc, old_pen);
            SelectObject(hdc, old_brush);
            let old_font = SelectObject(hdc, self.button_font as HGDIOBJ);
            SetTextColor(hdc, self.status_color);
            let status = wide(&self.status_text);
            let mut pill_text = Rect {
                left: px(pill.left + 10),
                top: px(pill.top),
                right: px(pill.right - 10),
                bottom: px(pill.bottom),
            };
            DrawTextW(
                hdc,
                status.as_ptr(),
                -1,
                &mut pill_text,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );

            // Left column cards and their inset containers.
            let old_pen = SelectObject(hdc, self.border_pen as HGDIOBJ);
            let old_card = SelectObject(hdc, self.card_brush as HGDIOBJ);
            RoundRect(hdc, px(24), px(100), px(536), px(286), px(16), px(16));
            RoundRect(hdc, px(24), px(302), px(536), px(398), px(16), px(16));
            RoundRect(hdc, px(24), px(414), px(536), px(526), px(16), px(16));
            SelectObject(hdc, self.option_brush as HGDIOBJ);
            RoundRect(hdc, px(44), px(142), px(516), px(186), px(12), px(12));
            RoundRect(hdc, px(44), px(338), px(516), px(378), px(12), px(12));
            RoundRect(hdc, px(44), px(224), px(516), px(268), px(12), px(12));
            SelectObject(hdc, old_card);
            SelectObject(hdc, old_pen);

            // Section captions on the cards.
            let old_font = SelectObject(hdc, self.section_font as HGDIOBJ);
            SetTextColor(hdc, COLOR_MUTED);
            let mut label = Rect {
                left: px(44),
                top: 0,
                right: px(300),
                bottom: 0,
            };
            for (caption_text, top) in [("СКОРОСТЬ", 112), ("КНОПКА МЫШИ", 312), ("МАКРОС", 426)]
            {
                label.top = px(top);
                label.bottom = px(top + 22);
                let caption = wide(caption_text);
                DrawTextW(
                    hdc,
                    caption.as_ptr(),
                    -1,
                    &mut label,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                );
            }

            // Small painted texts: edit caption, macro info, hotkey hint.
            let old_font = SelectObject(hdc, self.small_font as HGDIOBJ);
            SetTextColor(hdc, COLOR_MUTED);
            let mut small = Rect {
                left: px(44),
                top: px(196),
                right: px(516),
                bottom: px(216),
            };
            let caption = wide("КЛИКОВ В СЕКУНДУ · БЕЗ ЛИМИТА");
            DrawTextW(
                hdc,
                caption.as_ptr(),
                -1,
                &mut small,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );
            small.left = px(200);
            small.right = px(516);
            let macro_info = wide(&self.macro_info);
            DrawTextW(
                hdc,
                macro_info.as_ptr(),
                -1,
                &mut small,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
            );
            small.left = px(560);
            small.right = px(936);
            small.top = px(512);
            small.bottom = px(532);
            let hint = wide("F6 — старт/стоп кликов · F7 — запись макроса");
            DrawTextW(
                hdc,
                hint.as_ptr(),
                -1,
                &mut small,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );

            // Stat tiles: click counter and live CPS.
            let old_pen = SelectObject(hdc, self.border_pen as HGDIOBJ);
            let old_card = SelectObject(hdc, self.card_brush as HGDIOBJ);
            RoundRect(hdc, px(568), px(412), px(740), px(488), px(12), px(12));
            RoundRect(hdc, px(756), px(412), px(928), px(488), px(12), px(12));
            SelectObject(hdc, old_pen);
            SelectObject(hdc, old_card);
            let old_font = SelectObject(hdc, self.stat_font as HGDIOBJ);
            SetTextColor(hdc, COLOR_TEXT);
            let counter = format_count(self.shown_clicks);
            let counter = wide(&counter);
            let mut value = Rect {
                left: px(568),
                top: px(416),
                right: px(740),
                bottom: px(452),
            };
            DrawTextW(
                hdc,
                counter.as_ptr(),
                -1,
                &mut value,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            value.left = px(756);
            value.right = px(928);
            let cps = wide(&self.cps_text);
            DrawTextW(
                hdc,
                cps.as_ptr(),
                -1,
                &mut value,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            let old_font = SelectObject(hdc, self.small_font as HGDIOBJ);
            SetTextColor(hdc, COLOR_MUTED);
            value.top = px(454);
            value.bottom = px(472);
            let caption = wide("КЛИКОВ");
            DrawTextW(
                hdc,
                caption.as_ptr(),
                -1,
                &mut value,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            let caption = wide("CPS");
            value.left = px(756);
            value.right = px(928);
            DrawTextW(
                hdc,
                caption.as_ptr(),
                -1,
                &mut value,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            SelectObject(hdc, old_font);
            EndPaint(self.window, &paint);
        }
    }

    fn color_edit(&self, hdc: HDC) -> HBRUSH {
        unsafe {
            SetBkMode(hdc, GDI_OPAQUE);
            SetTextColor(hdc, COLOR_TEXT);
            SetBkColor(hdc, COLOR_SURFACE_2);
        }
        self.option_brush
    }

    /// Owner-drawn buttons: the circular power control and the flat
    /// rounded buttons of the segmented controls and the macro row.
    fn draw_item(&self, draw_item: *const DrawItemStruct) {
        if draw_item.is_null() {
            return;
        }
        let item = unsafe { &*draw_item };
        let id = item.ctl_id as u16;
        let hdc = item.hdc;
        let bounds = item.rc_item;
        let px = |value| scale_value(value, self.dpi);

        unsafe {
            if id == ID_START {
                let running = self.worker.is_some();
                let old_brush = SelectObject(hdc, self.card_brush as HGDIOBJ);
                let old_pen = SelectObject(hdc, self.border_pen as HGDIOBJ);
                Ellipse(
                    hdc,
                    bounds.left + px(2),
                    bounds.top + px(2),
                    bounds.right - px(2),
                    bounds.bottom - px(2),
                );

                if running {
                    let old_ring = SelectObject(hdc, self.accent_pen as HGDIOBJ);
                    Ellipse(
                        hdc,
                        bounds.left + px(14),
                        bounds.top + px(14),
                        bounds.right - px(14),
                        bounds.bottom - px(14),
                    );
                    SelectObject(hdc, old_ring);
                }

                let center_x = (bounds.left + bounds.right) / 2;
                let center_y = (bounds.top + bounds.bottom) / 2;

                // Power glyph on top, caption below, mode hint underneath.
                let old_font = SelectObject(hdc, self.power_font as HGDIOBJ);
                SetTextColor(hdc, if running { COLOR_ACCENT } else { COLOR_MUTED });
                let power_glyph = wide("⏻");
                let mut icon_rect = Rect {
                    left: center_x - px(48),
                    top: center_y - px(84),
                    right: center_x + px(48),
                    bottom: center_y - px(4),
                };
                DrawTextW(
                    hdc,
                    power_glyph.as_ptr(),
                    -1,
                    &mut icon_rect,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );

                let old_font = SelectObject(hdc, self.button_font as HGDIOBJ);
                SetTextColor(hdc, COLOR_TEXT);
                let caption = wide(if running {
                    "ОСТАНОВИТЬ"
                } else {
                    "СТАРТ"
                });
                let mut caption_rect = Rect {
                    left: center_x - px(90),
                    top: center_y + px(16),
                    right: center_x + px(90),
                    bottom: center_y + px(40),
                };
                DrawTextW(
                    hdc,
                    caption.as_ptr(),
                    -1,
                    &mut caption_rect,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );

                let old_font = SelectObject(hdc, self.small_font as HGDIOBJ);
                SetTextColor(hdc, COLOR_MUTED);
                let mode_text = if self.is_maximum {
                    "МАКСИМУМ".to_owned()
                } else {
                    let requested = read_text(self.cps_edit);
                    // Count and slice by chars, not bytes: with panic = "abort"
                    // a mis-slice here would kill the whole process over a
                    // cosmetic label, so never index the string blindly.
                    let short_rate = if requested.chars().count() > 10 {
                        let truncated: String = requested.chars().take(9).collect();
                        format!("{truncated}…")
                    } else {
                        requested
                    };
                    format!("{short_rate} CPS")
                };
                let mode_text = wide(&mode_text);
                let mut mode_rect = Rect {
                    left: center_x - px(100),
                    top: center_y + px(44),
                    right: center_x + px(100),
                    bottom: center_y + px(64),
                };
                DrawTextW(
                    hdc,
                    mode_text.as_ptr(),
                    -1,
                    &mut mode_rect,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
                SelectObject(hdc, old_font);
                SelectObject(hdc, old_pen);
                SelectObject(hdc, old_brush);
            } else {
                let (caption, selected) = match id {
                    ID_MAXIMUM => ("Максимум", self.is_maximum),
                    ID_CUSTOM => ("Своя частота", !self.is_maximum),
                    ID_LEFT => ("Левая", matches!(self.mouse_button, MouseButton::Left)),
                    ID_RIGHT => ("Правая", matches!(self.mouse_button, MouseButton::Right)),
                    ID_MIDDLE => ("Средняя", matches!(self.mouse_button, MouseButton::Middle)),
                    ID_RECORD => ("Запись", self.recording),
                    ID_PLAY => ("Играть", false),
                    ID_STOP => ("Стоп", false),
                    ID_LOOP => ("Цикл", self.loop_enabled),
                    _ => ("", false),
                };
                let disabled = item.item_state & ODS_DISABLED != 0;
                let pressed = item.item_state & ODS_SELECTED != 0;
                // Selected chips use the accent fill; while the macro buttons
                // hold their special states (recording = red, loop = amber)
                // they keep their colour instead of going accent-filled.
                let fill = if id == ID_RECORD && self.recording {
                    Some(self.record_brush)
                } else if id == ID_LOOP && self.loop_enabled {
                    Some(self.amber_brush)
                } else if selected {
                    Some(self.accent_brush)
                } else if pressed {
                    Some(self.stop_brush)
                } else if disabled {
                    Some(self.background_brush)
                } else {
                    None
                };
                if let Some(brush) = fill {
                    let old_brush = SelectObject(hdc, brush as HGDIOBJ);
                    RoundRect(
                        hdc,
                        bounds.left,
                        bounds.top,
                        bounds.right,
                        bounds.bottom,
                        px(10),
                        px(10),
                    );
                    SelectObject(hdc, old_brush);
                }
                let old_font = SelectObject(hdc, self.button_font as HGDIOBJ);
                SetBkMode(hdc, GDI_TRANSPARENT);
                // Coloured fills keep light text; the accent fill is the only
                // one dark enough to need dark text for contrast.
                let text_color = if fill == Some(self.accent_brush) {
                    COLOR_BACKGROUND
                } else {
                    COLOR_TEXT
                };
                SetTextColor(hdc, text_color);
                let caption = wide(caption);
                let mut text_rect = Rect {
                    left: bounds.left + px(6),
                    top: bounds.top,
                    right: bounds.right - px(6),
                    bottom: bounds.bottom,
                };
                DrawTextW(
                    hdc,
                    caption.as_ptr(),
                    -1,
                    &mut text_rect,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
                SelectObject(hdc, old_font);
            }

            if item.item_state & ODS_FOCUS != 0 {
                let mut focus_rect = bounds;
                focus_rect.left += px(4);
                focus_rect.top += px(4);
                focus_rect.right -= px(4);
                focus_rect.bottom -= px(4);
                DrawFocusRect(hdc, &focus_rect);
            }
        }
    }

    fn load_application_icon(&mut self) {
        let Some(icon_path) = find_icon_path() else {
            return;
        };
        let path_wide: Vec<u16> = icon_path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        self.large_icon = unsafe {
            LoadImageW(
                null_mut(),
                path_wide.as_ptr(),
                IMAGE_ICON,
                32,
                32,
                LR_LOADFROMFILE,
            )
        };
        self.small_icon = unsafe {
            LoadImageW(
                null_mut(),
                path_wide.as_ptr(),
                IMAGE_ICON,
                16,
                16,
                LR_LOADFROMFILE,
            )
        };

        if !self.large_icon.is_null() {
            unsafe {
                SendMessageW(self.window, WM_SETICON, ICON_BIG, self.large_icon as isize);
            }
        }
        if !self.small_icon.is_null() {
            unsafe {
                SendMessageW(
                    self.window,
                    WM_SETICON,
                    ICON_SMALL,
                    self.small_icon as isize,
                );
            }
        }
    }

    fn shutdown(&mut self) {
        self.finish_worker(true);
        if self.recording {
            self.recording = false;
            unsafe {
                if !self.mouse_hook.is_null() {
                    UnhookWindowsHookEx(self.mouse_hook);
                    self.mouse_hook = null_mut();
                }
                if !self.keyboard_hook.is_null() {
                    UnhookWindowsHookEx(self.keyboard_hook);
                    self.keyboard_hook = null_mut();
                }
                lock_record_context().active = false;
            }
        }
        if self.macro_playback.is_some() {
            self.macro_running.store(false, Ordering::Release);
            if let Some(worker) = self.macro_playback.take() {
                let _ = worker.join();
            }
        }
        if self.hotkey_registered {
            unsafe {
                UnregisterHotKey(self.window, HOTKEY_ID);
            }
            self.hotkey_registered = false;
        }
        if self.record_hotkey_registered {
            unsafe {
                UnregisterHotKey(self.window, HOTKEY_RECORD_ID);
            }
            self.record_hotkey_registered = false;
        }
        if self.timer_registered {
            unsafe {
                KillTimer(self.window, TIMER_ID);
            }
            self.timer_registered = false;
        }
    }
}

impl Drop for AppState {
    fn drop(&mut self) {
        unsafe {
            if !self.large_icon.is_null() {
                DestroyIcon(self.large_icon);
            }
            if !self.small_icon.is_null() && self.small_icon != self.large_icon {
                DestroyIcon(self.small_icon);
            }
            for object in [
                self.background_brush as HGDIOBJ,
                self.card_brush as HGDIOBJ,
                self.option_brush as HGDIOBJ,
                self.accent_brush as HGDIOBJ,
                self.stop_brush as HGDIOBJ,
                self.record_brush as HGDIOBJ,
                self.amber_brush as HGDIOBJ,
                self.border_pen as HGDIOBJ,
                self.accent_pen as HGDIOBJ,
                self.header_font as HGDIOBJ,
                self.section_font as HGDIOBJ,
                self.small_font as HGDIOBJ,
                self.button_font as HGDIOBJ,
                self.value_font as HGDIOBJ,
                self.stat_font as HGDIOBJ,
                self.power_font as HGDIOBJ,
            ] {
                if !object.is_null() {
                    DeleteObject(object);
                }
            }
        }
    }
}

fn click_worker(
    speed: SpeedMode,
    button: MouseButton,
    running: Arc<AtomicBool>,
    click_count: Arc<AtomicU64>,
    worker_failed: Arc<AtomicBool>,
) {
    let priority = match &speed {
        SpeedMode::Maximum => THREAD_PRIORITY_ABOVE_NORMAL,
        SpeedMode::FixedCps(rate) if rate.interval().is_zero() => THREAD_PRIORITY_ABOVE_NORMAL,
        SpeedMode::FixedCps(_) => THREAD_PRIORITY_NORMAL,
    };
    unsafe {
        SetThreadPriority(GetCurrentThread(), priority);
    }
    match speed {
        SpeedMode::Maximum => run_at_maximum(button, &running, &click_count, &worker_failed),
        SpeedMode::FixedCps(rate) => {
            let interval = rate.interval();
            if interval.is_zero() {
                run_at_maximum(button, &running, &click_count, &worker_failed);
            } else {
                run_at_fixed_rate(button, interval, &running, &click_count, &worker_failed);
            }
        }
    }
    running.store(false, Ordering::Release);
}

fn run_at_maximum(
    button: MouseButton,
    running: &AtomicBool,
    click_count: &AtomicU64,
    worker_failed: &AtomicBool,
) {
    let events = maximum_click_batch(button);
    let event_total = events.len() as u32;

    while running.load(Ordering::Acquire) {
        let sent = unsafe { SendInput(event_total, events.as_ptr(), size_of::<Input>() as i32) };
        let completed_clicks = sent / 2;
        if completed_clicks != 0 {
            click_count.fetch_add(u64::from(completed_clicks), Ordering::Relaxed);
        }
        if sent != event_total {
            release_if_needed(button, sent);
            worker_failed.store(true, Ordering::Release);
            break;
        }
    }
}

fn run_at_fixed_rate(
    button: MouseButton,
    interval: Duration,
    running: &AtomicBool,
    click_count: &AtomicU64,
    worker_failed: &AtomicBool,
) {
    let events = click_events(button);
    let mut deadline = Instant::now();

    while running.load(Ordering::Acquire) {
        if !wait_until(deadline, running) || !running.load(Ordering::Acquire) {
            break;
        }

        let sent = unsafe { SendInput(2, events.as_ptr(), size_of::<Input>() as i32) };
        if sent == 2 {
            click_count.fetch_add(1, Ordering::Relaxed);
        } else {
            release_if_needed(button, sent);
            worker_failed.store(true, Ordering::Release);
            break;
        }

        deadline += interval;
        let now = Instant::now();
        if deadline <= now {
            // Do not issue catch-up bursts after the OS or target application falls behind.
            deadline = now + interval;
        }
    }
}

fn release_if_needed(button: MouseButton, sent_events: u32) {
    if sent_events % 2 == 1 {
        let (_, up_flag) = button_flags(button);
        let release = mouse_input(up_flag);
        unsafe {
            SendInput(1, &release, size_of::<Input>() as i32);
        }
    }
}

/// Replays a recorded macro with its original timings. `loop_flag` makes the
/// sequence start over when it reaches the end; `running` doubles as the
/// stop signal. Any mouse button or key still held when playback is
/// interrupted is released before the worker exits.
fn macro_worker(
    sequence: MacroSequence,
    running: Arc<AtomicBool>,
    loop_flag: Arc<AtomicBool>,
    click_count: Arc<AtomicU64>,
) {
    let virtual_screen = virtual_screen_rect();
    let events = sequence.events;

    'loops: loop {
        let start = Instant::now();
        let mut held_button: Option<MouseButton> = None;
        let mut held_keys: Vec<(u16, u16, bool)> = Vec::new();
        let mut failed = false;

        for event in &events {
            let deadline = start + Duration::from_millis(event.at_ms());
            if !wait_until(deadline, &running) || !running.load(Ordering::Acquire) {
                break;
            }

            let sent = match event {
                MacroEvent::Move { x, y, .. } => {
                    let (nx, ny) = absolute_mouse_coords(
                        *x,
                        *y,
                        virtual_screen.0,
                        virtual_screen.1,
                        virtual_screen.2,
                        virtual_screen.3,
                    );
                    let input = mouse_event(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, nx, ny, 0);
                    unsafe { SendInput(1, &input, size_of::<Input>() as i32) }
                }
                MacroEvent::MouseDown { button, .. } => {
                    let (down_flag, _) = button_flags(*button);
                    let input = mouse_input(down_flag);
                    let sent = unsafe { SendInput(1, &input, size_of::<Input>() as i32) };
                    if sent == 1 {
                        held_button = Some(*button);
                        click_count.fetch_add(1, Ordering::Relaxed);
                    }
                    sent
                }
                MacroEvent::MouseUp { button, .. } => {
                    let (_, up_flag) = button_flags(*button);
                    let input = mouse_input(up_flag);
                    let sent = unsafe { SendInput(1, &input, size_of::<Input>() as i32) };
                    if sent == 1 {
                        held_button = None;
                    }
                    sent
                }
                MacroEvent::Wheel { delta, .. } => {
                    // Negative deltas keep their bit pattern; SendInput
                    // interprets mouseData as a signed wheel delta.
                    let input = mouse_event(MOUSEEVENTF_WHEEL, 0, 0, *delta as u32);
                    unsafe { SendInput(1, &input, size_of::<Input>() as i32) }
                }
                MacroEvent::KeyDown {
                    vk, scan, extended, ..
                } => {
                    let input = key_input(*vk, *scan, *extended, false);
                    let sent = unsafe { SendInput(1, &input, size_of::<Input>() as i32) };
                    if sent == 1 && !held_keys.contains(&(*vk, *scan, *extended)) {
                        held_keys.push((*vk, *scan, *extended));
                    }
                    sent
                }
                MacroEvent::KeyUp {
                    vk, scan, extended, ..
                } => {
                    let input = key_input(*vk, *scan, *extended, true);
                    let sent = unsafe { SendInput(1, &input, size_of::<Input>() as i32) };
                    if sent == 1 {
                        held_keys.retain(|held| held != &(*vk, *scan, *extended));
                    }
                    sent
                }
            };
            if sent != 1 {
                failed = true;
                break;
            }
        }

        release_held_macro_inputs(held_button, &held_keys);
        if failed || !running.load(Ordering::Acquire) {
            break;
        }
        if !loop_flag.load(Ordering::Acquire) {
            break 'loops;
        }
    }

    running.store(false, Ordering::Release);
}

fn release_held_macro_inputs(button: Option<MouseButton>, keys: &[(u16, u16, bool)]) {
    if let Some(button) = button {
        let (_, up_flag) = button_flags(button);
        let release = mouse_input(up_flag);
        unsafe {
            SendInput(1, &release, size_of::<Input>() as i32);
        }
    }
    for &(vk, scan, extended) in keys {
        let release = key_input(vk, scan, extended, true);
        unsafe {
            SendInput(1, &release, size_of::<Input>() as i32);
        }
    }
}

fn virtual_screen_rect() -> (i32, i32, i32, i32) {
    unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

/// Shared state of an active recording. Low-level hooks run on the UI thread
/// (the thread that installed them), and so does every reader of this
/// context, but a `Mutex` keeps the invariant explicit and poison-safe.
/// The window handle is stored as `isize` because raw pointers are not
/// `Sync`, which a `static` would require.
struct RecordContext {
    active: bool,
    window: isize,
    start_ms: u64,
    events: Vec<MacroEvent>,
    last_pos: Option<(i32, i32)>,
}

static RECORD_CONTEXT: Mutex<RecordContext> = Mutex::new(RecordContext {
    active: false,
    window: 0,
    start_ms: 0,
    events: Vec::new(),
    last_pos: None,
});

fn lock_record_context() -> std::sync::MutexGuard<'static, RecordContext> {
    RECORD_CONTEXT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Records a position change, skipping duplicates so playback does not spam
/// the cursor with identical moves.
fn record_move(context: &mut RecordContext, x: i32, y: i32, at_ms: u64) {
    if context.last_pos == Some((x, y)) {
        return;
    }
    context.last_pos = Some((x, y));
    context.events.push(MacroEvent::Move { at_ms, x, y });
}

unsafe extern "system" fn mouse_ll_proc(code: i32, w_param: WPARAM, l_param: LPARAM) -> LRESULT {
    if code == HC_ACTION && l_param != 0 {
        let data = unsafe { *(l_param as *const MsLLHookStruct) };
        let injected = data.flags & LLMHF_INJECTED != 0;
        let message = (w_param & 0xFFFF) as UINT;
        let is_input_message = matches!(
            message,
            WM_MOUSEMOVE
                | WM_LBUTTONDOWN
                | WM_LBUTTONUP
                | WM_RBUTTONDOWN
                | WM_RBUTTONUP
                | WM_MBUTTONDOWN
                | WM_MBUTTONUP
                | WM_MOUSEWHEEL
        );
        if !injected && is_input_message {
            let mut context = lock_record_context();
            // Short-circuit before touching the window tree when idle: the
            // mouse hook fires for every movement on the whole system.
            if context.active {
                let point = data.pt;
                let hovered = unsafe { WindowFromPoint(point) };
                let over_own_window = !hovered.is_null()
                    && unsafe { GetAncestor(hovered, GA_ROOT) } as isize == context.window;
                if !over_own_window {
                    let at_ms = now_millis().saturating_sub(context.start_ms);
                    let (x, y) = (data.pt.x, data.pt.y);
                    match message {
                        WM_MOUSEMOVE => record_move(&mut context, x, y, at_ms),
                        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                            record_move(&mut context, x, y, at_ms);
                            let button = match message {
                                WM_LBUTTONDOWN => MouseButton::Left,
                                WM_RBUTTONDOWN => MouseButton::Right,
                                _ => MouseButton::Middle,
                            };
                            context.events.push(MacroEvent::MouseDown { at_ms, button });
                        }
                        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
                            record_move(&mut context, x, y, at_ms);
                            let button = match message {
                                WM_LBUTTONUP => MouseButton::Left,
                                WM_RBUTTONUP => MouseButton::Right,
                                _ => MouseButton::Middle,
                            };
                            context.events.push(MacroEvent::MouseUp { at_ms, button });
                        }
                        WM_MOUSEWHEEL => {
                            record_move(&mut context, x, y, at_ms);
                            // The wheel delta travels in the high word of
                            // mouseData as a signed 16-bit value.
                            let delta = ((data.mouse_data >> 16) as i16) as i32;
                            context.events.push(MacroEvent::Wheel { at_ms, delta });
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, w_param, l_param) }
}

unsafe extern "system" fn keyboard_ll_proc(code: i32, w_param: WPARAM, l_param: LPARAM) -> LRESULT {
    if code == HC_ACTION && l_param != 0 {
        let data = unsafe { *(l_param as *const KbdLLHookStruct) };
        let injected = data.flags & (LLKHF_INJECTED | LLKHF_LOWER_IL_INJECTED) != 0;
        let message = (w_param & 0xFFFF) as UINT;
        let is_key_message = matches!(message, WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP);
        if !injected && is_key_message {
            let mut context = lock_record_context();
            // Only record while another window has focus: keystrokes typed
            // into AutoClicker's own controls are not part of the macro.
            if context.active && unsafe { GetForegroundWindow() } as isize != context.window {
                let at_ms = now_millis().saturating_sub(context.start_ms);
                let vk = data.vk_code as u16;
                let scan = data.scan_code as u16;
                let extended = data.flags & LLKHF_EXTENDED != 0;
                match message {
                    WM_KEYDOWN | WM_SYSKEYDOWN => context.events.push(MacroEvent::KeyDown {
                        at_ms,
                        vk,
                        scan,
                        extended,
                    }),
                    WM_KEYUP | WM_SYSKEYUP => context.events.push(MacroEvent::KeyUp {
                        at_ms,
                        vk,
                        scan,
                        extended,
                    }),
                    _ => {}
                }
            }
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, w_param, l_param) }
}

fn write_macro_file(path: &Path, sequence: &MacroSequence) -> std::io::Result<()> {
    std::fs::write(path, sequence.to_text())
}

fn read_macro_file(path: &Path) -> Result<MacroSequence, crate::sequence::MacroFileError> {
    let text = std::fs::read_to_string(path).map_err(crate::sequence::MacroFileError::Io)?;
    MacroSequence::from_text(&text)
}

/// Reads a NUL-terminated wide string produced by the file dialogs.
fn wide_buffer(buffer: &[u16]) -> Vec<u16> {
    let end = buffer
        .iter()
        .position(|&character| character == 0)
        .unwrap_or(buffer.len());
    buffer[..end].to_vec()
}

/// Ensures only one AutoClicker instance runs at a time: a second launch
/// explains itself instead of competing for the global F6/F7 hotkeys.
fn acquire_single_instance() -> bool {
    const MUTEX_NAME: &str = "Local\\AutoClicker.SingleInstance";
    let name = wide(MUTEX_NAME);
    let mutex = unsafe { CreateMutexW(null(), 1, name.as_ptr()) };
    if mutex.is_null() {
        // Without a mutex we cannot enforce single-instance; do not block
        // startup over it.
        return true;
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        show_message(
            null_mut(),
            "AutoClicker уже запущен. Найдите его окно на панели задач.",
            MB_OK | MB_ICONWARNING,
        );
        return false;
    }
    true
}

/// With `panic = "abort"` an unhandled panic would kill the process without
/// a trace; this hook shows a message box with the panic location instead.
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let mut message = String::from("AutoClicker аварийно завершился.");
        if let Some(location) = info.location() {
            message.push_str(&format!(
                "\n{}:{}:{}",
                location.file(),
                location.line(),
                location.column()
            ));
        }
        if let Some(text) = info.payload_as_str() {
            message.push_str("\n");
            message.push_str(text);
        }
        show_message(null_mut(), &message, MB_OK | MB_ICONERROR);
    }));
}

fn system_dpi() -> u32 {
    let dc = unsafe { GetDC(null_mut()) };
    if dc.is_null() {
        return BASE_DPI;
    }
    let dpi = unsafe { GetDeviceCaps(dc, LOGPIXELSX) };
    unsafe {
        ReleaseDC(null_mut(), dc);
    }
    if dpi > 0 {
        dpi as u32
    } else {
        BASE_DPI
    }
}

fn create_ui_font(height: i32, weight: i32, dpi: u32) -> HFONT {
    create_ui_font_family(height, weight, dpi, "Segoe UI")
}

fn create_ui_font_family(height: i32, weight: i32, dpi: u32, family: &str) -> HFONT {
    let face_name = wide(family);
    unsafe {
        CreateFontW(
            scale_value(height, dpi),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH | FF_DONTCARE,
            face_name.as_ptr(),
        )
    }
}

fn create_control(
    parent: HWND,
    instance: HINSTANCE,
    dpi: u32,
    class_name: &str,
    text: &str,
    style: u32,
    ex_style: u32,
    id: u16,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> HWND {
    let class_name = wide(class_name);
    let text = wide(text);
    let x = scale_value(x, dpi);
    let y = scale_value(y, dpi);
    let width = scale_value(width, dpi);
    let height = scale_value(height, dpi);
    unsafe {
        CreateWindowExW(
            ex_style,
            class_name.as_ptr(),
            text.as_ptr(),
            style,
            x,
            y,
            width,
            height,
            parent,
            id as usize as HMENU,
            instance,
            null_mut(),
        )
    }
}

fn set_control_text(control: HWND, text: &str) {
    let text = wide(text);
    unsafe {
        SetWindowTextW(control, text.as_ptr());
    }
}

fn read_text(control: HWND) -> String {
    let length = unsafe { GetWindowTextLengthW(control) }.max(0) as usize;
    let mut buffer = vec![0u16; length + 1];
    let written = unsafe { GetWindowTextW(control, buffer.as_mut_ptr(), buffer.len() as i32) };
    String::from_utf16_lossy(&buffer[..written.max(0) as usize])
}

fn win_bool(value: bool) -> BOOL {
    if value {
        1
    } else {
        0
    }
}

fn show_message(owner: HWND, message: &str, flags: UINT) {
    let message = wide(message);
    let title = wide("AutoClicker");
    unsafe {
        MessageBoxW(owner, message.as_ptr(), title.as_ptr(), flags);
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn resource_id(id: usize) -> *const u16 {
    id as *const u16
}

unsafe fn app_state_ptr(window: HWND) -> *mut AppState {
    unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) as *mut AppState }
}

fn find_icon_path() -> Option<PathBuf> {
    let mut buffer = vec![0u16; 32_768];
    let length = unsafe { GetModuleFileNameW(null_mut(), buffer.as_mut_ptr(), buffer.len() as u32) }
        as usize;
    if length == 0 || length >= buffer.len() {
        return None;
    }

    let executable = PathBuf::from(OsString::from_wide(&buffer[..length]));
    let mut directory = executable.parent()?.to_path_buf();
    loop {
        let icon = directory.join("assets").join("autoclicker.ico");
        if icon.is_file() {
            return Some(icon);
        }
        if !directory.pop() {
            return None;
        }
    }
}
