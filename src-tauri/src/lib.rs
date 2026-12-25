//! REREAL Spitit v3: Tauri Application Core & IPC Handlers.
//! Decoupled architecture with single source of truth, thread-safe audio streaming,
//! SQLite persistent storage, honest error handling, and multi-monitor DPI scaling.

mod app_tracker;
mod credentials;
mod db;
mod hotkey;
mod paster;
mod recorder;
mod settings;
mod transcriber;

use app_tracker::{fallback_app_info, AppInfo, AppTracker};
use paster::PasteTarget;
use db::{DashboardStats, DbManager, HistoryRecord};
use hotkey::{ActivationMode, CaptureOrigin, HotkeyEvent, HotkeyManager, ValidationResult};
use recorder::{list_input_devices, AudioDeviceInfo, AudioRecorder};
use serde::Serialize;
use settings::UserSettings;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::TrayIconBuilder,
    Emitter, Manager, Wry,
};
use transcriber::{DictationInput, TranscriptionError};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONULL,
    MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_SZ,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetCursorPos, GetForegroundWindow, GetSystemMetrics, IsWindowVisible, GetWindowLongW, GetWindowRect, SetForegroundWindow,
    SetWindowLongW, SetWindowPos, ShowWindow, GWL_EXSTYLE, GWL_STYLE, HWND_TOPMOST, SM_CXSCREEN,
    SM_CYSCREEN, SM_SWAPBUTTON, SWP_FRAMECHANGED, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    SW_RESTORE, SW_SHOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX, WS_THICKFRAME,
};

#[derive(Serialize, Clone)]
pub struct TranscriptMeta {
    pub text: String,
    pub word_count: usize,
    pub duration_secs: f32,
    pub wpm: u32,
    pub app_name: String,
    pub app_icon: Option<String>,
    pub copied_only: bool,
}

struct AppState {
    recorder: Arc<AudioRecorder>,
    hotkey_mgr: Arc<HotkeyManager>,
    _app_tracker: Arc<AppTracker>,
    api_key: Mutex<String>,
    settings: Mutex<UserSettings>,
    db: Arc<DbManager>,
    tray_checks: Mutex<Vec<(&'static str, CheckMenuItem<Wry>)>>,
    compact_pill_pos: Mutex<Option<(i32, i32)>>,
    failed_dictation: Mutex<Option<FailedDictation>>,
}

pub fn bring_main_window_to_front(app: &tauri::AppHandle) {
    if let Some(splash) = app.get_webview_window("splash") {
        let _ = splash.hide();
    }
    if let Some(win) = app.get_webview_window("main") {
        if let Ok(true) = win.is_maximized() {
            let _ = win.unmaximize();
        }
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        let _ = win.center();
        if let Ok(hwnd_val) = win.hwnd() {
            unsafe {
                let hwnd = HWND(hwnd_val.0 as _);
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = SetForegroundWindow(hwnd);
                let _ = BringWindowToTop(hwnd);
            }
        }
    } else {
        // Created on demand per spec section 3 & rule 8 to minimize idle RAM
        if let Ok(win) = tauri::WebviewWindowBuilder::new(
            app,
            "main",
            tauri::WebviewUrl::App("index.html".into()),
        )
        .title("Spitit")
        .inner_size(880.0, 600.0)
        .min_inner_size(720.0, 520.0)
        .center()
        .decorations(false)
        .transparent(false)
        .build()
        {
            if let Some(icon) = app.default_window_icon() {
                let _ = win.set_icon(icon.clone());
            }
            let _ = win.show();
            let _ = win.set_focus();
        }
    }
}

pub fn configure_pill_window(
    pill_win: &tauri::WebviewWindow,
    saved_x: Option<i32>,
    saved_y: Option<i32>,
) {
    if let Ok(raw_hwnd) = pill_win.hwnd() {
        let hwnd = HWND(raw_hwnd.0 as _);
        unsafe {
            // 1. Strip WS_MAXIMIZEBOX and WS_THICKFRAME to prevent maximizing on double-click
            let style = GetWindowLongW(hwnd, GWL_STYLE);
            SetWindowLongW(
                hwnd,
                GWL_STYLE,
                style & !(WS_MAXIMIZEBOX.0 as i32) & !(WS_THICKFRAME.0 as i32),
            );

            // 2. Set WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW so pill never steals focus
            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE);
            SetWindowLongW(
                hwnd,
                GWL_EXSTYLE,
                ex_style | (WS_EX_NOACTIVATE.0 as i32) | (WS_EX_TOOLWINDOW.0 as i32),
            );

            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );

            // 3. Position pill on active monitor with proper DPI scaling
            position_pill_on_monitor(hwnd, saved_x, saved_y);
        }
    }
}

/// Positions the dictation pill on the monitor.
///
/// # Safety
///
/// Caller must ensure that `hwnd` is a valid, active Win32 window handle.
pub unsafe fn position_pill_on_monitor(hwnd: HWND, saved_x: Option<i32>, saved_y: Option<i32>) {
    let dpi = GetDpiForWindow(hwnd);
    let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };

    let pill_w = (148.0 * scale) as i32;
    let pill_h = (32.0 * scale) as i32;

    let (x, y) = if let (Some(sx), Some(sy)) = (saved_x, saved_y) {
        let pt = POINT { x: sx, y: sy };
        let hmon_at_pt = MonitorFromPoint(pt, MONITOR_DEFAULTTONULL);
        if !hmon_at_pt.0.is_null() {
            (sx, sy)
        } else {
            get_default_pill_position(hwnd, pill_w, pill_h)
        }
    } else {
        get_default_pill_position(hwnd, pill_w, pill_h)
    };

    let _ = SetWindowPos(
        hwnd,
        HWND_TOPMOST,
        x,
        y,
        pill_w,
        pill_h,
        SWP_NOACTIVATE | SWP_HIDEWINDOW,
    );
}

unsafe fn get_default_pill_position(hwnd: HWND, pill_w: i32, pill_h: i32) -> (i32, i32) {
    let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };

    let (screen_w, screen_h, base_x, base_y) = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
        (
            mi.rcWork.right - mi.rcWork.left,
            mi.rcWork.bottom - mi.rcWork.top,
            mi.rcWork.left,
            mi.rcWork.top,
        )
    } else {
        (
            GetSystemMetrics(SM_CXSCREEN),
            GetSystemMetrics(SM_CYSCREEN),
            0,
            0,
        )
    };

    let dpi = GetDpiForWindow(hwnd);
    let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };

    let x = base_x + (screen_w - pill_w) / 2;
    let y = base_y + screen_h - pill_h - (24.0 * scale) as i32;
    (x, y)
}

pub fn configure_tray_popup_window(window: &tauri::WebviewWindow) {
    if let Ok(raw_hwnd) = window.hwnd() {
        let hwnd = HWND(raw_hwnd.0 as _);
        unsafe {
            let style = GetWindowLongW(hwnd, GWL_STYLE);
            SetWindowLongW(
                hwnd,
                GWL_STYLE,
                style & !(WS_MAXIMIZEBOX.0 as i32) & !(WS_THICKFRAME.0 as i32),
            );

            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE);
            SetWindowLongW(hwnd, GWL_EXSTYLE, ex_style | (WS_EX_TOOLWINDOW.0 as i32));

            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED | SWP_HIDEWINDOW,
            );
        }
    }
}

pub fn show_splash_window(splash_win: &tauri::WebviewWindow) {
    let _ = splash_win.center();
    let _ = splash_win.show();
    let _ = splash_win.set_focus();
    if let Ok(raw_hwnd) = splash_win.hwnd() {
        unsafe {
            let hwnd = HWND(raw_hwnd.0 as _);
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = BringWindowToTop(hwnd);
        }
    }
}

#[tauri::command]
fn open_onboarding(window: tauri::WebviewWindow, app: tauri::AppHandle) -> Result<(), String> {
    require_main(&window)?;
    let splash = app.get_webview_window("splash").ok_or("Setup window unavailable.")?;
    let _ = splash.emit("onboarding_opened", ());
    show_splash_window(&splash);
    Ok(())
}

#[tauri::command]
fn finish_onboarding(window: tauri::WebviewWindow, app: tauri::AppHandle, state: tauri::State<AppState>) -> Result<(), String> {
    require_onboarding(&window)?;
    save_tray_preference(&state, &app, |next| next.onboarding_completed = true)?;
    bring_main_window_to_front(&app);
    let _ = app.emit_to("main", "navigate_tab", "dashboard");
    Ok(())
}

fn require_onboarding(window: &tauri::WebviewWindow) -> Result<(), String> {
    if window.label() == "splash" { Ok(()) } else { Err("Only available during setup.".into()) }
}

#[tauri::command]
fn onboarding_mic_access(window: tauri::WebviewWindow) -> Result<(), String> {
    require_onboarding(&window)?;
    recorder::check_windows_mic_privacy()
}

#[tauri::command]
fn onboarding_recording(window: tauri::WebviewWindow, state: tauri::State<AppState>, record: bool) -> Result<(), String> {
    require_onboarding(&window)?;
    if record {
        if state.api_key.lock().unwrap().is_empty() { return Err("Add a Groq key before trying dictation.".into()); }
        if !window.is_visible().unwrap_or(false) { return Err("Open the setup guide to start practice.".into()); }
        if state.hotkey_mgr.start_practice() { Ok(()) }
        else { Err("Another recording is active. Finish it, then try again.".into()) }
    } else if state.hotkey_mgr.stop_practice() { Ok(()) }
    else { Err("There is no button-started practice recording to stop.".into()) }
}

fn emit_onboarding_state(app: &tauri::AppHandle, preview: bool, event: &str) {
    if preview { let _ = app.emit_to("splash", "onboarding_capture_state", event); }
}

#[tauri::command]
fn save_onboarding_options(window: tauri::WebviewWindow, app: tauri::AppHandle, state: tauri::State<AppState>,
    microphone: String, mode: String, hotkey_preset: u8) -> Result<(), String> {
    require_onboarding(&window)?;
    let activation = match mode.as_str() {
        "hold" => ActivationMode::Hold,
        "toggle" => ActivationMode::Toggle,
        _ => return Err("Choose Hold or Toggle.".into()),
    };
    if hotkey_preset > 5 || microphone.is_empty() || microphone.len() > 1024 {
        return Err("Choose an available microphone and shortcut.".into());
    }
    let mut current = state.settings.lock().unwrap();
    let mut next = current.clone();
    next.microphone_device = microphone;
    next.mode = mode;
    next.hotkey_preset = hotkey_preset;
    settings::save_settings(&next)?;
    state.hotkey_mgr.configure(activation, hotkey_preset, next.minimum_hold_time_ms);
    *current = next;
    publish_preferences(&app, &state, &current);
    Ok(())
}

#[tauri::command]
fn minimize_window(app: tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.minimize();
    }
}

#[tauri::command]
fn toggle_maximize_window(app: tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        if let Ok(is_max) = win.is_maximized() {
            if is_max {
                let _ = win.unmaximize();
            } else {
                let _ = win.maximize();
            }
        }
    }
}

#[tauri::command]
fn close_window(app: tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
    }
}

#[tauri::command]
fn reset_pill_position(state: tauri::State<AppState>, app: tauri::AppHandle) -> Result<(), String> {
    {
        let mut s = state.settings.lock().unwrap();
        s.pill_x = None;
        s.pill_y = None;
        s.pill_positions.clear();
        let _ = settings::save_settings(&s);
    }
    if let Some(pill_win) = app.get_webview_window("pill") {
        if let Ok(raw_hwnd) = pill_win.hwnd() {
            unsafe {
                position_pill_on_monitor(HWND(raw_hwnd.0 as _), None, None);
            }
        }
    }
    Ok(())
}

fn require_pill(window: &tauri::WebviewWindow) -> Result<(), String> {
    if window.label() == "pill" { Ok(()) } else { Err("Only available to the dictation pill.".into()) }
}

fn pill_rect(hwnd: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect).ok()?; }
    Some(rect)
}

fn screen_pointer() -> Option<POINT> {
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt).ok()?; }
    Some(pt)
}

fn mouse_down(vk: u16) -> bool {
    unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 }
}

/// Sample only while the pill is displaying an error. Observe, never consume, clicks.
#[tauri::command]
fn pill_pointer(window: tauri::WebviewWindow) -> Result<(u8, bool), String> {
    require_pill(&window)?;
    let hwnd = HWND(window.hwnd().map_err(|e| e.to_string())?.0 as _);
    let buttons = u8::from(mouse_down(VK_LBUTTON.0))
        | (u8::from(mouse_down(VK_RBUTTON.0)) << 1)
        | (u8::from(mouse_down(VK_MBUTTON.0)) << 2);
    let outside = match (screen_pointer(), pill_rect(hwnd)) {
        (Some(pt), Some(r)) => pt.x < r.left || pt.x >= r.right || pt.y < r.top || pt.y >= r.bottom,
        _ => false,
    };
    Ok((buttons, outside))
}

/// Drag a compact pill without activating the overlay or changing the paste destination.
#[tauri::command]
async fn start_pill_drag(window: tauri::WebviewWindow, app: tauri::AppHandle) -> Result<(), String> {
    require_pill(&window)?;
    let id = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    let Some(origin) = screen_pointer() else { return Ok(()); };
    let Some(initial) = pill_rect(HWND(id as _)) else { return Ok(()); };
    let primary = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } == 0 { VK_LBUTTON } else { VK_RBUTTON };
    let state = app.state::<AppState>();
    let started = Instant::now();
    let mut moved = false;
    while mouse_down(primary.0) && started.elapsed().as_secs() < 30 {
        {
            let hwnd = HWND(id as _);
            if state.compact_pill_pos.lock().unwrap().is_some() || !unsafe { IsWindowVisible(hwnd).as_bool() } {
                break;
            }
            if let Some(pt) = screen_pointer() {
                let (dx, dy) = (pt.x - origin.x, pt.y - origin.y);
                if moved || dx.abs().max(dy.abs()) >= 3 {
                    moved |= unsafe { SetWindowPos(hwnd, HWND_TOPMOST, initial.left + dx, initial.top + dy,
                        0, 0, SWP_NOACTIVATE | SWP_NOSIZE) }.is_ok();
                }
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(16)).await;
    }
    if moved {
        let hwnd = HWND(id as _);
        let anchor = state.compact_pill_pos.lock().unwrap();
        if let Some((x, y)) = (*anchor).or_else(|| pill_rect(hwnd).map(|r| (r.left, r.top))) {
            let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY) };
            let mut settings = state.settings.lock().unwrap();
            let mut next = settings.clone();
            next.pill_positions.retain(|&(px, py)| unsafe {
                MonitorFromPoint(POINT { x: px, y: py }, MONITOR_DEFAULTTONULL) != monitor
            });
            next.pill_positions.push((x, y));
            if next.pill_positions.len() > 16 { next.pill_positions.remove(0); }
            settings::save_settings(&next)?;
            *settings = next;
        }
    }
    Ok(())
}

#[tauri::command]
fn has_api_key(state: tauri::State<AppState>) -> bool {
    !state.api_key.lock().unwrap().is_empty()
}

fn require_main(window: &tauri::WebviewWindow) -> Result<(), String> {
    if window.label() == "main" { Ok(()) } else { Err("This action is only available in Settings.".into()) }
}

#[tauri::command]
fn reveal_saved_api_key(window: tauri::WebviewWindow, state: tauri::State<AppState>) -> Result<String, String> {
    require_main(&window)?;
    if !window.is_focused().unwrap_or(false) {
        return Err("Focus Settings before revealing your key.".into());
    }
    // Only an explicit Settings action calls this; never include the key in an event or settings payload.
    Ok(state.api_key.lock().unwrap().clone())
}

#[tauri::command]
fn save_api_key(window: tauri::WebviewWindow, app: tauri::AppHandle, state: tauri::State<AppState>, api_key: String) -> Result<(), String> {
    if window.label() != "splash" { require_main(&window)?; }
    else if api_key.trim().is_empty() { return Err("Enter a Groq key to save it.".into()); }
    let trimmed = api_key.trim();
    if !trimmed.is_empty() && !transcriber::valid_api_key(trimmed) {
        return Err("Enter a valid Groq key beginning with gsk_.".into());
    }
    let mut saved = state.api_key.lock().unwrap();
    credentials::save_api_key(trimmed)?;
    *saved = trimmed.to_owned();
    let _ = app.emit_to("main", "api_key_changed", !trimmed.is_empty());
    Ok(())
}

#[tauri::command]
async fn test_api_key(window: tauri::WebviewWindow, state: tauri::State<'_, AppState>, api_key: String) -> Result<String, String> {
    if window.label() != "splash" { require_main(&window)?; }
    let key = if api_key.trim().is_empty() { state.api_key.lock().unwrap().clone() } else { api_key };
    transcriber::test_connection(&key).await
}

#[tauri::command]
fn get_all_settings(state: tauri::State<AppState>) -> UserSettings {
    state.settings.lock().unwrap().clone()
}

#[tauri::command]
fn save_all_settings(
    state: tauri::State<AppState>,
    app: tauri::AppHandle,
    mut new_settings: UserSettings,
) -> Result<(), String> {
    let mode = match new_settings.mode.to_lowercase().as_str() {
        "toggle" => ActivationMode::Toggle,
        _ => ActivationMode::Hold,
    };
    state.hotkey_mgr.configure(
        mode,
        new_settings.hotkey_preset,
        new_settings.minimum_hold_time_ms,
    );

    let mut settings = state.settings.lock().unwrap();
    new_settings.pill_positions.clone_from(&settings.pill_positions);
    new_settings.pill_x = settings.pill_x;
    new_settings.pill_y = settings.pill_y;
    new_settings.onboarding_completed = settings.onboarding_completed;
    settings::save_settings(&new_settings)?;
    *settings = new_settings;
    publish_preferences(&app, &state, &settings);
    Ok(())
}

fn publish_preferences(app: &tauri::AppHandle, state: &AppState, settings: &UserSettings) {
    let _ = app.emit("settings_updated", settings);
    let _ = app.emit("language_changed", &settings.language);
    for (id, item) in state.tray_checks.lock().unwrap().iter() {
        let _ = item.set_checked(if *id == "quiet_voice" {
            settings.quiet_voice
        } else {
            *id == settings.language
        });
    }
}

#[tauri::command]
fn get_hotkey_presets() -> Vec<hotkey::HotkeyPresetInfo> {
    hotkey::get_presets_list()
}

#[derive(Serialize)]
struct TrayPreferences {
    language: String,
    quiet_voice: bool,
}

impl From<&UserSettings> for TrayPreferences {
    fn from(settings: &UserSettings) -> Self {
        Self {
            language: settings.language.clone(),
            quiet_voice: settings.quiet_voice,
        }
    }
}

#[tauri::command]
fn get_tray_preferences(state: tauri::State<AppState>) -> TrayPreferences {
    let settings = state.settings.lock().unwrap();
    TrayPreferences::from(&*settings)
}

#[tauri::command]
fn set_app_language(
    state: tauri::State<AppState>,
    app: tauri::AppHandle,
    language: String,
) -> Result<TrayPreferences, String> {
    save_tray_preference(&state, &app, |next| next.language = language)
}

#[tauri::command]
fn set_quiet_voice(
    state: tauri::State<AppState>,
    app: tauri::AppHandle,
    quiet_voice: bool,
) -> Result<TrayPreferences, String> {
    save_tray_preference(&state, &app, |next| next.quiet_voice = quiet_voice)
}

fn save_tray_preference(
    state: &AppState,
    app: &tauri::AppHandle,
    update: impl FnOnce(&mut UserSettings),
) -> Result<TrayPreferences, String> {
    let mut settings = state.settings.lock().unwrap();
    let mut next = settings.clone();
    update(&mut next);
    settings::save_settings(&next)?;
    *settings = next;
    publish_preferences(app, state, &settings);
    Ok(TrayPreferences::from(&*settings))
}

#[tauri::command]
fn hide_tray_popup(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(popup) = app.get_webview_window("tray_popup") {
        let _ = popup.hide();
    }
    Ok(())
}

#[tauri::command]
fn show_tray_popup(app: tauri::AppHandle) -> Result<(), String> {
    show_tray_popup_window(&app);
    Ok(())
}

#[tauri::command]
fn toggle_tray_popup_cmd(app: tauri::AppHandle) -> Result<(), String> {
    toggle_tray_popup(&app);
    Ok(())
}

#[tauri::command]
fn exit_app() {
    std::process::exit(0);
}

fn toggle_tray_popup(app: &tauri::AppHandle) {
    if let Some(popup) = app.get_webview_window("tray_popup") {
        if popup.is_visible().unwrap_or(false) {
            let _ = popup.hide();
        } else {
            show_tray_popup_window(app);
        }
    }
}

fn show_tray_popup_window(app: &tauri::AppHandle) {
    if let Some(popup) = app.get_webview_window("tray_popup") {
        let mut pt = windows::Win32::Foundation::POINT { x: 0, y: 0 };
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt);
        }
        let x = (pt.x - 220).max(10);
        let height = popup.outer_size().map(|s| s.height as i32).unwrap_or(326);
        let y = (pt.y - height - 10).max(10);
        let _ = popup.set_position(tauri::Position::Physical(tauri::PhysicalPosition { x, y }));
        let _ = popup.show();
        let _ = popup.set_focus();
    }
}

#[tauri::command]
fn validate_hotkey(combo: String, is_hold: bool, other_combo: String) -> ValidationResult {
    hotkey::validate_hotkey_combo(&combo, is_hold, &other_combo)
}

#[tauri::command]
fn list_mics() -> Vec<AudioDeviceInfo> {
    list_input_devices()
}

#[tauri::command]
fn is_clipboard_history_enabled() -> bool {
    unsafe {
        let subkey: Vec<u16> = "Software\\Microsoft\\Clipboard\0".encode_utf16().collect();
        let name: Vec<u16> = "EnableClipboardHistory\0".encode_utf16().collect();
        let mut hkey = windows::Win32::System::Registry::HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_ok()
        {
            let mut val_type = REG_DWORD;
            let mut val: u32 = 0;
            let mut val_len = 4u32;
            let res = RegQueryValueExW(
                hkey,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut val_type),
                Some(&mut val as *mut _ as *mut u8),
                Some(&mut val_len),
            );
            let _ = RegCloseKey(hkey);
            res.is_ok() && val == 1
        } else {
            false
        }
    }
}

const ALLOWED_DESTINATIONS: &[&str] = &[
    "ms-settings:sound", "ms-settings:clipboard", "ms-settings:privacy-microphone",
    "https://console.groq.com/keys",
    "https://github.com/VIKAS-REREAL/Spitit/blob/main/PRIVACY.md",
];

#[tauri::command]
fn open_windows_settings(uri: String) -> Result<(), String> {
    if !ALLOWED_DESTINATIONS.contains(&uri.as_str()) { return Err("This destination is not supported.".into()); }
    unsafe {
        let wide: Vec<u16> = uri.encode_utf16().chain(std::iter::once(0)).collect();
        let open_verb: Vec<u16> = "open\0".encode_utf16().collect();
        let res = ShellExecuteW(
            HWND(std::ptr::null_mut()),
            PCWSTR(open_verb.as_ptr()),
            PCWSTR(wide.as_ptr()),
            PCWSTR(std::ptr::null()),
            PCWSTR(std::ptr::null()),
            SW_SHOW,
        );
        if res.0 as usize > 32 {
            Ok(())
        } else {
            Err("Failed to open Windows Settings page".into())
        }
    }
}

#[tauri::command]
fn is_autostart_enabled() -> bool {
    if !can_configure_autostart() { return false; }
    unsafe {
        let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0"
            .encode_utf16()
            .collect();
        let name: Vec<u16> = "Spitit\0".encode_utf16().collect();
        let mut hkey = windows::Win32::System::Registry::HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_ok()
        {
            let res = RegQueryValueExW(hkey, PCWSTR(name.as_ptr()), None, None, None, None);
            let _ = RegCloseKey(hkey);
            res.is_ok()
        } else {
            false
        }
    }
}

fn get_current_exe_clean() -> Result<std::path::PathBuf, String> {
    let mut exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_str = exe.to_string_lossy();
    if let Some(stripped) = exe_str.strip_prefix(r"\\?\") {
        exe = std::path::PathBuf::from(stripped);
    }
    Ok(exe)
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentPackageFullName(length: *mut u32, name: *mut u16) -> i32;
}

#[tauri::command]
fn can_configure_autostart() -> bool {
    const APPMODEL_ERROR_NO_PACKAGE: i32 = 15700;
    let mut length = 0;
    // The sizing call returns ERROR_INSUFFICIENT_BUFFER for an MSIX process.
    unsafe { GetCurrentPackageFullName(&mut length, std::ptr::null_mut()) == APPMODEL_ERROR_NO_PACKAGE }
}

#[tauri::command]
fn set_autostart_enabled(window: tauri::WebviewWindow, state: tauri::State<AppState>, app: tauri::AppHandle, enabled: bool) -> Result<(), String> {
    require_main(&window)?;
    if !can_configure_autostart() { return Err("Startup is not available in the Microsoft Store package.".into()); }
    update_autostart_registration(enabled)?;
    let mut current = state.settings.lock().unwrap();
    let mut next = current.clone();
    next.start_with_windows = enabled;
    settings::save_settings(&next)?;
    *current = next;
    publish_preferences(&app, &state, &current);
    Ok(())
}

fn update_autostart_registration(enabled: bool) -> Result<(), String> {
    let current_exe = if enabled { Some(get_current_exe_clean()?) } else { None };
    unsafe {
        let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0"
            .encode_utf16()
            .collect();
        let name: Vec<u16> = "Spitit\0".encode_utf16().collect();
        let mut hkey = windows::Win32::System::Registry::HKEY::default();

        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_WRITE,
            &mut hkey,
        )
        .ok()
        .map_err(|e| format!("RegOpenKeyExW failed: {e}"))?;

        let res = if let Some(current_exe) = current_exe {
            // Pass --autostart flag so launch starts silently in system tray without splash
            let val = format!("\"{}\" --autostart", current_exe.display());
            let val_w: Vec<u16> = val.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = std::slice::from_raw_parts(val_w.as_ptr() as *const u8, val_w.len() * 2);
            RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_SZ, Some(bytes))
        } else {
            let res = RegDeleteValueW(hkey, PCWSTR(name.as_ptr()));
            if res == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND { windows::Win32::Foundation::ERROR_SUCCESS } else { res }
        };
        let _ = RegCloseKey(hkey);
        res.ok().map_err(|e| format!("Registry write failed: {e}"))
    }
}

// Database IPC commands
#[tauri::command]
fn get_history(
    state: tauri::State<AppState>,
    search: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<HistoryRecord>, String> {
    state
        .db
        .get_history(search.as_deref(), limit.unwrap_or(100))
}

#[tauri::command]
fn delete_history_item(state: tauri::State<AppState>, id: i64) -> Result<(), String> {
    state.db.delete_history_item(id)
}

#[tauri::command]
fn clear_history(state: tauri::State<AppState>) -> Result<(), String> {
    state.db.clear_history()
}

#[tauri::command]
fn has_persistent_history(state: tauri::State<AppState>) -> bool { state.db.is_persistent() }

#[tauri::command]
fn get_dashboard_stats(state: tauri::State<AppState>) -> Result<DashboardStats, String> {
    state.db.get_dashboard_stats()
}

#[tauri::command]
fn reset_stats(state: tauri::State<AppState>) -> Result<(), String> {
    state.db.reset_stats()
}

/// Resize only for an expanded error. The compact anchor stays fixed and we grow
/// upward from it, so an error never spills below the default taskbar position.
#[tauri::command]
fn set_pill_layout(app: tauri::AppHandle, expanded: bool) {
    let Some(win) = app.get_webview_window("pill") else {
        return;
    };
    let state = app.state::<AppState>();
    let mut anchor = state.compact_pill_pos.lock().unwrap();
    let Ok(raw) = win.hwnd() else {
        return;
    };
    let hwnd = HWND(raw.0 as _);
    unsafe {
        let scale = (GetDpiForWindow(hwnd) as f32 / 96.0).max(1.0);
        let dimensions = |w: f32, h: f32| ((w * scale).round() as i32, (h * scale).round() as i32);
        let (small_w, small_h) = dimensions(148.0, 32.0);
        if expanded {
            if anchor.is_some() {
                return;
            }
            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect).is_err() {
                return;
            }
            let (w, h) = dimensions(330.0, 144.0);
            let mut x = rect.left - (w - small_w) / 2;
            let mut y = rect.top - (h - small_h);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY);
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                x = x.clamp(
                    info.rcWork.left,
                    (info.rcWork.right - w).max(info.rcWork.left),
                );
                y = y.clamp(
                    info.rcWork.top,
                    (info.rcWork.bottom - h).max(info.rcWork.top),
                );
            }
            if SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE).is_ok() {
                *anchor = Some((rect.left, rect.top));
            }
        } else if let Some((x, y)) = anchor.take() {
            let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, small_w, small_h, SWP_NOACTIVATE);
        }
    }
}

#[tauri::command]
fn hide_pill_window(app: tauri::AppHandle) -> Result<(), String> {
    if app.state::<AppState>().hotkey_mgr.is_busy() { return Ok(()); }
    if let Some(win) = app.get_webview_window("pill") {
        // Match the native show path. Tauri's cached visibility can still say hidden.
        let hwnd = HWND(win.hwnd().map_err(|e| e.to_string())?.0 as _);
        unsafe { SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0,
            SWP_HIDEWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE).map_err(|e| e.to_string())?; }
        set_pill_layout(app, false);
    }
    Ok(())
}

#[tauri::command]
fn cancel_recording(state: tauri::State<AppState>) {
    // Do not reset the engine while a transcription is in flight: that could let a
    // second recording start and the first response paste into the wrong session.
    state.hotkey_mgr.request_cancel();
}

#[tauri::command]
fn retry_dictation(state: tauri::State<AppState>) {
    state.hotkey_mgr.request_retry();
}

#[tauri::command]
fn discard_failed_dictation(state: tauri::State<AppState>) {
    state.failed_dictation.lock().unwrap().take();
}

#[tauri::command]
fn copy_failed_raw(state: tauri::State<AppState>) -> Result<(), String> {
    let slot = state.failed_dictation.lock().unwrap();
    let raw = slot
        .as_ref()
        .and_then(|failed| failed.dictation.input.raw_english())
        .ok_or_else(|| "No unformatted English transcript to copy.".to_owned())?;
    paster::paste_text(raw, None, false)
}

struct Dictation {
    input: DictationInput,
    language: String,
    target: AppInfo,
    paste_target: Option<PasteTarget>,
    onboarding_preview: bool,
    duration: f32,
}

struct FailedDictation {
    dictation: Dictation,
    code: &'static str,
    retry_at: Option<Instant>,
}

impl FailedDictation {
    fn wait_seconds(&self) -> u64 {
        self.retry_at.map_or(0, |at| {
            let remaining = at.saturating_duration_since(Instant::now());
            remaining.as_secs() + u64::from(remaining.subsec_nanos() != 0)
        })
    }

    fn pill_event(&self) -> String {
        format!(
            "error:retry:{}:{}{}",
            self.wait_seconds(),
            self.code,
            if self.dictation.input.raw_english().is_some() {
                ":raw"
            } else {
                ""
            }
        )
    }
}

/// Start each dictation on its original window's display. Don't relocate in mid-dictation.
fn place_pill_for_session(app: &tauri::AppHandle, target: Option<PasteTarget>) {
    let Some(pill) = app.get_webview_window("pill") else { return; };
    let Ok(raw) = pill.hwnd() else { return; };
    let hwnd = HWND(raw.0 as _);
    let state = app.state::<AppState>();
    let mut anchor = state.compact_pill_pos.lock().unwrap();
    *anchor = None;
    unsafe {
        let monitor = if let Some(target) = target {
            MonitorFromWindow(target.window(), MONITOR_DEFAULTTONULL)
        } else {
            MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTONULL)
        };
        let monitor = if monitor.0.is_null() {
            screen_pointer().map_or_else(|| MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY),
                |pt| MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY))
        } else { monitor };
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() { return; }
        let (w, h, margin) = compact_size(hwnd, monitor);
        let cfg = state.settings.lock().unwrap();
        let saved = cfg.pill_positions.iter().rev().copied().chain(cfg.pill_x.zip(cfg.pill_y))
            .find(|&(x, y)| MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) == monitor);
        drop(cfg);
        let work = info.rcWork;
        let (x, y) = saved.unwrap_or(((work.left + work.right - w) / 2, work.bottom - h - margin));
        let x = x.clamp(work.left, (work.right - w).max(work.left));
        let y = y.clamp(work.top, (work.bottom - h).max(work.top));
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
    }
}

unsafe fn compact_size(hwnd: HWND, monitor: HMONITOR) -> (i32, i32, i32) {
    let (mut x, mut y) = (96, 96);
    if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y).is_err() {
        x = GetDpiForWindow(hwnd).max(96);
        y = x;
    }
    ((148 * x / 96) as i32, (32 * y / 96) as i32, (24 * y / 96) as i32)
}

fn show_pill(app: &tauri::AppHandle) {
    if let Some(pill) = app.get_webview_window("pill") {
        if let Ok(raw) = pill.hwnd() {
            // ShowWindow(SW_SHOW) can activate a hidden window on its first show.
            // Explicitly show the overlay without moving keyboard focus.
            unsafe {
                let _ = SetWindowPos(HWND(raw.0 as _), HWND_TOPMOST, 0, 0, 0, 0,
                    SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
            }
        }
    }
}

fn show_processing_pill(app: &tauri::AppHandle) {
    // Reassert native visibility before any audio finalization or network request.
    // Keep the transparent WebView's window styles stable across the transition.
    set_pill_layout(app.clone(), false);
    show_pill(app);
    let _ = app.emit_to("pill", "recording_state", "processing");
}

async fn process_dictation(app: tauri::AppHandle, mut dictation: Dictation, retry: bool) {
    let state = app.state::<AppState>();
    let key = state.api_key.lock().unwrap().clone();
    let settings = state.settings.lock().unwrap().clone();
    // Provider calls have bounded audio/text timeouts. An error
    // preserves whichever stage was last reached, without an automatic resend.
    match transcriber::transcribe(&mut dictation.input, &key, &dictation.language).await {
        Ok(text) => {
            if dictation.onboarding_preview {
                let _ = app.emit_to("splash", "onboarding_transcript", &text);
                let _ = app.emit_to("pill", "transcript_meta", serde_json::json!({
                    "word_count": text.split_whitespace().count(), "copied_only": false
                }));
                state.hotkey_mgr.finish();
                return;
            }
            let can_auto_paste = settings.auto_paste && !retry;
            let paste_result = paster::paste_text(&text, dictation.paste_target, can_auto_paste);
            let word_count = text.split_whitespace().count();
            let duration = dictation.duration;
            let wpm = if duration >= 0.5 {
                ((word_count as f32 / duration) * 60.0).round() as u32
            } else {
                0
            };
            let _ = state.db.save_record(
                &text,
                word_count,
                duration,
                wpm,
                &dictation.target.name,
                dictation.target.icon_data_url.as_deref(),
                &dictation.language,
                settings.save_history,
                settings.keep_stats,
            );
            let meta = TranscriptMeta {
                text,
                word_count,
                duration_secs: duration,
                wpm,
                app_name: dictation.target.name,
                app_icon: dictation.target.icon_data_url,
                copied_only: !can_auto_paste && paste_result.is_ok(),
            };
            let _ = app.emit("transcript_meta", &meta);
            let _ = app.emit("transcript_done", &meta.text);
            if let Err(e) = paste_result {
                let _ = app.emit("recording_state", format!("error:{e}"));
            } else {
                let _ = app.emit("play_done_sound", ());
            }
        }
        Err(error) if dictation.onboarding_preview => {
            let event = format!("error:{}", error.code);
            emit_onboarding_state(&app, true, &event);
            let _ = app.emit_to("pill", "recording_state", event);
        }
        Err(TranscriptionError {
            code: "ERR_NO_SPEECH",
            ..
        }) => {
            let _ = app.emit("recording_state", "error:ERR_NO_SPEECH");
        }
        Err(error) => {
            let failed = FailedDictation {
                dictation,
                code: error.code,
                retry_at: error
                    .retry_after
                    .and_then(|wait| Instant::now().checked_add(wait)),
            };
            let event = failed.pill_event();
            *state.failed_dictation.lock().unwrap() = Some(failed);
            let _ = app.emit("recording_state", event);
        }
    }
    state.hotkey_mgr.finish();
}

#[tauri::command]
fn open_api_key_settings(app: tauri::AppHandle) {
    bring_main_window_to_front(&app);
    let _ = app.emit("navigate_tab", "api_key");
}

#[tauri::command]
fn open_settings_window(app: tauri::AppHandle) -> Result<(), String> {
    bring_main_window_to_front(&app);
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    let is_autostart_launch = args.iter().any(|a| a == "--autostart");

    let initial_settings = settings::load_settings();

    let initial_mode = match initial_settings.mode.as_str() {
        "toggle" => ActivationMode::Toggle,
        _ => ActivationMode::Hold,
    };

    let (hotkey_mgr, rx) = HotkeyManager::new(
        initial_mode,
        initial_settings.hotkey_preset,
        initial_settings.minimum_hold_time_ms,
    );
    let hotkey_mgr = Arc::new(hotkey_mgr);
    hotkey_mgr.start();

    let tracker = Arc::new(AppTracker::new());
    let init_key = credentials::get_api_key().unwrap_or_default();
    let db = Arc::new(DbManager::init().or_else(|e| {
        eprintln!("[Spitit] Local database unavailable: {e}");
        DbManager::temporary()
    }).expect("Could not initialize temporary database"));

    // Audio callbacks
    let app_handle_for_audio: Arc<Mutex<Option<tauri::AppHandle>>> = Arc::new(Mutex::new(None));

    let handle_level = Arc::clone(&app_handle_for_audio);
    let on_level = move |level: f32, bands: [f32; 5]| {
        if let Ok(lock) = handle_level.lock() {
            if let Some(handle) = lock.as_ref() {
                let _ = handle.emit_to("main", "mic_level", level);
                let _ = handle.emit_to("pill", "mic_bands", bands);
            }
        }
    };

    let handle_countdown = Arc::clone(&app_handle_for_audio);
    let on_countdown = move |remaining: u32| {
        if let Ok(lock) = handle_countdown.try_lock() {
            if let Some(handle) = lock.as_ref() {
                let _ = handle.emit("countdown_remaining", remaining);
            }
        }
    };

    let hotkey_mgr_autostop = Arc::clone(&hotkey_mgr);
    let on_autostop = move || hotkey_mgr_autostop.force_stop();

    let recorder = Arc::new(AudioRecorder::new(on_level, on_countdown, on_autostop));

    let app_state = AppState {
        recorder: Arc::clone(&recorder),
        hotkey_mgr: Arc::clone(&hotkey_mgr),
        _app_tracker: Arc::clone(&tracker),
        api_key: Mutex::new(init_key.clone()),
        settings: Mutex::new(initial_settings.clone()),
        db: Arc::clone(&db),
        tray_checks: Mutex::new(Vec::new()),
        compact_pill_pos: Mutex::new(None),
        failed_dictation: Mutex::new(None),
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // Second launch brings existing window to front
            bring_main_window_to_front(app);
        }))
        .manage(app_state)
        .setup(move |app| {
            let handle = app.handle().clone();
            *app_handle_for_audio.lock().unwrap() = Some(handle.clone());

            // Set explicit taskbar and window icon
            if let Some(main_win) = app.get_webview_window("main") {
                if let Some(icon) = app.default_window_icon() {
                    let _ = main_win.set_icon(icon.clone());
                }
            }

            // Keep main application window hidden on launch
            if let Some(main_win) = app.get_webview_window("main") {
                let _ = main_win.hide();
            }

            if !is_autostart_launch {
                if initial_settings.onboarding_completed {
                    bring_main_window_to_front(&handle);
                } else if let Some(splash_win) = app.get_webview_window("splash") {
                    show_splash_window(&splash_win);
                }
            }

            // Setup System Tray
            let open_i = MenuItem::with_id(&handle, "open", "Open Spitit", true, None::<&str>)?;
            let sep1 = PredefinedMenuItem::separator(&handle)?;
            let lang_en_i = CheckMenuItem::with_id(
                &handle,
                "lang_en",
                "English · Raw",
                true,
                initial_settings.language == "en",
                None::<&str>,
            )?;
            let lang_formatted_i = CheckMenuItem::with_id(
                &handle,
                "lang_en_formatted",
                "English · Formatted",
                true,
                initial_settings.language == "en_formatted",
                None::<&str>,
            )?;
            let lang_hinglish_i = CheckMenuItem::with_id(
                &handle,
                "lang_hinglish",
                "Hinglish",
                true,
                initial_settings.language == "hinglish",
                None::<&str>,
            )?;
            let quiet_i = CheckMenuItem::with_id(
                &handle,
                "quiet_voice",
                "Quiet Voice",
                true,
                initial_settings.quiet_voice,
                None::<&str>,
            )?;
            let sep2 = PredefinedMenuItem::separator(&handle)?;
            let quit_i = MenuItem::with_id(&handle, "quit", "Quit Spitit", true, None::<&str>)?;
            let menu = Menu::with_items(
                &handle,
                &[
                    &open_i,
                    &sep1,
                    &lang_en_i,
                    &lang_formatted_i,
                    &lang_hinglish_i,
                    &sep2,
                    &quiet_i,
                    &quit_i,
                ],
            )?;
            *app.state::<AppState>().tray_checks.lock().unwrap() = vec![
                ("en", lang_en_i),
                ("en_formatted", lang_formatted_i),
                ("hinglish", lang_hinglish_i),
                ("quiet_voice", quiet_i),
            ];

            let mut tray_b = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("Spitit")
                .title("Spitit")
                .show_menu_on_left_click(false);

            if let Some(icon) = app.default_window_icon() {
                tray_b = tray_b.icon(icon.clone());
            }

            let _tray = tray_b
                .on_menu_event(move |app, event| match event.id.as_ref() {
                    "open" => {
                        bring_main_window_to_front(app);
                    }
                    id @ ("lang_en" | "lang_en_formatted" | "lang_hinglish") => {
                        let _ = set_app_language(
                            app.state::<AppState>(),
                            app.clone(),
                            id[5..].to_owned(),
                        );
                    }
                    "quiet_voice" => {
                        let state = app.state::<AppState>();
                        let _ = save_tray_preference(&state, app, |next| {
                            next.quiet_voice = !next.quiet_voice;
                        });
                    }
                    "quit" => {
                        std::process::exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| match event {
                    tauri::tray::TrayIconEvent::Click {
                        button: tauri::tray::MouseButton::Left,
                        button_state: tauri::tray::MouseButtonState::Up,
                        ..
                    }
                    | tauri::tray::TrayIconEvent::Click {
                        button: tauri::tray::MouseButton::Right,
                        button_state: tauri::tray::MouseButtonState::Up,
                        ..
                    } => {
                        toggle_tray_popup(tray.app_handle());
                    }
                    _ => {}
                })
                .build(app)?;

            // Start foreground active-app tracker
            app_tracker::start_tracking(handle.clone(), tracker.clone());

            // Configure Pill window
            if let Some(pill_win) = app.get_webview_window("pill") {
                configure_pill_window(&pill_win, initial_settings.pill_x, initial_settings.pill_y);
            }

            // Configure Tray Popup window
            if let Some(tray_win) = app.get_webview_window("tray_popup") {
                configure_tray_popup_window(&tray_win);
            }

            // Event-driven decoupled hotkey worker loop
            let handle_worker = handle.clone();
            let tracker_worker = tracker.clone();

            std::thread::spawn(move || {
                let rt = tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build()
                    .unwrap();

                let mut captured_app = None;
                while let Ok(event) = rx.recv() {
                    let app_state = handle_worker.state::<AppState>();
                    match event {
                        HotkeyEvent::StartCandidate(origin) => {
                            let (paste_target, onboarding_preview, button_practice) = match origin {
                                CaptureOrigin::PracticeButton => (None, true, true),
                                CaptureOrigin::Shortcut { foreground, target } => {
                                    // Use the identity at the key press, not a later foreground query.
                                    let in_setup = foreground != 0 && handle_worker.get_webview_window("splash")
                                        .and_then(|win| win.hwnd().ok()).is_some_and(|raw| raw.0 as isize == foreground);
                                    (if in_setup { None } else { target }, in_setup, false)
                                }
                            };
                            place_pill_for_session(&handle_worker, paste_target);
                            // Do not overwrite the recoverable clip or hit the provider again
                            // while its Retry-After window is still active.
                            let cooldown_event = app_state
                                .failed_dictation
                                .lock()
                                .unwrap()
                                .as_ref()
                                .filter(|failed| failed.wait_seconds() > 0)
                                .map(FailedDictation::pill_event);
                            if let Some(event) = cooldown_event {
                                emit_onboarding_state(&handle_worker, onboarding_preview, "error:ERR_RATE_LIMIT");
                                show_pill(&handle_worker);
                                let _ = handle_worker.emit("recording_state", event);
                                app_state.hotkey_mgr.start_failed();
                                continue;
                            }
                            let prefs = app_state.settings.lock().unwrap().clone();
                            match app_state
                                .recorder
                                .start(prefs.microphone_device, prefs.quiet_voice)
                            {
                                Ok(()) => {
                                    let target = paste_target
                                        .and_then(|t| tracker_worker.resolve_app_for_hwnd_checked(t.window()))
                                        .unwrap_or_else(fallback_app_info);
                                    let _ = handle_worker.emit("dictation_target", &target);
                                    captured_app = Some((target, paste_target, prefs.language, onboarding_preview, button_practice));
                                }
                                Err(e) => {
                                    captured_app = None;
                                    emit_onboarding_state(&handle_worker, onboarding_preview, &format!("error:{e}"));
                                    show_pill(&handle_worker);
                                    let _ =
                                        handle_worker.emit("recording_state", format!("error:{e}"));
                                    app_state.hotkey_mgr.start_failed();
                                }
                            }
                        }
                        HotkeyEvent::StartConfirmed => {
                            if let Some((_, _, _, preview, button)) = captured_app.as_ref() {
                                emit_onboarding_state(&handle_worker, *preview, if *button { "recording:button" } else { "recording:shortcut" });
                                show_pill(&handle_worker);
                                let _ = handle_worker.emit("recording_state", "recording");
                                let _ = handle_worker.emit("play_start_sound", ());
                            }
                        }
                        HotkeyEvent::TapIgnored | HotkeyEvent::Cancel => {
                            if let Some((_, _, _, preview, _)) = captured_app.take() {
                                app_state.recorder.cancel();
                                emit_onboarding_state(&handle_worker, preview, if event == HotkeyEvent::Cancel { "cancelled" } else { "short_tap" });
                                if event == HotkeyEvent::Cancel {
                                    let _ = handle_worker.emit("recording_state", "cancelled");
                                }
                            }
                            app_state.hotkey_mgr.finish();
                        }
                        HotkeyEvent::Stop => {
                            let Some((target, paste_target, language, onboarding_preview, _)) = captured_app.take() else {
                                app_state.hotkey_mgr.finish();
                                continue;
                            };
                            emit_onboarding_state(&handle_worker, onboarding_preview, "processing");
                            show_processing_pill(&handle_worker);
                            let wav = match app_state.recorder.stop() {
                                Ok(Some(wav)) => wav,
                                result => {
                                    let error =
                                        result.err().unwrap_or_else(|| "ERR_NO_SPEECH".into());
                                    emit_onboarding_state(&handle_worker, onboarding_preview, &format!("error:{error}"));
                                    let _ = handle_worker
                                        .emit("recording_state", format!("error:{error}"));
                                    app_state.hotkey_mgr.finish();
                                    continue;
                                }
                            };
                            // A newly submitted clip replaces the single recovery slot.
                            if !onboarding_preview { app_state.failed_dictation.lock().unwrap().take(); }
                            let dictation = Dictation {
                                input: DictationInput::Audio(wav),
                                language,
                                target,
                                paste_target,
                                onboarding_preview,
                                duration: app_state.recorder.get_last_duration(),
                            };
                            rt.spawn(process_dictation(handle_worker.clone(), dictation, false));
                        }
                        HotkeyEvent::Retry => {
                            let mut slot = app_state.failed_dictation.lock().unwrap();
                            if let Some(failed) = slot.as_ref().filter(|d| d.wait_seconds() > 0) {
                                let _ = handle_worker.emit("recording_state", failed.pill_event());
                            } else if let Some(failed) = slot.take() {
                                drop(slot);
                                show_processing_pill(&handle_worker);
                                rt.spawn(process_dictation(
                                    handle_worker.clone(),
                                    failed.dictation,
                                    true,
                                ));
                                continue;
                            }
                            app_state.hotkey_mgr.finish();
                        }
                    }
                }
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            has_api_key,
            reveal_saved_api_key,
            save_api_key,
            test_api_key,
            get_all_settings,
            save_all_settings,
            validate_hotkey,
            list_mics,
            is_clipboard_history_enabled,
            open_windows_settings,
            is_autostart_enabled,
            can_configure_autostart,
            set_autostart_enabled,
            reset_pill_position,
            pill_pointer,
            start_pill_drag,
            open_settings_window,
            open_api_key_settings,
            open_onboarding,
            finish_onboarding,
            onboarding_mic_access,
            onboarding_recording,
            save_onboarding_options,
            minimize_window,
            toggle_maximize_window,
            close_window,
            hide_pill_window,
            set_pill_layout,
            copy_failed_raw,
            cancel_recording,
            retry_dictation,
            discard_failed_dictation,
            get_history,
            delete_history_item,
            clear_history,
            get_dashboard_stats,
            has_persistent_history,
            reset_stats,
            get_hotkey_presets,
            set_app_language,
            set_quiet_voice,
            get_tray_preferences,
            show_tray_popup,
            hide_tray_popup,
            toggle_tray_popup_cmd,
            exit_app,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
