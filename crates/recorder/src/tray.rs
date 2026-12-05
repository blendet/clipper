//! Tray icon, right-click menu, global hotkeys and notifications.
//! Runs the Win32 message loop on the main thread.

use std::cell::RefCell;
use std::sync::atomic::Ordering;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_ERROR, NIIF_INFO, NIIF_NOSOUND, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_BALLOONUSERCLICK, NIN_SELECT, NOTIFYICONDATAW, NOTIFYICON_VERSION_4,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::engine::{Notice, Shared};
use crate::{oldclips, save, winutil};

const WM_TRAY: u32 = WM_APP + 1;
const WM_NOTICE: u32 = WM_APP + 2;
/// Sent by `clipper-recorder --save N` from another process. wParam = seconds.
const WM_SAVE_REQUEST: u32 = WM_APP + 3;
const CLASS_NAME: PCWSTR = w!("ClipperRecorderWindow");
const TIMER_ID: usize = 1;

const CMD_TOGGLE: u32 = 1;
const CMD_LIBRARY: u32 = 2;
const CMD_FOLDER: u32 = 3;
const CMD_SETTINGS: u32 = 4;
const CMD_QUIT: u32 = 5;
const CMD_SAVE_BASE: u32 = 100;
const HOTKEY_BASE: i32 = 1;

static ENGINE: OnceLock<Shared> = OnceLock::new();

#[derive(Clone, Copy, PartialEq)]
enum IconState {
    Recording,
    Off,
    Problem,
}

struct State {
    hwnd: HWND,
    icons: [HICON; 3],
    icon_state: Option<IconState>,
    tip: String,
    /// (hotkey id, seconds, label)
    hotkeys: Vec<(i32, u32, String)>,
    taskbar_created: u32,
    config_mtime: Option<SystemTime>,
    started: Instant,
    last_old_check: Option<Instant>,
    last_status: String,
    balloon_action: Option<String>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn engine() -> &'static Shared {
    ENGINE.get().expect("engine")
}

/// Wakes the tray thread so it shows pending notifications.
pub fn wake(engine: &crate::engine::Engine) {
    let h = engine.hwnd.load(Ordering::SeqCst);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as *mut _)), WM_NOTICE, WPARAM(0), LPARAM(0));
        }
    }
}

/// Asks an already-running recorder to save the last `seconds`.
pub fn send_save(seconds: u32) {
    unsafe {
        if let Ok(hwnd) = FindWindowW(CLASS_NAME, PCWSTR::null()) {
            let _ = PostMessageW(Some(hwnd), WM_SAVE_REQUEST, WPARAM(seconds as usize), LPARAM(0));
        }
    }
}

pub fn run(engine: Shared) -> anyhow::Result<()> {
    let _ = ENGINE.set(engine.clone());
    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        let class = CLASS_NAME;
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinstance.into(), lpszClassName: class, ..Default::default() };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("Clipper Recorder"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance.into()),
            None,
        )?;
        engine.hwnd.store(hwnd.0 as isize, Ordering::SeqCst);

        let state = State {
            hwnd,
            icons: [make_icon(IconState::Recording), make_icon(IconState::Off), make_icon(IconState::Problem)],
            icon_state: None,
            tip: String::new(),
            hotkeys: Vec::new(),
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            config_mtime: config_mtime(),
            started: Instant::now(),
            last_old_check: None,
            last_status: String::new(),
            balloon_action: None,
        };
        STATE.with(|s| *s.borrow_mut() = Some(state));

        add_icon();
        register_hotkeys();
        refresh();
        SetTimer(Some(hwnd), TIMER_ID, 1000, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let nid = base_nid(hwnd);
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
    Ok(())
}

fn config_mtime() -> Option<SystemTime> {
    std::fs::metadata(clipper_common::paths::config_file()).and_then(|m| m.modified()).ok()
}

fn base_nid(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, ..Default::default() }
}

fn add_icon() {
    with_state(|s| {
        let mut nid = base_nid(s.hwnd);
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = s.icons[1];
        winutil::fill_wide(&mut nid.szTip, "Clipper");
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);
            nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &nid);
        }
        s.icon_state = None;
        s.tip.clear();
    });
}

/// (Re)registers the save hotkeys. Tells the user if one is taken by another app.
fn register_hotkeys() {
    let cfg = engine().config();
    let mut failed = Vec::new();
    with_state(|s| {
        for (id, _, _) in s.hotkeys.drain(..) {
            unsafe {
                let _ = UnregisterHotKey(Some(s.hwnd), id);
            }
        }
        for (i, hk) in cfg.hotkeys.iter().enumerate() {
            let id = HOTKEY_BASE + i as i32;
            match crate::hotkeys::parse(&hk.keys) {
                Some((mods, vk)) => unsafe {
                    if RegisterHotKey(Some(s.hwnd), id, mods, vk).is_ok() {
                        s.hotkeys.push((id, hk.seconds, hk.keys.clone()));
                    } else {
                        failed.push(format!("{}: used by another program", hk.keys));
                    }
                },
                None => failed.push(format!("{}: not a key Clipper can use", hk.keys)),
            }
        }
    });
    *engine().hotkey_errors.lock().unwrap() = failed.clone();
    if !failed.is_empty() {
        log::warn!("hotkeys failed: {failed:?}");
        engine().notify(Notice {
            title: "Clipper: hotkey not available".into(),
            text: format!("{}. Change it in Settings. GeForce Experience / NVIDIA App often use Alt+F10.", failed.join(", ")),
            error: true,
            open_library: Some("--settings".into()),
        });
    }
}

/// Updates icon + tooltip + status file. Called every second.
fn refresh() {
    let e = engine();
    let status = e.status();
    let state = match status.state.as_str() {
        "recording" => IconState::Recording,
        "off" => IconState::Off,
        "error" => IconState::Problem,
        _ => IconState::Problem,
    };
    let tip = match status.state.as_str() {
        "recording" => format!("Clipper: recording ({:.0} s in buffer)", status.buffered_seconds),
        "off" => "Clipper: recording is OFF".to_string(),
        "error" => "Clipper: capture problem, retrying".to_string(),
        _ => "Clipper: starting...".to_string(),
    };
    with_state(|s| {
        if s.icon_state != Some(state) || s.tip != tip {
            let mut nid = base_nid(s.hwnd);
            nid.uFlags = NIF_ICON | NIF_TIP | NIF_SHOWTIP;
            nid.hIcon = s.icons[state as usize];
            winutil::fill_wide(&mut nid.szTip, &tip);
            unsafe {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
            s.icon_state = Some(state);
            s.tip = tip;
        }
        let json = serde_json::to_string(&status).unwrap_or_default();
        if json != s.last_status {
            status.write();
            s.last_status = json;
        }
    });
}

fn show_notices() {
    let notices: Vec<Notice> = std::mem::take(&mut *engine().notices.lock().unwrap());
    // Only the newest is shown; Windows would queue the rest awkwardly.
    if let Some(n) = notices.into_iter().last() {
        with_state(|s| {
            let mut nid = base_nid(s.hwnd);
            nid.uFlags = NIF_INFO;
            winutil::fill_wide(&mut nid.szInfoTitle, &n.title);
            winutil::fill_wide(&mut nid.szInfo, &n.text);
            nid.dwInfoFlags = if n.error { NIIF_ERROR } else { NIIF_INFO | NIIF_NOSOUND };
            unsafe {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
            s.balloon_action = n.open_library;
        });
    }
}

fn on_timer() {
    // Settings changed in the library?
    let mtime = config_mtime();
    let changed = with_state(|s| {
        let c = mtime.is_some() && mtime != s.config_mtime;
        s.config_mtime = mtime;
        c
    })
    .unwrap_or(false);
    if changed {
        let old = engine().config();
        let new = clipper_common::Config::load();
        if new != old {
            let hotkeys_changed = new.hotkeys != old.hotkeys;
            let autostart_changed = new.start_with_windows != old.start_with_windows;
            engine().apply_config(new.clone());
            if hotkeys_changed {
                register_hotkeys();
            }
            if autostart_changed {
                apply_autostart(&new);
            }
        }
    }
    refresh();

    // Old clip reminder: first check a minute after start, then every 6 hours.
    let due = with_state(|s| match s.last_old_check {
        None => s.started.elapsed() > Duration::from_secs(60),
        Some(t) => t.elapsed() > Duration::from_secs(6 * 3600),
    })
    .unwrap_or(false);
    if due {
        with_state(|s| s.last_old_check = Some(Instant::now()));
        let cfg = engine().config();
        let e = engine().clone();
        std::thread::spawn(move || {
            if let Some(text) = oldclips::check(&cfg) {
                e.notify(Notice { title: "Old clips".into(), text, error: false, open_library: Some("--view=old".into()) });
            }
        });
    }
}

pub fn apply_autostart(cfg: &clipper_common::Config) {
    if let Ok(exe) = std::env::current_exe() {
        if let Err(e) = clipper_common::set_autostart(cfg.start_with_windows, &exe) {
            log::warn!("autostart: {e}");
        }
    }
}

pub fn open_library(arg: Option<&str>) {
    match clipper_common::sibling_exe("clipper-library") {
        Some(exe) => {
            let mut cmd = std::process::Command::new(exe);
            if let Some(a) = arg {
                cmd.arg(a);
            }
            if let Err(e) = cmd.spawn() {
                log::error!("could not open library: {e}");
            }
        }
        None => engine().notify(Notice {
            title: "Clip library not found".into(),
            text: "clipper-library.exe should be in the same folder as the recorder.".into(),
            error: true,
            open_library: None,
        }),
    }
}

fn show_menu(hwnd: HWND) {
    let e = engine();
    let cfg = e.config();
    let on = e.enabled.load(Ordering::SeqCst);
    let hotkeys = with_state(|s| s.hotkeys.clone()).unwrap_or_default();
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let add = |flags: MENU_ITEM_FLAGS, id: u32, text: &str| {
            let t = winutil::wide(text);
            let _ = AppendMenuW(menu, flags, id as usize, PCWSTR(t.as_ptr()));
        };
        add(if on { MF_STRING | MF_CHECKED } else { MF_STRING }, CMD_TOGGLE, if on { "Recording is ON" } else { "Recording is OFF (click to turn on)" });
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let mut lengths: Vec<(u32, String)> = cfg.hotkeys.iter().map(|h| (h.seconds, h.keys.clone())).collect();
        if lengths.is_empty() {
            lengths.push((60, String::new()));
        }
        for (i, (secs, keys)) in lengths.iter().enumerate() {
            let registered = hotkeys.iter().any(|(_, _, k)| k == keys);
            let label = if registered && !keys.is_empty() {
                format!("Save last {}\t{}", fmt_secs(*secs), keys)
            } else {
                format!("Save last {}", fmt_secs(*secs))
            };
            add(if on { MF_STRING } else { MF_STRING | MF_GRAYED }, CMD_SAVE_BASE + i as u32, &label);
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(MF_STRING, CMD_LIBRARY, "Open clip library");
        add(MF_STRING, CMD_FOLDER, "Open clips folder");
        add(MF_STRING, CMD_SETTINGS, "Settings");
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(MF_STRING, CMD_QUIT, "Quit Clipper");

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY, pt.x, pt.y, None, hwnd, None).0 as u32;
        let _ = DestroyMenu(menu);

        match cmd {
            CMD_TOGGLE => {
                e.set_enabled(!on);
                with_state(|s| s.config_mtime = config_mtime());
                refresh();
            }
            CMD_LIBRARY => open_library(None),
            CMD_FOLDER => {
                let _ = std::fs::create_dir_all(&cfg.clips_dir);
                let _ = std::process::Command::new("explorer").arg(&cfg.clips_dir).spawn();
            }
            CMD_SETTINGS => open_library(Some("--settings")),
            CMD_QUIT => {
                log::info!("quit from tray");
                e.shutdown.store(true, Ordering::SeqCst);
                e.kill_capture();
                PostQuitMessage(0);
            }
            c if c >= CMD_SAVE_BASE => {
                if let Some((secs, _)) = lengths.get((c - CMD_SAVE_BASE) as usize) {
                    save::save_clip_async(e.clone(), *secs);
                }
            }
            _ => {}
        }
    }
}

fn fmt_secs(s: u32) -> String {
    if s >= 60 && s % 60 == 0 {
        format!("{} min", s / 60)
    } else if s > 60 {
        format!("{}:{:02} min", s / 60, s % 60)
    } else {
        format!("{s} s")
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let taskbar_created = with_state(|s| s.taskbar_created).unwrap_or(u32::MAX);
    match msg {
        WM_TRAY => {
            let event = (lparam.0 as u32) & 0xffff;
            match event {
                WM_CONTEXTMENU | WM_RBUTTONUP => show_menu(hwnd),
                NIN_SELECT | WM_LBUTTONDBLCLK => open_library(None),
                NIN_BALLOONUSERCLICK => {
                    let action = with_state(|s| s.balloon_action.clone()).flatten();
                    open_library(action.as_deref());
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            let id = wparam.0 as i32;
            if let Some(secs) = with_state(|s| s.hotkeys.iter().find(|h| h.0 == id).map(|h| h.1)).flatten() {
                save::save_clip_async(engine().clone(), secs);
            }
            LRESULT(0)
        }
        WM_SAVE_REQUEST => {
            let secs = (wparam.0 as u32).clamp(5, engine().config().buffer_seconds);
            save::save_clip_async(engine().clone(), secs);
            LRESULT(0)
        }
        WM_TIMER => {
            on_timer();
            LRESULT(0)
        }
        WM_NOTICE => {
            show_notices();
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            // Back from sleep: start capture fresh instead of waiting for the watchdog.
            if wparam.0 as u32 == PBT_APMRESUMEAUTOMATIC {
                log::info!("resumed from sleep, restarting capture");
                engine().kill_capture();
                engine().audio_gen.fetch_add(1, Ordering::SeqCst);
            }
            LRESULT(1)
        }
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            engine().shutdown.store(true, Ordering::SeqCst);
            engine().kill_capture();
            LRESULT(0)
        }
        m if m == taskbar_created => {
            // Explorer restarted: put the tray icon back.
            add_icon();
            refresh();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Draws the tray icon: red dot = recording, grey ring = off, amber dot = problem.
fn make_icon(state: IconState) -> HICON {
    const S: i32 = 32;
    let (r, g, b) = match state {
        IconState::Recording => (229u8, 72u8, 77u8),
        IconState::Off => (160, 163, 172),
        IconState::Problem => (245, 165, 36),
    };
    let mut px = vec![0u32; (S * S) as usize];
    let c = (S as f64 - 1.0) / 2.0;
    let outer = S as f64 * 0.42;
    for y in 0..S {
        for x in 0..S {
            let d = ((x as f64 - c).powi(2) + (y as f64 - c).powi(2)).sqrt();
            let mut a = (outer - d + 0.5).clamp(0.0, 1.0);
            if state == IconState::Off {
                // Hollow ring.
                let inner = outer - 5.0;
                a *= (d - inner + 0.5).clamp(0.0, 1.0);
            }
            let a8 = (a * 255.0) as u32;
            // Premultiplied BGRA.
            let pm = |v: u8| ((v as u32 * a8) / 255) & 0xff;
            px[(y * S + x) as usize] = (a8 << 24) | (pm(r) << 16) | (pm(g) << 8) | pm(b);
        }
    }
    unsafe {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: S,
                biHeight: -S,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let Ok(color) = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else { return HICON::default() };
        std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u32, px.len());
        let mask = CreateBitmap(S, S, 1, 1, None);
        let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info).unwrap_or_default();
        let _ = DeleteObject(HGDIOBJ(color.0));
        let _ = DeleteObject(HGDIOBJ(mask.0));
        icon
    }
}
