//! Remembers the window position, size and maximized state between runs.
//!
//! Stored in %APPDATA%\flacsmith\window-gpui.json, next to settings.json
//! (GPUI works in logical pixels and also keeps the maximized state).

use flacsmith_core::settings::AppSettings;
use gpui_kit::*;
use serde::{Deserialize, Serialize};

/// As the Linux screenshots (1100 × 780)
const DEFAULT_SIZE: (f32, f32) = (1100., 780.);
const MIN_VISIBLE: f32 = 80.;

#[derive(Serialize, Deserialize)]
struct Saved {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    #[serde(default)]
    maximized: bool,
}

fn path() -> std::path::PathBuf {
    AppSettings::config_dir().join("window-gpui.json")
}

/// Bounds to open the window with: the saved ones if they are still on a
/// connected display, otherwise the default size centered.
pub fn restore(cx: &App) -> WindowBounds {
    let default = || {
        WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(DEFAULT_SIZE.0), px(DEFAULT_SIZE.1)),
            cx,
        ))
    };
    let Some(s) = std::fs::read_to_string(path())
        .ok()
        .and_then(|t| serde_json::from_str::<Saved>(&t).ok())
    else {
        return default();
    };
    if s.width < 400. || s.height < 300. {
        return default();
    }
    let bounds = Bounds::new(point(px(s.x), px(s.y)), size(px(s.width), px(s.height)));
    // The title bar must be on some display, or the window is unreachable
    // (for example after unplugging a monitor).
    let title_bar = Bounds::new(bounds.origin, size(px(s.width.min(MIN_VISIBLE * 4.)), px(MIN_VISIBLE / 2.)));
    if !cx.displays().iter().any(|d| d.bounds().intersects(&title_bar)) {
        return default();
    }
    if s.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    }
}

pub fn save(bounds: WindowBounds) {
    let (b, maximized) = match bounds {
        WindowBounds::Windowed(b) => (b, false),
        WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => (b, true),
    };
    let saved = Saved {
        x: f32::from(b.origin.x),
        y: f32::from(b.origin.y),
        width: f32::from(b.size.width),
        height: f32::from(b.size.height),
        maximized,
    };
    if let Ok(text) = serde_json::to_string_pretty(&saved) {
        let _ = std::fs::create_dir_all(AppSettings::config_dir());
        let _ = std::fs::write(path(), text);
    }
}

/// Mica and the window frame follow the style of the APP. GPUI ties them to the system style,
/// so the dark style on a light Windows had a light background under light text.
#[cfg(windows)]
pub fn set_dark_frame(window: &Window, dark: bool, cx: &mut App) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
    let hwnd = handle.hwnd.get();
    // When the system style changes, GPUI sets its own value only AFTER our event
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(20)).await;
        unsafe { set_dark_attribute(hwnd as winapi::shared::windef::HWND, dark) };
    })
    .detach();
    unsafe { set_dark_attribute(hwnd as winapi::shared::windef::HWND, dark) };
}

#[cfg(not(windows))]
pub fn set_dark_frame(_: &Window, _: bool, _: &mut App) {}

#[cfg(windows)]
unsafe fn set_dark_attribute(hwnd: winapi::shared::windef::HWND, dark: bool) {
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    let value: winapi::shared::minwindef::BOOL = dark.into();
    winapi::um::dwmapi::DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        &value as *const _ as _,
        std::mem::size_of_val(&value) as u32,
    );
}
