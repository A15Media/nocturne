use crate::AppState;
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

pub fn lock_now(app: &AppHandle, reason: &str) {
    let st = app.state::<AppState>();
    if st.store.lock().session.is_none() {
        return;
    }
    st.jobs.cancel_all();
    {
        let mut s = st.store.lock();
        if let Ok(idx) = s.index_mut() {
            for j in idx.jobs.iter_mut().filter(|j| j.status == "running") {
                j.status = "interrupted".into();
                j.note = "Interrupted by lock".into();
            }
        }
        let _ = s.save();
        s.lock();
    }
    if let Some(w) = app.get_webview_window("main") {
        set_capture_block(&w, false);
    }
    let _ = app.emit("force-lock", reason);
}

pub fn set_capture_block(w: &WebviewWindow, on: bool) {
    #[cfg(windows)]
    {
        let w2 = w.clone();
        let _ = w.run_on_main_thread(move || {
            use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE};
            if let Ok(h) = w2.hwnd() {
                unsafe {
                    SetWindowDisplayAffinity(h.0 as _, if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE });
                }
            }
        });
    }
    #[cfg(not(windows))]
    let _ = (w, on);
}

#[cfg(windows)]
fn workstation_locked() -> bool {
    use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, OpenInputDesktop, SwitchDesktop, DESKTOP_SWITCHDESKTOP};
    unsafe {
        let h = OpenInputDesktop(0, 0, DESKTOP_SWITCHDESKTOP);
        if h.is_null() {
            return true;
        }
        let ok = SwitchDesktop(h);
        CloseDesktop(h);
        ok == 0
    }
}

#[cfg(not(windows))]
fn workstation_locked() -> bool {
    false
}

pub fn spawn_watch(app: AppHandle) {
    std::thread::spawn(move || {
        let mut prev = SystemTime::now();
        loop {
            std::thread::sleep(Duration::from_millis(1200));
            let now = SystemTime::now();
            let slept = now.duration_since(prev).map(|d| d > Duration::from_secs(20)).unwrap_or(true);
            prev = now;
            let unlocked = app.state::<AppState>().store.lock().session.is_some();
            if unlocked && (slept || workstation_locked()) {
                lock_now(&app, if slept { "sleep" } else { "system-lock" });
            }
        }
    });
}

pub fn on_window_event(w: &tauri::Window, ev: &tauri::WindowEvent) {
    let app = w.app_handle();
    let (on_min, on_blur) = {
        let st = app.state::<AppState>();
        let s = st.store.lock();
        match s.index() {
            Ok(i) => (i.settings.lock_on_minimize, i.settings.lock_on_blur),
            Err(_) => return,
        }
    };
    match ev {
        tauri::WindowEvent::Focused(false) if on_blur => lock_now(app, "blur"),
        tauri::WindowEvent::Resized(_) if on_min && w.is_minimized().unwrap_or(false) => lock_now(app, "minimize"),
        _ => {}
    }
}
