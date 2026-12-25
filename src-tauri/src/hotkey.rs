//! REREAL Spitit v3: Low-Level Global Keyboard Hook (WH_KEYBOARD_LL) & Curated Hotkey Engine.
//! Complies with Section 2.1, 4.4, 4.9:
//! 1. Robust state machine: Idle, Recording, Processing. Hotkeys while processing are ignored.
//! 2. Injected keystrokes (LLKHF_INJECTED) are filtered out so SendInput Ctrl+V never loops.
//! 3. Missed key-up recovery via GetAsyncKeyState synchronization.
//! 4. Curated, industry-researched presets only: no free-form parsing errors or glitches.
//! 5. Lock contention eliminated via deterministic locking and non-dropping queue.
//! 6. Minimum hold time tap threshold: taps shorter than threshold are dropped before API/pill.
//! 7. Watchdog and automatic re-arm for sleep/wake and timeout resilience.

use crate::paster::PasteTarget;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetForegroundWindow, GetMessageW, SetWindowsHookExW, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT,
    MSG, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

// Virtual Key Constants
pub const VK_LSHIFT: u32 = 0xA0;
pub const VK_RSHIFT: u32 = 0xA1;
pub const VK_SHIFT: u32 = 0x10;
pub const VK_LMENU: u32 = 0xA4; // Left Alt
pub const VK_RMENU: u32 = 0xA5; // Right Alt (AltGr)
pub const VK_MENU: u32 = 0x12; // Alt
pub const VK_LCONTROL: u32 = 0xA2;
pub const VK_RCONTROL: u32 = 0xA3;
pub const VK_CONTROL: u32 = 0x11;
pub const VK_SPACE: u32 = 0x20;

// LLKHF_INJECTED = 0x00000010
pub const LLKHF_INJECTED_FLAG: u32 = 0x10;
pub const LLKHF_LOWER_IL_INJECTED_FLAG: u32 = 0x02;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivationMode {
    Hold,
    Toggle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineState {
    Idle,
    CandidateHold,
    Recording,
    Processing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CaptureOrigin {
    Shortcut { foreground: isize, target: Option<PasteTarget> },
    PracticeButton,
}

impl CaptureOrigin {
    fn shortcut() -> Self {
        let hwnd = unsafe { GetForegroundWindow() };
        Self::Shortcut { foreground: hwnd.0 as isize, target: PasteTarget::from_foreground(hwnd) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HotkeyEvent {
    StartCandidate(CaptureOrigin),
    StartConfirmed,
    Stop,
    Cancel,
    TapIgnored,
    Retry,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationResult {
    pub tier: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HotkeyPresetInfo {
    pub id: u8,
    pub name: String,
    pub description: String,
    pub keys_label: String,
}

pub fn get_presets_list() -> Vec<HotkeyPresetInfo> {
    vec![
        HotkeyPresetInfo {
            id: 0,
            name: "Alt + Space".to_string(),
            description: "SuperWhisper style — ergonomic & fast".to_string(),
            keys_label: "Left Alt + Space".to_string(),
        },
        HotkeyPresetInfo {
            id: 1,
            name: "Alt + Left Shift".to_string(),
            description: "Spitit classic — original shortcut".to_string(),
            keys_label: "Left Alt + Left Shift".to_string(),
        },
        HotkeyPresetInfo {
            id: 2,
            name: "Ctrl + Shift".to_string(),
            description: "Familiar modifier chord".to_string(),
            keys_label: "Left Ctrl + Left Shift".to_string(),
        },
        HotkeyPresetInfo {
            id: 3,
            name: "Right Alt".to_string(),
            description: "Single-key toggle — one finger tap".to_string(),
            keys_label: "Right Alt only".to_string(),
        },
        HotkeyPresetInfo {
            id: 4,
            name: "Ctrl + Alt + Space".to_string(),
            description: "Can overlap application and Windows shortcuts".to_string(),
            keys_label: "Ctrl + Alt + Space".to_string(),
        },
        HotkeyPresetInfo {
            id: 5,
            name: "Left Ctrl + Space".to_string(),
            description: "Wispr style — fast and responsive".to_string(),
            keys_label: "Left Ctrl + Space".to_string(),
        },
    ]
}

pub fn matches_preset(preset_id: u8, pressed: &HashSet<u32>) -> bool {
    let has_alt =
        pressed.contains(&VK_LMENU) || pressed.contains(&VK_RMENU) || pressed.contains(&VK_MENU);
    let has_ctrl = pressed.contains(&VK_LCONTROL)
        || pressed.contains(&VK_RCONTROL)
        || pressed.contains(&VK_CONTROL);
    let has_shift =
        pressed.contains(&VK_LSHIFT) || pressed.contains(&VK_RSHIFT) || pressed.contains(&VK_SHIFT);
    let has_space = pressed.contains(&VK_SPACE);
    let has_ralt = pressed.contains(&VK_RMENU);

    match preset_id {
        0 => has_alt && has_space,
        1 => has_alt && has_shift,
        2 => has_ctrl && has_shift,
        3 => has_ralt,
        4 => has_ctrl && has_alt && has_space,
        5 => has_ctrl && has_space,
        _ => false,
    }
}

#[cfg(test)]
fn preset_contains_vk(preset_id: u8, vk: u32) -> bool {
    let is_alt = vk == VK_LMENU || vk == VK_RMENU || vk == VK_MENU;
    let is_ctrl = vk == VK_LCONTROL || vk == VK_RCONTROL || vk == VK_CONTROL;
    let is_shift = vk == VK_LSHIFT || vk == VK_RSHIFT || vk == VK_SHIFT;
    let is_space = vk == VK_SPACE;

    match preset_id {
        0 => is_alt || is_space,
        1 => is_alt || is_shift,
        2 => is_ctrl || is_shift,
        3 => vk == VK_RMENU || vk == VK_MENU,
        4 => is_ctrl || is_alt || is_space,
        5 => is_ctrl || is_space,
        _ => false,
    }
}

pub fn is_preset_physically_down(preset_id: u8) -> bool {
    let key_down = |vk: u32| -> bool {
        let st = unsafe { GetAsyncKeyState(vk as i32) };
        (st as u16 & 0x8000) != 0
    };

    let has_alt = key_down(VK_LMENU) || key_down(VK_RMENU) || key_down(VK_MENU);
    let has_ctrl = key_down(VK_LCONTROL) || key_down(VK_RCONTROL) || key_down(VK_CONTROL);
    let has_shift = key_down(VK_LSHIFT) || key_down(VK_RSHIFT) || key_down(VK_SHIFT);
    let has_space = key_down(VK_SPACE);
    let has_ralt = key_down(VK_RMENU);

    match preset_id {
        0 => has_alt && has_space,
        1 => has_alt && has_shift,
        2 => has_ctrl && has_shift,
        3 => has_ralt,
        4 => has_ctrl && has_alt && has_space,
        5 => has_ctrl && has_space,
        _ => false,
    }
}

pub fn validate_hotkey_combo(
    _combo_str: &str,
    _is_hold: bool,
    _other_combo: &str,
) -> ValidationResult {
    ValidationResult {
        tier: "ok".into(),
        reason: "Valid shortcut preset.".into(),
    }
}

pub struct HookSharedState {
    pub mode: ActivationMode,
    pub preset_id: u8,
    pub engine_state: EngineState,
    pub pressed_keys: HashSet<u32>,
    pub candidate_start: Option<Instant>,
    pub candidate_seq: u64,
    pub min_hold_time: Duration,
    pending_config: Option<(ActivationMode, u8, Duration)>,
    button_practice: bool,
    pub event_tx: Sender<HotkeyEvent>,
}

static HOOK_STATE: Mutex<Option<HookSharedState>> = Mutex::new(None);
static HOOK_HANDLE: Mutex<Option<usize>> = Mutex::new(None);
static HOOK_TID: AtomicU32 = AtomicU32::new(0);
static IS_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);

pub struct HotkeyManager;

impl HotkeyManager {
    pub fn new(
        mode: ActivationMode,
        preset_id: u8,
        min_hold_ms: u32,
    ) -> (Self, Receiver<HotkeyEvent>) {
        let (event_tx, rx) = channel();
        *HOOK_STATE.lock().unwrap() = Some(HookSharedState {
            mode,
            preset_id: preset_id.min(5),
            engine_state: EngineState::Idle,
            pressed_keys: HashSet::new(),
            candidate_start: None,
            candidate_seq: 0,
            min_hold_time: Duration::from_millis(min_hold_ms.into()),
            pending_config: None,
            button_practice: false,
            event_tx,
        });
        (Self, rx)
    }

    pub fn start(&self) {
        start_hook_worker();
        start_watchdog_thread();
    }

    pub fn configure(&self, mode: ActivationMode, preset: u8, min_ms: u32) {
        if let Some(s) = HOOK_STATE.lock().unwrap().as_mut() {
            let config = (mode, preset.min(5), Duration::from_millis(min_ms.into()));
            if s.engine_state == EngineState::Idle {
                (s.mode, s.preset_id, s.min_hold_time) = config;
            } else {
                s.pending_config = Some(config);
            }
        }
    }

    /// Called on the audio thread: enqueue only, never call recorder.stop() here.
    pub fn force_stop(&self) {
        if let Some(s) = HOOK_STATE.lock().unwrap().as_mut() {
            stop_recording(s);
        }
    }

    pub fn request_cancel(&self) -> bool {
        HOOK_STATE
            .lock()
            .unwrap()
            .as_mut()
            .is_some_and(cancel_active)
    }

    pub(crate) fn start_practice(&self) -> bool {
        HOOK_STATE.lock().unwrap().as_mut().is_some_and(begin_practice)
    }

    pub(crate) fn stop_practice(&self) -> bool {
        HOOK_STATE.lock().unwrap().as_mut().is_some_and(|s| {
            if !s.button_practice || s.engine_state != EngineState::Recording { return false; }
            stop_recording(s);
            true
        })
    }

    pub fn request_retry(&self) {
        if let Some(s) = HOOK_STATE.lock().unwrap().as_mut() {
            if s.engine_state == EngineState::Idle {
                enqueue_terminal(s, HotkeyEvent::Retry);
            }
        }
    }

    pub(crate) fn is_busy(&self) -> bool {
        HOOK_STATE.lock().unwrap().as_ref().is_some_and(|s| s.engine_state != EngineState::Idle)
    }

    pub fn finish(&self) {
        if let Some(s) = HOOK_STATE.lock().unwrap().as_mut() {
            finish_session(s);
        }
    }

    pub fn start_failed(&self) {
        if let Some(s) = HOOK_STATE.lock().unwrap().as_mut() {
            // A terminal event may already be queued; let the worker consume it first.
            if s.engine_state != EngineState::Processing {
                finish_session(s);
            }
        }
    }
}

fn begin_practice(s: &mut HookSharedState) -> bool {
    if s.engine_state != EngineState::Idle { return false; }
    s.button_practice = true;
    let _ = s.event_tx.send(HotkeyEvent::StartCandidate(CaptureOrigin::PracticeButton));
    confirm_candidate(s);
    true
}

fn finish_session(s: &mut HookSharedState) {
    s.engine_state = EngineState::Idle;
    s.button_practice = false;
    s.candidate_start = None;
    s.candidate_seq = s.candidate_seq.wrapping_add(1);
    if let Some(config) = s.pending_config.take() {
        (s.mode, s.preset_id, s.min_hold_time) = config;
    }
    // Keep the pressed chord latched until release. Finishing or auto-stopping
    // must not start a second recording on the same press (including auto-repeat).
}

fn enqueue_terminal(s: &mut HookSharedState, event: HotkeyEvent) {
    s.engine_state = EngineState::Processing;
    s.candidate_start = None;
    s.candidate_seq = s.candidate_seq.wrapping_add(1);
    let _ = s.event_tx.send(event);
}

fn stop_recording(s: &mut HookSharedState) {
    if s.engine_state == EngineState::Recording {
        enqueue_terminal(s, HotkeyEvent::Stop);
    }
}

fn cancel_active(s: &mut HookSharedState) -> bool {
    match s.engine_state {
        EngineState::CandidateHold => enqueue_terminal(s, HotkeyEvent::TapIgnored),
        EngineState::Recording => enqueue_terminal(s, HotkeyEvent::Cancel),
        _ => return false,
    }
    true
}

fn release_hold(s: &mut HookSharedState) {
    if s.button_practice || s.mode != ActivationMode::Hold {
        return;
    }
    if s.engine_state == EngineState::CandidateHold {
        if s.candidate_start
            .is_some_and(|t| t.elapsed() >= s.min_hold_time)
        {
            // The release beat the confirmation thread. Still show the pill before Stop.
            confirm_candidate(s);
        } else {
            enqueue_terminal(s, HotkeyEvent::TapIgnored);
            return;
        }
    }
    stop_recording(s);
}

fn confirm_candidate(s: &mut HookSharedState) {
    s.engine_state = EngineState::Recording;
    s.candidate_start = None;
    let _ = s.event_tx.send(HotkeyEvent::StartConfirmed);
}

fn start_hook_worker() {
    thread::spawn(|| unsafe {
        let tid = windows::Win32::System::Threading::GetCurrentThreadId();
        HOOK_TID.store(tid, Ordering::SeqCst);

        let hinstance = match windows::Win32::System::LibraryLoader::GetModuleHandleW(None) {
            Ok(h) => HINSTANCE(h.0),
            Err(_) => HINSTANCE(std::ptr::null_mut()),
        };

        let hook: HHOOK =
            match SetWindowsHookExW(WH_KEYBOARD_LL, Some(low_level_keyboard_proc), hinstance, 0) {
                Ok(h) => h,
                Err(e) => {
                    eprintln!("[Spitit Hook] Failed to set hook: {e}");
                    return;
                }
            };

        *HOOK_HANDLE.lock().unwrap() = Some(hook.0 as usize);
        IS_HOOK_INSTALLED.store(true, Ordering::SeqCst);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_QUIT {
                break;
            }
        }

        let _ = UnhookWindowsHookEx(hook);
        *HOOK_HANDLE.lock().unwrap() = None;
        IS_HOOK_INSTALLED.store(false, Ordering::SeqCst);
    });
}

/// Watchdog thread: Checks hook health and detects released keys every 100ms
fn start_watchdog_thread() {
    thread::spawn(|| {
        let mut loop_count: u32 = 0;
        loop {
            thread::sleep(Duration::from_millis(100));
            loop_count = loop_count.wrapping_add(1);

            if let Ok(mut lock) = HOOK_STATE.lock() {
                if let Some(state) = lock.as_mut() {
                    // Purge any keys that are no longer physically down
                    state.pressed_keys.retain(|&vk| {
                        let st = unsafe { GetAsyncKeyState(vk as i32) };
                        (st as u16 & 0x8000) != 0
                    });

                    if state.mode == ActivationMode::Hold
                        && !is_preset_physically_down(state.preset_id)
                    {
                        release_hold(state);
                    }
                }
            }

            // Verify hook installation every ~2s (20 iterations * 100ms)
            if loop_count.is_multiple_of(20) && !IS_HOOK_INSTALLED.load(Ordering::SeqCst) {
                eprintln!("[Spitit Hook Watchdog] Re-installing low-level hook...");
                start_hook_worker();
            }
        }
    });
}

/// The low-level Windows keyboard hook callback procedure.
unsafe extern "system" fn low_level_keyboard_proc(
    n_code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if n_code >= 0 {
        let kbd_struct = *(lparam.0 as *const KBDLLHOOKSTRUCT);

        // Filter out injected keystrokes (e.g. from our own SendInput Ctrl+V)
        let is_injected = (kbd_struct.flags.0 & LLKHF_INJECTED_FLAG != 0)
            || (kbd_struct.flags.0 & LLKHF_LOWER_IL_INJECTED_FLAG != 0);

        if !is_injected {
            let mut vk = kbd_struct.vkCode;
            let is_extended = (kbd_struct.flags.0 & 1) != 0;
            if vk == VK_MENU {
                vk = if is_extended { VK_RMENU } else { VK_LMENU };
            } else if vk == VK_CONTROL {
                vk = if is_extended {
                    VK_RCONTROL
                } else {
                    VK_LCONTROL
                };
            }

            let is_down = wparam.0 == WM_KEYDOWN as usize || wparam.0 == WM_SYSKEYDOWN as usize;
            let is_up = wparam.0 == WM_KEYUP as usize || wparam.0 == WM_SYSKEYUP as usize;

            if let Ok(mut lock) = HOOK_STATE.lock() {
                if let Some(state) = lock.as_mut() {
                    handle_raw_key_event(state, vk, is_down, is_up, CaptureOrigin::shortcut);
                }
            }
        }
    }

    CallNextHookEx(None, n_code, wparam, lparam)
}

fn handle_raw_key_event(
    state: &mut HookSharedState,
    vk: u32,
    is_down: bool,
    is_up: bool,
    capture_target: impl FnOnce() -> CaptureOrigin,
) {
    let was_active = matches_preset(state.preset_id, &state.pressed_keys);
    if is_up {
        state.pressed_keys.remove(&vk);
        if was_active && !matches_preset(state.preset_id, &state.pressed_keys) {
            release_hold(state);
        }
        return;
    }
    if !is_down || !state.pressed_keys.insert(vk) {
        return; // Not a fresh key-down; Windows repeats while a key is held.
    }
    if was_active || !matches_preset(state.preset_id, &state.pressed_keys) {
        return;
    }

    match (state.mode, state.engine_state) {
        (ActivationMode::Hold, EngineState::Idle) => {
            state.engine_state = EngineState::CandidateHold;
            state.candidate_start = Some(Instant::now());
            state.candidate_seq = state.candidate_seq.wrapping_add(1);
            let seq = state.candidate_seq;
            let min_hold = state.min_hold_time;
            let _ = state.event_tx.send(HotkeyEvent::StartCandidate(capture_target()));
            thread::spawn(move || {
                thread::sleep(min_hold);
                if let Some(s) = HOOK_STATE.lock().unwrap().as_mut() {
                    if s.candidate_seq == seq && s.engine_state == EngineState::CandidateHold {
                        confirm_candidate(s);
                    }
                }
            });
        }
        (ActivationMode::Toggle, EngineState::Idle) => {
            let _ = state.event_tx.send(HotkeyEvent::StartCandidate(capture_target()));
            confirm_candidate(state);
        }
        (ActivationMode::Toggle, EngineState::Recording) if !state.button_practice => stop_recording(state),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_target() -> CaptureOrigin { CaptureOrigin::Shortcut { foreground: 0, target: None } }

    #[test]
    fn practice_works_in_hold_mode_without_a_held_key() {
        let (mut s, rx) = state(ActivationMode::Hold, EngineState::Idle);
        assert!(begin_practice(&mut s));
        assert_eq!(rx.try_recv(), Ok(HotkeyEvent::StartCandidate(CaptureOrigin::PracticeButton)));
        assert_eq!(rx.try_recv(), Ok(HotkeyEvent::StartConfirmed));
        release_hold(&mut s);
        assert!(rx.try_recv().is_err());
        assert!(!begin_practice(&mut s));
        stop_recording(&mut s);
        assert_eq!(rx.try_recv(), Ok(HotkeyEvent::Stop));
        finish_session(&mut s);
        assert!(!s.button_practice);
    }

    fn state(
        mode: ActivationMode,
        engine_state: EngineState,
    ) -> (HookSharedState, Receiver<HotkeyEvent>) {
        let (event_tx, rx) = channel();
        (
            HookSharedState {
                mode,
                preset_id: 3,
                engine_state,
                pressed_keys: HashSet::new(),
                candidate_start: None,
                candidate_seq: 0,
                min_hold_time: Duration::from_millis(250),
                pending_config: None,
            button_practice: false,
                event_tx,
            },
            rx,
        )
    }

    #[test]
    fn escape_is_left_to_the_foreground_app() {
        let (mut s, rx) = state(ActivationMode::Toggle, EngineState::Recording);
        handle_raw_key_event(&mut s, 0x1b, true, false, no_target);
        handle_raw_key_event(&mut s, 0x1b, false, true, no_target);
        assert_eq!(s.engine_state, EngineState::Recording);
        assert!(rx.try_recv().is_err());
        assert!(cancel_active(&mut s));
        assert_eq!(rx.try_recv(), Ok(HotkeyEvent::Cancel));
    }

    #[test]
    fn short_hold_is_ignored_for_keyup_and_watchdog() {
        for watchdog in [false, true] {
            let (mut s, rx) = state(ActivationMode::Hold, EngineState::CandidateHold);
            s.candidate_start = Some(Instant::now());
            s.pressed_keys.insert(VK_RMENU);
            if watchdog {
                release_hold(&mut s);
            } else {
                handle_raw_key_event(&mut s, VK_RMENU, false, true, no_target);
            }
            assert_eq!(rx.try_recv(), Ok(HotkeyEvent::TapIgnored));
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn threshold_release_before_confirmation_still_shows_pill_and_stops() {
        let (mut s, rx) = state(ActivationMode::Hold, EngineState::CandidateHold);
        s.candidate_start = Some(Instant::now() - s.min_hold_time);
        release_hold(&mut s);
        assert_eq!(rx.try_recv(), Ok(HotkeyEvent::StartConfirmed));
        assert_eq!(rx.try_recv(), Ok(HotkeyEvent::Stop));
    }

    #[test]
    fn auto_stop_then_release_does_not_duplicate_stop_or_rearm() {
        let (mut s, rx) = state(ActivationMode::Hold, EngineState::Recording);
        s.pressed_keys.insert(VK_RMENU);
        stop_recording(&mut s);
        stop_recording(&mut s);
        assert_eq!(rx.try_recv(), Ok(HotkeyEvent::Stop));
        finish_session(&mut s);
        handle_raw_key_event(&mut s, VK_RMENU, true, false, no_target); // repeat while still down
        handle_raw_key_event(&mut s, VK_RMENU, false, true, no_target);
        assert_eq!(s.engine_state, EngineState::Idle);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn toggle_requires_a_fresh_chord_not_auto_repeat_or_release() {
        let (mut s, rx) = state(ActivationMode::Toggle, EngineState::Idle);
        let target = PasteTarget { hwnd: 123, pid: 456 };
        let origin = CaptureOrigin::Shortcut { foreground: 123, target: Some(target) };
        handle_raw_key_event(&mut s, VK_RMENU, true, false, || origin);
        assert_eq!(rx.try_recv(), Ok(HotkeyEvent::StartCandidate(origin)));
        assert_eq!(rx.try_recv(), Ok(HotkeyEvent::StartConfirmed));
        handle_raw_key_event(&mut s, VK_RMENU, true, false, no_target);
        handle_raw_key_event(&mut s, VK_RMENU, false, true, no_target);
        assert!(rx.try_recv().is_err());
        handle_raw_key_event(&mut s, VK_RMENU, true, false, no_target);
        assert_eq!(rx.try_recv(), Ok(HotkeyEvent::Stop));
    }

    #[test]
    fn test_preset_definitions() {
        let presets = get_presets_list();
        assert_eq!(presets.len(), 6);
        assert_eq!(presets[0].name, "Alt + Space");
        assert_eq!(presets[1].name, "Alt + Left Shift");
        assert_eq!(presets[2].name, "Ctrl + Shift");
        assert_eq!(presets[3].name, "Right Alt");
        assert_eq!(presets[4].name, "Ctrl + Alt + Space");
        assert_eq!(presets[5].name, "Left Ctrl + Space");
    }

    #[test]
    fn test_presets_matching() {
        let mut pressed = HashSet::new();

        // Preset 0: Alt + Space
        pressed.insert(VK_LMENU);
        assert!(!matches_preset(0, &pressed));
        pressed.insert(VK_SPACE);
        assert!(matches_preset(0, &pressed));
        pressed.clear();

        // Preset 1: Alt + Left Shift & Right variants
        pressed.insert(VK_LMENU);
        pressed.insert(VK_LSHIFT);
        assert!(matches_preset(1, &pressed));
        assert!(preset_contains_vk(1, VK_LMENU));
        assert!(preset_contains_vk(1, VK_LSHIFT));
        assert!(!preset_contains_vk(1, VK_SPACE));
        pressed.clear();

        pressed.insert(VK_RMENU);
        pressed.insert(VK_RSHIFT);
        assert!(matches_preset(1, &pressed));
        assert!(preset_contains_vk(1, VK_RMENU));
        assert!(preset_contains_vk(1, VK_RSHIFT));
        pressed.clear();

        // Preset 2: Ctrl + Shift (Left & Right variants)
        pressed.insert(VK_RCONTROL);
        pressed.insert(VK_RSHIFT);
        assert!(matches_preset(2, &pressed));
        assert!(preset_contains_vk(2, VK_RCONTROL));
        assert!(preset_contains_vk(2, VK_RSHIFT));
        pressed.clear();

        // Preset 3: Right Alt
        pressed.insert(VK_RMENU);
        assert!(matches_preset(3, &pressed));
        assert!(preset_contains_vk(3, VK_RMENU));
        pressed.clear();
    }
}
