//! Picking a save hotkey in Settings.
//!
//! The web view only sees a key if nothing else grabbed it first: a key another program
//! registered as its own hotkey (overlays, keyboard software), the recorder's current
//! hotkey, or a media key all vanish before the page gets them. So while the user picks
//! a key we listen with a low-level keyboard hook, which sees every key first, and then
//! check whether Windows would actually let the recorder register it.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use clipper_common::hotkeys::{self, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN};
use serde::Serialize;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, KillTimer, PeekMessageW, PostThreadMessageW, SetTimer, SetWindowsHookExW,
    UnhookWindowsHookEx, KBDLLHOOKSTRUCT, MSG, PM_NOREMOVE, WH_KEYBOARD_LL, WM_KEYDOWN, WM_QUIT, WM_SYSKEYDOWN, WM_TIMER,
};

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Captured {
    Keys { keys: String },
    Cancelled,
    Error { message: String },
}

/// Thread id of the capture in progress (0 = none), so it can be cancelled.
static THREAD: AtomicU32 = AtomicU32::new(0);
/// (modifier bits, virtual key) of the key pressed.
static PRESSED: Mutex<Option<(u32, u32)>> = Mutex::new(None);
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn is_modifier(vk: u32) -> bool {
    matches!(vk, 0x10 | 0x11 | 0x12 | 0xA0..=0xA5 | 0x5B | 0x5C)
}

/// Is a Clipper window in front? Keys typed into other programs are left alone.
fn we_are_in_front() -> bool {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
        pid == GetCurrentProcessId()
    }
}

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let msg = wparam.0 as u32;
    if code == 0 && (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN) && we_are_in_front() {
        let vk = unsafe { (*(lparam.0 as *const KBDLLHOOKSTRUCT)).vkCode };
        if !is_modifier(vk) {
            // Modifiers pressed before this key are already in the async state.
            let down = |k: i32| unsafe { (GetAsyncKeyState(k) as u16 & 0x8000) != 0 };
            let mut mods = 0;
            if down(0x11) {
                mods |= MOD_CONTROL;
            }
            if down(0x12) {
                mods |= MOD_ALT;
            }
            if down(0x10) {
                mods |= MOD_SHIFT;
            }
            if down(0x5B) || down(0x5C) {
                mods |= MOD_WIN;
            }
            *PRESSED.lock().unwrap() = Some((mods, vk));
            let _ = unsafe { PostThreadMessageW(THREAD.load(Ordering::SeqCst), WM_QUIT, WPARAM(0), LPARAM(0)) };
            // Swallow it, so picking a key doesn't also trigger whatever else uses it.
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Waits (up to `timeout_ms`) for the next key combination. `own` are the hotkeys the
/// recorder holds right now: picking one of those again is fine, not "in use".
pub fn capture(own: &[String], timeout_ms: u32) -> Captured {
    let Ok(_one) = ONE_AT_A_TIME.try_lock() else {
        return Captured::Error { message: "Already waiting for a key.".into() };
    };
    *PRESSED.lock().unwrap() = None;
    unsafe {
        let mut msg = MSG::default();
        // Make sure this thread has a message queue before anyone posts to it.
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        THREAD.store(GetCurrentThreadId(), Ordering::SeqCst);
        let module = GetModuleHandleW(None).ok();
        let hk = match SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), module.map(|m| m.into()), 0) {
            Ok(h) => h,
            Err(e) => {
                THREAD.store(0, Ordering::SeqCst);
                return Captured::Error { message: format!("Could not listen for keys: {e}") };
            }
        };
        let timer = SetTimer(None, 0, timeout_ms, None);
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_TIMER {
                break;
            }
        }
        let _ = KillTimer(None, timer);
        let _ = UnhookWindowsHookEx(hk);
        THREAD.store(0, Ordering::SeqCst);
    }
    let Some((mods, vk)) = PRESSED.lock().unwrap().take() else {
        return Captured::Cancelled;
    };
    describe(mods, vk, own)
}

/// Ends a capture early (the user clicked away).
pub fn cancel() {
    let t = THREAD.load(Ordering::SeqCst);
    if t != 0 {
        unsafe {
            let _ = PostThreadMessageW(t, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

fn describe(mods: u32, vk: u32, own: &[String]) -> Captured {
    if vk == 0x1B && mods == 0 {
        return Captured::Cancelled;
    }
    if let Some((_, name)) = hotkeys::MEDIA_KEYS.iter().find(|(v, _)| *v == vk) {
        return Captured::Error {
            message: format!(
                "Your keyboard sent its {name} key, not an F-key. Hold Fn (or turn on F-Lock) and press it again."
            ),
        };
    }
    let Some(keys) = hotkeys::format(mods, vk) else {
        return Captured::Error { message: "That key can't be a hotkey. Try an F-key, or Ctrl / Alt / Shift with a key.".into() };
    };
    if mods == 0 && hotkeys::needs_modifier(vk) {
        return Captured::Error { message: format!("{keys} on its own would fire while you type. Add Ctrl, Alt or Shift, or use an F-key.") };
    }
    if own.iter().any(|o| hotkeys::same(o, &keys)) {
        return Captured::Keys { keys };
    }
    match available(&keys) {
        true => Captured::Keys { keys },
        false => Captured::Error {
            message: format!(
                "{keys} is already taken by another program on your PC (often an overlay such as NVIDIA, Steam or Discord). Pick another key, or free it in that program."
            ),
        },
    }
}

/// Would Windows let the recorder register this hotkey? Tries it briefly on this thread.
pub fn available(keys: &str) -> bool {
    let Some((mods, vk)) = hotkeys::parse(keys) else { return false };
    const TEST_ID: i32 = 0xB0FF;
    unsafe {
        if RegisterHotKey(None, TEST_ID, HOT_KEY_MODIFIERS(mods), vk).is_ok() {
            let _ = UnregisterHotKey(None, TEST_ID);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(c: Captured) -> Result<String, String> {
        match c {
            Captured::Keys { keys } => Ok(keys),
            Captured::Cancelled => Err("cancelled".into()),
            Captured::Error { message } => Err(message),
        }
    }

    #[test]
    fn single_keys() {
        // F8 alone is fine (as long as nothing on this PC holds it); "own" skips the availability check.
        assert_eq!(keys(describe(0, 0x77, &["F8".into()])), Ok("F8".into()));
        assert_eq!(keys(describe(MOD_ALT, 0x79, &["Alt+F10".into()])), Ok("Alt+F10".into()));
        assert!(keys(describe(0, 0x41, &[])).unwrap_err().contains("while you type"));
        assert!(keys(describe(0, 0xB3, &[])).unwrap_err().contains("Fn"));
        assert_eq!(keys(describe(0, 0x1B, &[])), Err("cancelled".into()));
    }

    /// `cargo test -p clipper-library -- --ignored --nocapture`: which F-keys are free on this PC.
    #[test]
    #[ignore]
    fn report_free_f_keys() {
        for n in 1..=12 {
            let k = format!("F{n}");
            println!("{k}: {}", if available(&k) { "free" } else { "TAKEN" });
        }
    }

    #[test]
    fn taken_hotkey_is_reported() {
        // Hold a hotkey on another thread, as another program would.
        let (tx, rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let t = std::thread::spawn(move || unsafe {
            let ok = RegisterHotKey(None, 1, HOT_KEY_MODIFIERS(MOD_CONTROL | MOD_ALT | MOD_SHIFT), 0x86).is_ok();
            tx.send(ok).unwrap();
            let _ = done_rx.recv();
            let _ = UnregisterHotKey(None, 1);
        });
        if rx.recv().unwrap() {
            assert!(!available("Ctrl+Alt+Shift+F23"));
            assert!(keys(describe(MOD_CONTROL | MOD_ALT | MOD_SHIFT, 0x86, &[])).unwrap_err().contains("already taken"));
        }
        done_tx.send(()).unwrap();
        t.join().unwrap();
        assert!(available("Ctrl+Alt+Shift+F23"));
    }
}
