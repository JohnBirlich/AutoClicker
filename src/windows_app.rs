#![allow(non_camel_case_types)]

use crate::clicker::{parse_cps, SpeedMode};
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
const SS_CENTER: u32 = 0x0001;
const SS_RIGHT: u32 = 0x0002;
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
const WM_CTLCOLORSTATIC: UINT = 0x0138;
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
const DT_CENTER: u32 = 0x0001;
const DT_VCENTER: u32 = 0x0004;
const DT_SINGLELINE: u32 = 0x0020;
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

const COLOR_BACKGROUND: u32 = rgb(22, 25, 32);
const COLOR_LEFT_PANEL: u32 = rgb(25, 27, 33);
const COLOR_RAIL: u32 = rgb(14, 16, 21);
const COLOR_CARD: u32 = rgb(35, 39, 48);
const COLOR_OPTION: u32 = rgb(45, 50, 61);
const COLOR_BORDER: u32 = rgb(58, 64, 77);
const COLOR_CYAN: u32 = rgb(34, 211, 238);
const COLOR_CYAN_DARK: u32 = rgb(8, 119, 145);
const COLOR_TEXT: u32 = rgb(240, 244, 248);
const COLOR_MUTED: u32 = rgb(148, 159, 177);
const COLOR_RED: u32 = rgb(248, 113, 113);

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
const ID_HEADING: u16 = 1101;
const ID_SUBTITLE: u16 = 1102;
const ID_SPEED_LABEL: u16 = 1103;
const ID_CPS_LABEL: u16 = 1104;
const ID_CPS_RANGE: u16 = 1105;
const ID_MOUSE_LABEL: u16 = 1106;
const ID_STATUS: u16 = 1107;
const ID_COUNTER: u16 = 1108;
const ID_CPS_EDIT: u16 = 1110;
const ID_TARGET: u16 = 1111;
const ID_HINT: u16 = 1112;
const ID_MACRO_LABEL: u16 = 1113;
const THREAD_PRIORITY_NORMAL: i32 = 0;
const THREAD_PRIORITY_ABOVE_NORMAL: i32 = 1;
const CPS_SAMPLE_WINDOW: Duration = Duration::from_secs(1);

struct AppState {
    window: HWND,
    dpi: u32,
    heading_label: HWND,
    subtitle_label: HWND,
    speed_label: HWND,
    maximum_radio: HWND,
    custom_radio: HWND,
    cps_label: HWND,
    cps_range_label: HWND,
    cps_edit: HWND,
    mouse_label: HWND,
    left_radio: HWND,
    right_radio: HWND,
    macro_label: HWND,
    record_button: HWND,
    play_button: HWND,
    stop_button: HWND,
    loop_button: HWND,
    start_button: HWND,
    target_label: HWND,
    status_label: HWND,
    counter_label: HWND,
    hint_label: HWND,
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
    hotkey_registered: bool,
    record_hotkey_registered: bool,
    timer_registered: bool,
    is_maximum: bool,
    mouse_button: MouseButton,
    record_brush: HBRUSH,
    background_brush: HBRUSH,
    left_brush: HBRUSH,
    rail_brush: HBRUSH,
    card_brush: HBRUSH,
    option_brush: HBRUSH,
    accent_brush: HBRUSH,
    stop_brush: HBRUSH,
    border_pen: HPEN,
    accent_pen: HPEN,
    title_font: HFONT,
    section_font: HFONT,
    body_font: HFONT,
    small_font: HFONT,
    button_font: HFONT,
    value_font: HFONT,
    power_font: HFONT,
    nav_font: HFONT,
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
            right: scale_value(980, dpi),
            bottom: scale_value(620, dpi),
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
                        ID_MAXIMUM | ID_CUSTOM | ID_LEFT | ID_RIGHT => {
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
        WM_CTLCOLORSTATIC => {
            let state_ptr = unsafe { app_state_ptr(window) };
            if !state_ptr.is_null() {
                unsafe { &*state_ptr }.color_static(w_param as HDC, l_param as HWND) as LRESULT
            } else {
                0
            }
        }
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
        let title_font = create_ui_font(-30, FW_SEMIBOLD, dpi);
        let section_font = create_ui_font(-17, FW_SEMIBOLD, dpi);
        let body_font = create_ui_font(-16, FW_NORMAL, dpi);
        let small_font = create_ui_font(-14, FW_NORMAL, dpi);
        let button_font = create_ui_font(-16, FW_SEMIBOLD, dpi);
        let value_font = create_ui_font(-24, FW_SEMIBOLD, dpi);
        let power_font = create_ui_font_family(-62, FW_NORMAL, dpi, "Segoe UI Symbol");
        let nav_font = create_ui_font_family(-24, FW_NORMAL, dpi, "Segoe UI Symbol");

        let mut state = Self {
            window,
            dpi,
            heading_label: null_mut(),
            subtitle_label: null_mut(),
            speed_label: null_mut(),
            maximum_radio: null_mut(),
            custom_radio: null_mut(),
            cps_label: null_mut(),
            cps_range_label: null_mut(),
            cps_edit: null_mut(),
            mouse_label: null_mut(),
            left_radio: null_mut(),
            right_radio: null_mut(),
            macro_label: null_mut(),
            record_button: null_mut(),
            play_button: null_mut(),
            stop_button: null_mut(),
            loop_button: null_mut(),
            start_button: null_mut(),
            target_label: null_mut(),
            status_label: null_mut(),
            counter_label: null_mut(),
            hint_label: null_mut(),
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
            hotkey_registered: false,
            record_hotkey_registered: false,
            timer_registered: false,
            is_maximum: true,
            mouse_button: MouseButton::Left,
            record_brush: unsafe { CreateSolidBrush(COLOR_RED) },
            background_brush: unsafe { CreateSolidBrush(COLOR_BACKGROUND) },
            left_brush: unsafe { CreateSolidBrush(COLOR_LEFT_PANEL) },
            rail_brush: unsafe { CreateSolidBrush(COLOR_RAIL) },
            card_brush: unsafe { CreateSolidBrush(COLOR_CARD) },
            option_brush: unsafe { CreateSolidBrush(COLOR_OPTION) },
            accent_brush: unsafe { CreateSolidBrush(COLOR_CYAN) },
            stop_brush: unsafe { CreateSolidBrush(COLOR_CYAN_DARK) },
            border_pen: unsafe { CreatePen(PS_SOLID, scale_value(1, dpi).max(1), COLOR_BORDER) },
            accent_pen: unsafe { CreatePen(PS_SOLID, scale_value(2, dpi).max(1), COLOR_CYAN) },
            title_font,
            section_font,
            body_font,
            small_font,
            button_font,
            value_font,
            power_font,
            nav_font,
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

    fn create_controls(&mut self, instance: HINSTANCE) {
        self.heading_label = self.add_control(
            instance,
            "STATIC",
            "Управление",
            WS_CHILD | WS_VISIBLE,
            ID_HEADING,
            104,
            34,
            360,
            44,
        );
        self.subtitle_label = self.add_control(
            instance,
            "STATIC",
            "Автокликер · быстрый ввод",
            WS_CHILD | WS_VISIBLE,
            ID_SUBTITLE,
            104,
            79,
            360,
            24,
        );
        self.speed_label = self.add_control(
            instance,
            "STATIC",
            "Скорость кликов",
            WS_CHILD | WS_VISIBLE,
            ID_SPEED_LABEL,
            112,
            136,
            300,
            24,
        );
        self.maximum_radio = self.add_control(
            instance,
            "BUTTON",
            "Максимум",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_GROUP | BS_OWNERDRAW,
            ID_MAXIMUM,
            112,
            170,
            166,
            42,
        );
        self.custom_radio = self.add_control(
            instance,
            "BUTTON",
            "Своя частота",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            ID_CUSTOM,
            292,
            170,
            170,
            42,
        );
        self.cps_label = self.add_control(
            instance,
            "STATIC",
            "Кликов в секунду",
            WS_CHILD | WS_VISIBLE,
            ID_CPS_LABEL,
            112,
            231,
            160,
            20,
        );
        self.cps_range_label = self.add_control(
            instance,
            "STATIC",
            "CPS · без лимита",
            WS_CHILD | WS_VISIBLE | SS_RIGHT,
            ID_CPS_RANGE,
            286,
            231,
            176,
            20,
        );
        self.cps_edit = self.add_control(
            instance,
            "EDIT",
            "1000",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_NUMBER | ES_AUTOHSCROLL,
            ID_CPS_EDIT,
            126,
            264,
            322,
            38,
        );
        self.mouse_label = self.add_control(
            instance,
            "STATIC",
            "Кнопка мыши",
            WS_CHILD | WS_VISIBLE,
            ID_MOUSE_LABEL,
            112,
            350,
            300,
            24,
        );
        self.left_radio = self.add_control(
            instance,
            "BUTTON",
            "Левая",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_GROUP | BS_OWNERDRAW,
            ID_LEFT,
            112,
            385,
            166,
            38,
        );
        self.right_radio = self.add_control(
            instance,
            "BUTTON",
            "Правая",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            ID_RIGHT,
            292,
            385,
            170,
            38,
        );
        self.macro_label = self.add_control(
            instance,
            "STATIC",
            "Макрос",
            WS_CHILD | WS_VISIBLE,
            ID_MACRO_LABEL,
            112,
            470,
            200,
            24,
        );
        self.record_button = self.add_control(
            instance,
            "BUTTON",
            "Запись",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_GROUP | BS_OWNERDRAW,
            ID_RECORD,
            104,
            502,
            84,
            44,
        );
        self.play_button = self.add_control(
            instance,
            "BUTTON",
            "Играть",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            ID_PLAY,
            196,
            502,
            84,
            44,
        );
        self.stop_button = self.add_control(
            instance,
            "BUTTON",
            "Стоп",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            ID_STOP,
            288,
            502,
            84,
            44,
        );
        self.loop_button = self.add_control(
            instance,
            "BUTTON",
            "Цикл",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            ID_LOOP,
            380,
            502,
            84,
            44,
        );
        self.start_button = self.add_control(
            instance,
            "BUTTON",
            "Питание",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            ID_START,
            600,
            136,
            280,
            280,
        );
        self.target_label = self.add_control(
            instance,
            "STATIC",
            "Windows · SendInput     ⌄",
            WS_CHILD | WS_VISIBLE | SS_CENTER,
            ID_TARGET,
            596,
            26,
            288,
            42,
        );
        self.status_label = self.add_control(
            instance,
            "STATIC",
            "● ГОТОВ · F6",
            WS_CHILD | WS_VISIBLE | SS_CENTER,
            ID_STATUS,
            596,
            444,
            288,
            24,
        );
        self.counter_label = self.add_control(
            instance,
            "STATIC",
            "Кликов: 0",
            WS_CHILD | WS_VISIBLE | SS_CENTER,
            ID_COUNTER,
            596,
            474,
            288,
            22,
        );
        self.hint_label = self.add_control(
            instance,
            "STATIC",
            "F6 — клики · F7 — запись",
            WS_CHILD | WS_VISIBLE | SS_CENTER,
            ID_HINT,
            596,
            526,
            288,
            22,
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
            SendMessageW(self.heading_label, WM_SETFONT, self.title_font as usize, 1);
            SendMessageW(self.subtitle_label, WM_SETFONT, self.body_font as usize, 1);
            SendMessageW(self.speed_label, WM_SETFONT, self.section_font as usize, 1);
            SendMessageW(self.mouse_label, WM_SETFONT, self.section_font as usize, 1);
            SendMessageW(self.macro_label, WM_SETFONT, self.section_font as usize, 1);
            for control in [
                self.cps_label,
                self.cps_range_label,
                self.status_label,
                self.counter_label,
                self.hint_label,
            ] {
                SendMessageW(control, WM_SETFONT, self.small_font as usize, 1);
            }
            SendMessageW(self.cps_edit, WM_SETFONT, self.value_font as usize, 1);
            SendMessageW(self.target_label, WM_SETFONT, self.body_font as usize, 1);
        }
    }
    fn toggle_clicking(&mut self) {
        if self.recording {
            self.set_status("● ЗАПИСЬ МАКРОСА");
            return;
        }
        if self.macro_playback.is_some() {
            self.set_status("● ВОСПРОИЗВЕДЕНИЕ МАКРОСА");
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
                self.set_status("● ЗАПУЩЕНО");
                self.repaint();
            }
            Err(_) => {
                self.running.store(false, Ordering::Release);
                self.set_running_controls(false);
                self.set_status("● ОШИБКА ПОТОКА");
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
        self.set_running_controls(false);

        if !shutting_down {
            if failed {
                self.set_status("● ОШИБКА · ПРАВА");
            } else {
                self.update_idle_status();
            }
            self.repaint();
        }
    }

    fn refresh(&mut self) {
        let clicks = self.click_count.load(Ordering::Relaxed);
        // Only touch the label when the value changed: the timer fires every
        // 100 ms and SetWindowTextW would invalidate and redraw the static
        // control ten times per second even while the app is idle.
        if clicks != self.shown_clicks {
            self.shown_clicks = clicks;
            self.set_counter(&format!("Кликов: {clicks}"));
        }

        if self.worker.is_some() && self.running.load(Ordering::Acquire) {
            let now = Instant::now();
            let elapsed = now.saturating_duration_since(self.last_sample_at);
            if elapsed >= CPS_SAMPLE_WINDOW {
                let delta = clicks.saturating_sub(self.last_sample_clicks);
                let cps = (u128::from(delta) * 1_000_000_000 / elapsed.as_nanos()) as u64;
                self.set_status(&format!("● {cps} CPS"));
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
        }
        self.repaint();
    }

    fn update_idle_status(&self) {
        let status = if self.hotkey_registered {
            "● ГОТОВ · F6"
        } else {
            "● ГОТОВ · КНОПКА"
        };
        self.set_status(status);
    }

    fn toggle_recording(&mut self) {
        if self.recording {
            self.finalize_recording();
            return;
        }
        if self.macro_playback.is_some() {
            self.set_status("● ВОСПРОИЗВЕДЕНИЕ МАКРОСА");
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
        self.set_status("● ЗАПИСЬ…");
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
            self.set_status("● ЗАПИСЬ · ПУСТО");
            self.update_macro_controls();
            return;
        }

        let sequence = MacroSequence::new(events);
        match self.prompt_save_macro() {
            Some(path) => match write_macro_file(&path, &sequence) {
                Ok(()) => {
                    self.macro_sequence = Some(sequence);
                    self.set_status("● МАКРОС СОХРАНЁН");
                }
                Err(error) => {
                    self.macro_sequence = Some(sequence);
                    show_message(
                        self.window,
                        &format!("Макрос записан, но не сохранён: {error}."),
                        MB_OK | MB_ICONWARNING,
                    );
                    self.set_status("● МАКРОС · БЕЗ ФАЙЛА");
                }
            },
            None => {
                self.macro_sequence = Some(sequence);
                self.set_status("● МАКРОС · БЕЗ ФАЙЛА");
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
                Ok(sequence) if !sequence.is_empty() => self.macro_sequence = Some(sequence),
                Ok(_) => {
                    show_message(
                        self.window,
                        "В выбранном файле нет событий макроса.",
                        MB_OK | MB_ICONWARNING,
                    );
                    return;
                }
                Err(error) => {
                    show_message(
                        self.window,
                        &format!("Не удалось прочитать макрос: {error}"),
                        MB_OK | MB_ICONERROR,
                    );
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
                self.set_status("● ВОСПРОИЗВЕДЕНИЕ");
                self.update_macro_controls();
                self.repaint();
            }
            Err(_) => {
                self.macro_running.store(false, Ordering::Release);
                self.set_status("● ОШИБКА ПОТОКА");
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
            self.set_status("● ОСТАНОВЛЕНО");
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
                self.title_font,
                self.section_font,
                self.body_font,
                self.small_font,
                self.button_font,
                self.value_font,
                self.power_font,
                self.nav_font,
            ] {
                DeleteObject(font as HGDIOBJ);
            }
        }
        let dpi = self.dpi;
        self.title_font = create_ui_font(-30, FW_SEMIBOLD, dpi);
        self.section_font = create_ui_font(-17, FW_SEMIBOLD, dpi);
        self.body_font = create_ui_font(-16, FW_NORMAL, dpi);
        self.small_font = create_ui_font(-14, FW_NORMAL, dpi);
        self.button_font = create_ui_font(-16, FW_SEMIBOLD, dpi);
        self.value_font = create_ui_font(-24, FW_SEMIBOLD, dpi);
        self.power_font = create_ui_font_family(-62, FW_NORMAL, dpi, "Segoe UI Symbol");
        self.nav_font = create_ui_font_family(-24, FW_NORMAL, dpi, "Segoe UI Symbol");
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

    fn set_status(&self, text: &str) {
        set_control_text(self.status_label, text);
    }

    fn set_counter(&self, text: &str) {
        set_control_text(self.counter_label, text);
    }

    fn repaint(&self) {
        unsafe {
            InvalidateRect(self.window, null(), 1);
            for control in [
                self.maximum_radio,
                self.custom_radio,
                self.left_radio,
                self.right_radio,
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

    fn paint(&self) {
        unsafe {
            let px = |value| scale_value(value, self.dpi);
            let mut paint: PaintStruct = zeroed();
            let hdc = BeginPaint(self.window, &mut paint);
            let client = Rect {
                left: 0,
                top: 0,
                right: px(980),
                bottom: px(620),
            };
            FillRect(hdc, &client, self.background_brush);

            let left_panel = Rect {
                left: px(68),
                top: 0,
                right: px(500),
                bottom: px(620),
            };
            FillRect(hdc, &left_panel, self.left_brush);
            let navigation = Rect {
                left: 0,
                top: 0,
                right: px(68),
                bottom: px(620),
            };
            FillRect(hdc, &navigation, self.rail_brush);
            let divider = Rect {
                left: px(498),
                top: 0,
                right: px(500),
                bottom: px(620),
            };
            FillRect(hdc, &divider, self.card_brush);

            let old_brush = SelectObject(hdc, self.card_brush as HGDIOBJ);
            let old_pen = SelectObject(hdc, self.border_pen as HGDIOBJ);
            RoundRect(hdc, px(88), px(118), px(482), px(324), px(16), px(16));
            RoundRect(hdc, px(88), px(336), px(482), px(446), px(16), px(16));
            RoundRect(hdc, px(88), px(458), px(482), px(578), px(16), px(16));
            RoundRect(hdc, px(596), px(26), px(884), px(68), px(12), px(12));
            SelectObject(hdc, old_pen);
            SelectObject(hdc, old_brush);

            let edit_brush = SelectObject(hdc, self.option_brush as HGDIOBJ);
            let edit_pen = SelectObject(hdc, self.border_pen as HGDIOBJ);
            RoundRect(hdc, px(112), px(258), px(462), px(310), px(10), px(10));
            SelectObject(hdc, edit_pen);
            SelectObject(hdc, edit_brush);

            let nav_brush = SelectObject(hdc, self.card_brush as HGDIOBJ);
            let nav_pen = SelectObject(hdc, self.border_pen as HGDIOBJ);
            RoundRect(hdc, px(10), px(126), px(58), px(174), px(12), px(12));
            SelectObject(hdc, nav_pen);
            SelectObject(hdc, nav_brush);
            let active_mark = Rect {
                left: 0,
                top: px(137),
                right: px(3),
                bottom: px(163),
            };
            FillRect(hdc, &active_mark, self.accent_brush);

            if !self.large_icon.is_null() {
                DrawIconEx(
                    hdc,
                    px(16),
                    px(18),
                    self.large_icon,
                    px(36),
                    px(36),
                    0,
                    null_mut(),
                    0,
                );
            }
            let old_font = SelectObject(hdc, self.nav_font as HGDIOBJ);
            SetTextColor(hdc, COLOR_CYAN);
            let power_glyph = wide("⏻");
            let mut nav_icon_rect = Rect {
                left: px(10),
                top: px(126),
                right: px(58),
                bottom: px(174),
            };
            DrawTextW(
                hdc,
                power_glyph.as_ptr(),
                -1,
                &mut nav_icon_rect,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            SetTextColor(hdc, COLOR_MUTED);
            let mut info_rect = Rect {
                left: px(18),
                top: px(566),
                right: px(50),
                bottom: px(598),
            };
            let info_glyph = wide("ⓘ");
            DrawTextW(
                hdc,
                info_glyph.as_ptr(),
                -1,
                &mut info_rect,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            SelectObject(hdc, old_font);
            EndPaint(self.window, &paint);
        }
    }

    fn color_static(&self, hdc: HDC, control: HWND) -> HBRUSH {
        let control_id = unsafe { GetDlgCtrlID(control) } as u16;
        if control_id == ID_CPS_EDIT {
            unsafe {
                SetBkMode(hdc, GDI_OPAQUE);
                SetBkColor(hdc, COLOR_CARD);
                SetTextColor(hdc, COLOR_MUTED);
            }
            return self.card_brush;
        }

        let color = match control_id {
            ID_HEADING | ID_SPEED_LABEL | ID_MOUSE_LABEL | ID_MACRO_LABEL | ID_TARGET => COLOR_TEXT,
            ID_STATUS => COLOR_CYAN,
            _ => COLOR_MUTED,
        };
        unsafe {
            SetBkMode(hdc, GDI_TRANSPARENT);
            SetTextColor(hdc, color);
        }
        self.background_brush
    }

    fn color_edit(&self, hdc: HDC) -> HBRUSH {
        unsafe {
            SetBkMode(hdc, GDI_OPAQUE);
            SetTextColor(hdc, COLOR_TEXT);
            SetBkColor(hdc, COLOR_CARD);
        }
        self.card_brush
    }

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
            let old_font = SelectObject(hdc, self.button_font as HGDIOBJ);
            SetBkMode(hdc, GDI_TRANSPARENT);

            if id == ID_START {
                let running = self.worker.is_some();
                let pressed = item.item_state & ODS_SELECTED != 0;
                let outer_brush = if running {
                    self.accent_brush
                } else if pressed {
                    self.stop_brush
                } else {
                    self.option_brush
                };
                let outer_pen = if running {
                    self.accent_pen
                } else {
                    self.border_pen
                };
                let old_brush = SelectObject(hdc, outer_brush as HGDIOBJ);
                let old_pen = SelectObject(hdc, outer_pen as HGDIOBJ);
                Ellipse(
                    hdc,
                    bounds.left + px(2),
                    bounds.top + px(2),
                    bounds.right - px(2),
                    bounds.bottom - px(2),
                );

                SelectObject(hdc, self.background_brush as HGDIOBJ);
                SelectObject(hdc, self.border_pen as HGDIOBJ);
                Ellipse(
                    hdc,
                    bounds.left + px(12),
                    bounds.top + px(12),
                    bounds.right - px(12),
                    bounds.bottom - px(12),
                );

                SelectObject(hdc, self.card_brush as HGDIOBJ);
                Ellipse(
                    hdc,
                    bounds.left + px(26),
                    bounds.top + px(26),
                    bounds.right - px(26),
                    bounds.bottom - px(26),
                );

                SelectObject(hdc, self.option_brush as HGDIOBJ);
                let center_pen = if running {
                    self.accent_pen
                } else {
                    self.border_pen
                };
                SelectObject(hdc, center_pen as HGDIOBJ);
                Ellipse(
                    hdc,
                    bounds.left + px(44),
                    bounds.top + px(44),
                    bounds.right - px(44),
                    bounds.bottom - px(44),
                );

                let center_x = (bounds.left + bounds.right) / 2;
                let center_y = (bounds.top + bounds.bottom) / 2;
                SelectObject(hdc, self.power_font as HGDIOBJ);
                SetTextColor(hdc, COLOR_CYAN);
                let power_glyph = wide("⏻");
                let mut icon_rect = Rect {
                    left: center_x - px(48),
                    top: center_y - px(76),
                    right: center_x + px(48),
                    bottom: center_y + px(8),
                };
                DrawTextW(
                    hdc,
                    power_glyph.as_ptr(),
                    -1,
                    &mut icon_rect,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );

                SelectObject(hdc, self.button_font as HGDIOBJ);
                SetTextColor(hdc, COLOR_TEXT);
                let caption = wide(if running {
                    "ОСТАНОВИТЬ"
                } else {
                    "НАЖМИТЕ ДЛЯ СТАРТА"
                });
                let mut caption_rect = Rect {
                    left: bounds.left + px(48),
                    top: center_y + px(20),
                    right: bounds.right - px(48),
                    bottom: center_y + px(46),
                };
                DrawTextW(
                    hdc,
                    caption.as_ptr(),
                    -1,
                    &mut caption_rect,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );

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
                SelectObject(hdc, self.small_font as HGDIOBJ);
                SetTextColor(hdc, COLOR_MUTED);
                let mode_text = wide(&mode_text);
                let mut mode_rect = Rect {
                    left: bounds.left + px(52),
                    top: center_y + px(48),
                    right: bounds.right - px(52),
                    bottom: center_y + px(70),
                };
                DrawTextW(
                    hdc,
                    mode_text.as_ptr(),
                    -1,
                    &mut mode_rect,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
                SelectObject(hdc, old_pen);
                SelectObject(hdc, old_brush);
            } else {
                let (caption, selected) = match id {
                    ID_MAXIMUM => ("Максимум", self.is_maximum),
                    ID_CUSTOM => ("Своя частота", !self.is_maximum),
                    ID_LEFT => ("Левая", matches!(self.mouse_button, MouseButton::Left)),
                    ID_RIGHT => ("Правая", matches!(self.mouse_button, MouseButton::Right)),
                    ID_RECORD => ("Запись", self.recording),
                    ID_PLAY => ("Играть", false),
                    ID_STOP => ("Стоп", false),
                    ID_LOOP => ("Цикл", self.loop_enabled),
                    _ => ("", false),
                };
                let disabled = item.item_state & ODS_DISABLED != 0;
                let pressed = item.item_state & ODS_SELECTED != 0;
                let fill = if id == ID_RECORD && self.recording {
                    self.record_brush
                } else if pressed {
                    self.stop_brush
                } else if selected && disabled {
                    self.stop_brush
                } else if selected {
                    self.accent_brush
                } else {
                    self.option_brush
                };
                let pen = if selected {
                    self.accent_pen
                } else {
                    self.border_pen
                };
                let old_brush = SelectObject(hdc, fill as HGDIOBJ);
                let old_pen = SelectObject(hdc, pen as HGDIOBJ);
                RoundRect(
                    hdc,
                    bounds.left + px(1),
                    bounds.top + px(1),
                    bounds.right - px(1),
                    bounds.bottom - px(1),
                    px(12),
                    px(12),
                );
                SetTextColor(
                    hdc,
                    if selected && !disabled {
                        COLOR_BACKGROUND
                    } else if disabled {
                        COLOR_MUTED
                    } else {
                        COLOR_TEXT
                    },
                );
                let caption = wide(caption);
                let mut text_rect = Rect {
                    left: bounds.left + px(8),
                    top: bounds.top,
                    right: bounds.right - px(8),
                    bottom: bounds.bottom,
                };
                DrawTextW(
                    hdc,
                    caption.as_ptr(),
                    -1,
                    &mut text_rect,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
                SelectObject(hdc, old_pen);
                SelectObject(hdc, old_brush);
            }

            if item.item_state & ODS_FOCUS != 0 {
                let mut focus_rect = bounds;
                focus_rect.left += px(4);
                focus_rect.top += px(4);
                focus_rect.right -= px(4);
                focus_rect.bottom -= px(4);
                DrawFocusRect(hdc, &focus_rect);
            }
            SelectObject(hdc, old_font);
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
                self.left_brush as HGDIOBJ,
                self.rail_brush as HGDIOBJ,
                self.card_brush as HGDIOBJ,
                self.option_brush as HGDIOBJ,
                self.accent_brush as HGDIOBJ,
                self.stop_brush as HGDIOBJ,
                self.record_brush as HGDIOBJ,
                self.border_pen as HGDIOBJ,
                self.accent_pen as HGDIOBJ,
                self.title_font as HGDIOBJ,
                self.section_font as HGDIOBJ,
                self.body_font as HGDIOBJ,
                self.small_font as HGDIOBJ,
                self.button_font as HGDIOBJ,
                self.value_font as HGDIOBJ,
                self.power_font as HGDIOBJ,
                self.nav_font as HGDIOBJ,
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
