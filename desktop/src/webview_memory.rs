//! Снижаем расход памяти свёрнутого окна, сохраняя соединение с ядром.
use std::cell::Cell;
use tauri::{WebviewWindow, WindowEvent};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL,
    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
};
use windows_core::Interface;

fn target_level(
    was_minimized: bool,
    minimized: bool,
) -> Option<COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL> {
    match (was_minimized, minimized) {
        (false, true) => Some(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW),
        (true, false) => Some(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL),
        _ => None,
    }
}

pub fn install(window: &WebviewWindow) {
    let main = window.clone();
    let was_minimized = Cell::new(false);
    window.on_window_event(move |event| {
        // Windows сообщает о сворачивании и восстановлении через WM_SIZE.
        if !matches!(event, WindowEvent::Resized(_)) {
            return;
        }
        let Ok(minimized) = main.is_minimized() else {
            return;
        };
        let Some(level) = target_level(was_minimized.replace(minimized), minimized) else {
            return;
        };
        // SAFETY: объекты COM используются на потоке окна только внутри with_webview.
        // Старые версии WebView2 без ICoreWebView2_19 работают как раньше.
        let _ = main.with_webview(move |webview| unsafe {
            let _ = webview
                .controller()
                .CoreWebView2()
                .and_then(|core| core.cast::<ICoreWebView2_19>())
                .and_then(|core| core.SetMemoryUsageTargetLevel(level));
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_minimizing_and_restoring_change_the_target() {
        assert_eq!(target_level(false, false), None);
        assert_eq!(
            target_level(false, true),
            Some(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW)
        );
        assert_eq!(target_level(true, true), None);
        assert_eq!(
            target_level(true, false),
            Some(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL)
        );
    }
}
