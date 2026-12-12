//! REREAL Spitit v3: Output Paster & Clipboard Manager.
//! Complies with Section 3.9, 4.7:
//! 1. Transcript is copied to clipboard and stays there (no fragile restore).
//! 2. Win+V clipboard history is preserved.
//! 3. Waits until physical modifier keys (Alt, Shift, Ctrl, Win) are fully released before SendInput Ctrl+V.
//! 4. Validates target window and detects elevated/admin windows with clear feedback.

use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_KEYUP, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL,
    VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetShellWindow, GetWindowThreadProcessId, IsWindow,
};

/// A foreground window identity captured at the instant the shortcut fires.
/// Display metadata and a focused browser/editor child are deliberately not part of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PasteTarget {
    pub(crate) hwnd: isize,
    pub(crate) pid: u32,
}

impl PasteTarget {
    pub(crate) fn capture() -> Option<Self> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.0.is_null() || hwnd == GetShellWindow() {
                return None;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 || pid == std::process::id() {
                return None;
            }
            let mut class_name = [0u16; 64];
            let len = GetClassNameW(hwnd, &mut class_name) as usize;
            // No process queries, icon lookups or inter-window messages in the keyboard hook.
            if len == 0 || ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd",
                "MultitaskingViewFrame", "TaskSwitcherWnd", "XamlExplorerHostIslandWindow"]
                .iter().any(|name| name.encode_utf16().eq(class_name[..len].iter().copied())) {
                return None;
            }
            Some(Self { hwnd: hwnd.0 as isize, pid })
        }
    }

    pub(crate) fn window(self) -> HWND {
        HWND(self.hwnd as *mut _)
    }

    fn matches(self, hwnd: isize, pid: u32) -> bool {
        self.hwnd == hwnd && self.pid == pid
    }
}

/// Paste the transcribed text into the target window, respecting settings.
pub(crate) fn paste_text(text: &str, target: Option<PasteTarget>, auto_paste: bool) -> Result<(), String> {
    if text.is_empty() {
        return Ok(());
    }

    // 1. Copy to clipboard (transcript stays in clipboard per locked decision 4.7)
    let mut clipboard =
        arboard::Clipboard::new().map_err(|e| format!("Failed to access clipboard: {e}"))?;
    clipboard
        .set_text(text)
        .map_err(|e| format!("Failed to set clipboard text: {e}"))?;

    // If auto_paste is disabled, text remains in clipboard only
    if !auto_paste {
        return Ok(());
    }

    let target = target.ok_or("ERR_PASTE_COPIED: No app window was active when dictation started.")?;
    if !wait_for_modifiers_release() {
        return Err("ERR_PASTE_COPIED: The shortcut keys were still held.".into());
    }

    let hwnd = target.window();
    if !unsafe { IsWindow(hwnd).as_bool() } {
        return Err("ERR_PASTE_COPIED: The original window closed.".into());
    }
    if is_window_elevated(hwnd) && !is_current_process_elevated() {
        return Err("ERR_ELEVATED".into());
    }
    // Never raise a different window. Recheck both identities immediately before injection.
    let foreground = unsafe { GetForegroundWindow() };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(foreground, Some(&mut pid)); }
    if !target.matches(foreground.0 as isize, pid) {
        return Err("ERR_PASTE_COPIED: The original window is no longer active.".into());
    }

    // 5. Simulate Ctrl+V
    send_ctrl_v()?;

    Ok(())
}

/// Waits for physical modifier keys (Alt, Shift, Ctrl, Win) to be released by the user.
/// Times out after 2s to prevent hanging if a key state is desynced.
fn wait_for_modifiers_release() -> bool {
    let start = Instant::now();
    let max_wait = Duration::from_secs(2);

    let modifiers = [
        VK_MENU.0 as i32,
        VK_LMENU.0 as i32,
        VK_RMENU.0 as i32,
        VK_SHIFT.0 as i32,
        VK_LSHIFT.0 as i32,
        VK_RSHIFT.0 as i32,
        VK_CONTROL.0 as i32,
        VK_LCONTROL.0 as i32,
        VK_RCONTROL.0 as i32,
        VK_LWIN.0 as i32,
        VK_RWIN.0 as i32,
    ];

    while start.elapsed() < max_wait {
        let mut any_down = false;
        for &vk in &modifiers {
            let state = unsafe { GetAsyncKeyState(vk) };
            if (state as u16 & 0x8000) != 0 {
                any_down = true;
                break;
            }
        }
        if !any_down {
            // Allow Windows to clear its internal modifier flags.
            sleep(Duration::from_millis(25));
            return true;
        }
        sleep(Duration::from_millis(15));
    }
    false
}

/// Checks if a window belongs to an elevated (Administrator) process.
fn is_window_elevated(hwnd: HWND) -> bool {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return false;
        }

        let process_res = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid);
        let process_handle = match process_res {
            Ok(h) => h,
            Err(_) => return false,
        };

        let mut token = HANDLE(std::ptr::null_mut());
        let token_res = OpenProcessToken(process_handle, TOKEN_QUERY, &mut token);
        let _ = CloseHandle(process_handle);

        if token_res.is_err() || token.0.is_null() {
            return false;
        }

        let mut elevation = TOKEN_ELEVATION::default();
        let mut ret_len = 0u32;
        let get_res = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        let _ = CloseHandle(token);

        get_res.is_ok() && elevation.TokenIsElevated != 0
    }
}

/// Checks if Spitit itself is running with elevated privileges.
fn is_current_process_elevated() -> bool {
    unsafe {
        let mut token = HANDLE(std::ptr::null_mut());
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut ret_len = 0u32;
        let res = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        let _ = CloseHandle(token);
        res.is_ok() && elevation.TokenIsElevated != 0
    }
}

fn send_ctrl_v() -> Result<(), String> {
    unsafe {
        let inputs = [
            create_key_input(VK_CONTROL.0, 0),
            create_key_input(VK_V.0, 0),
            create_key_input(VK_V.0, KEYEVENTF_KEYUP.0),
            create_key_input(VK_CONTROL.0, KEYEVENTF_KEYUP.0),
        ];

        let sent = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);

        if sent == inputs.len() as u32 {
            Ok(())
        } else {
            // Release any synthetic modifier/key whose key-up was not sent.
            if sent == 1 || sent == 3 { let _ = SendInput(&inputs[3..], std::mem::size_of::<INPUT>() as i32); }
            if sent == 2 { let _ = SendInput(&inputs[2..], std::mem::size_of::<INPUT>() as i32); }
            Err("ERR_PASTE_COPIED: Windows rejected the paste shortcut.".into())
        }
    }
}

fn create_key_input(vk: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: KEYBD_EVENT_FLAGS(flags),
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::PasteTarget;

    #[test]
    fn auto_paste_rejects_different_window_or_owner() {
        let original = PasteTarget { hwnd: 10, pid: 20 };
        assert!(original.matches(10, 20));
        assert!(!original.matches(11, 20));
        assert!(!original.matches(10, 21));
        assert!(!original.matches(0, 0));
    }
}
