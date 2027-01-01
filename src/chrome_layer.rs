use crate::tabs::ChromeRect;
use wry::WebView;

/// Ограничивает слой панели видимыми прямоугольниками.
/// Вне этих областей клики проходят к WebView с сайтом.
#[cfg(windows)]
pub fn set_chrome_region(webview: &WebView, regions: &[ChromeRect]) {
    use std::ptr;
    use windows_sys::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, DeleteObject, HRGN, RGN_OR, SetWindowRgn,
    };
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use wry::WebViewExtWindows;

    let hwnd = webview.hwnd().0 as _;
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let scale = if dpi == 0 { 1.0 } else { dpi as f64 / 96.0 };
    let scale_coordinate = |value: i32| (value as f64 * scale).round() as i32;
    let mut region: HRGN = ptr::null_mut();
    for rect in regions {
        if rect.width == 0 || rect.height == 0 {
            continue;
        }
        let next = unsafe {
            CreateRectRgn(
                scale_coordinate(rect.x),
                scale_coordinate(rect.y),
                scale_coordinate(rect.x.saturating_add(rect.width as i32)),
                scale_coordinate(rect.y.saturating_add(rect.height as i32)),
            )
        };
        if next.is_null() {
            continue;
        }
        if region.is_null() {
            region = next;
        } else {
            unsafe {
                CombineRgn(region, region, next, RGN_OR);
                DeleteObject(next);
            }
        }
    }

    if region.is_null() {
        let _ = webview.set_visible(false);
        return;
    }
    let result = unsafe { SetWindowRgn(hwnd, region, 1) };
    if result == 0 {
        unsafe {
            DeleteObject(region);
        }
        let _ = webview.set_visible(false);
        return;
    }
    let _ = webview.set_visible(true);
}

#[cfg(not(windows))]
pub fn set_chrome_region(webview: &WebView, regions: &[ChromeRect]) {
    let visible = regions.iter().any(|rect| rect.width > 0 && rect.height > 0);
    let _ = webview.set_visible(visible);
}
