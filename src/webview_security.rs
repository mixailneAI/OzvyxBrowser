use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_13;
use windows::core::{BOOL, Interface, PWSTR};
use wry::WebViewExtWindows;

fn failure(message: &str) -> webview2_com::Error {
    webview2_com::Error::CallbackError(message.to_string())
}

pub fn verify_profile(
    webview: &wry::WebView,
    expected_name: &str,
    expected_private: bool,
) -> webview2_com::Result<()> {
    let webview = webview.webview();
    let webview = webview
        .cast::<ICoreWebView2_13>()
        .map_err(|_| failure("WebView2 profile isolation is unsupported"))?;
    let profile = unsafe { webview.Profile() }.map_err(webview2_com::Error::from)?;

    let mut name = PWSTR::null();
    unsafe { profile.ProfileName(&mut name) }.map_err(webview2_com::Error::from)?;
    let actual_name = webview2_com::take_pwstr(name);
    if actual_name != expected_name {
        return Err(failure("WebView2 profile name was not applied"));
    }

    let mut private = BOOL(0);
    unsafe { profile.IsInPrivateModeEnabled(&mut private) }.map_err(webview2_com::Error::from)?;
    if private.as_bool() != expected_private {
        return Err(failure("WebView2 private mode was not applied"));
    }
    Ok(())
}
