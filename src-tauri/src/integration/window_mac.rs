//! Window chrome that Tauri doesn't expose on macOS.

use objc2::msg_send;
use objc2::runtime::AnyObject;

/// Let the page fill the whole window: no titlebar, no traffic lights.
///
/// The window stays a titled one underneath, because that is what gives it
/// the system's rounded corners and shadow. A borderless window
/// (`decorations(false)`) is a bare rectangle.
///
/// Main thread only, like everything AppKit.
pub fn drop_titlebar(window: &tauri::WebviewWindow) {
    const FULL_SIZE_CONTENT_VIEW: usize = 1 << 15;
    const TITLE_HIDDEN: isize = 1;

    let Ok(ns_window) = window.ns_window() else { return };
    let ns_window = ns_window as *mut AnyObject;
    unsafe {
        let mask: usize = msg_send![ns_window, styleMask];
        let _: () = msg_send![ns_window, setStyleMask: mask | FULL_SIZE_CONTENT_VIEW];
        let _: () = msg_send![ns_window, setTitlebarAppearsTransparent: true];
        let _: () = msg_send![ns_window, setTitleVisibility: TITLE_HIDDEN];
        // Close, minimise, zoom.
        for kind in 0usize..3 {
            let button: *mut AnyObject = msg_send![ns_window, standardWindowButton: kind];
            if !button.is_null() {
                let _: () = msg_send![button, setHidden: true];
            }
        }
    }
}
