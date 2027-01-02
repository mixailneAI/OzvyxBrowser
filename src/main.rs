#![windows_subsystem = "windows"]

mod app;
mod chrome;
mod chrome_layer;
mod downloads;
mod engine;
mod html;
#[cfg(feature = "native-renderer")]
mod native_engine;
#[cfg(all(feature = "native-renderer", windows))]
mod native_presenter;
#[cfg(all(feature = "native-renderer", not(windows)))]
mod native_presenter {
    use tao::{dpi::PhysicalSize, window::Window};

    pub fn present(
        _window: &Window,
        _pixels: &[u32],
        _size: PhysicalSize<u32>,
    ) -> Result<(), String> {
        Err("Native renderer is only supported on Windows".to_string())
    }
}
mod index;
mod ipc;
#[cfg(feature = "native-renderer")]
mod native_window;
mod random;
mod server;
mod storage;
mod tabs;
mod update;
mod websearch;
#[cfg(windows)]
mod webview_security;

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(windows)]
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::{
    event_loop::{ControlFlow, EventLoopBuilder},
    window::WindowBuilder,
};
use wry::WebViewBuilder;

use server::ServerState;
use tabs::TabEvent;

#[cfg(windows)]
const WEBVIEW_BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI --autoplay-policy=no-user-gesture-required --no-first-run --no-default-browser-check --disable-background-networking --disable-component-update --disable-sync --metrics-recording-only";

fn exe_dir() -> std::path::PathBuf {
    std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn data_dir(exe_dir: &std::path::Path) -> std::path::PathBuf {
    let legacy_files = [
        "settings.json",
        "index.json",
        "bookmarks.json",
        "secrets.json",
        "quick.json",
        "history.json",
    ];
    if legacy_files
        .into_iter()
        .any(|name| exe_dir.join(name).exists())
    {
        return exe_dir.to_path_buf();
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            let dir = std::path::PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("OzvyxBrowser");
            if std::fs::create_dir_all(&dir).is_ok() {
                return dir;
            }
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(base) = std::env::var_os("XDG_DATA_HOME") {
            let dir = std::path::PathBuf::from(base).join("OzvyxBrowser");
            if std::fs::create_dir_all(&dir).is_ok() {
                return dir;
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            let dir = std::path::PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("OzvyxBrowser");
            if std::fs::create_dir_all(&dir).is_ok() {
                return dir;
            }
        }
    }

    for variable in ["LOCALAPPDATA", "APPDATA"] {
        if let Some(base) = std::env::var_os(variable) {
            let dir = std::path::PathBuf::from(base).join("OzvyxBrowser");
            if std::fs::create_dir_all(&dir).is_ok() {
                return dir;
            }
        }
    }
    exe_dir.to_path_buf()
}

fn resource_dir(exe_dir: &std::path::Path) -> std::path::PathBuf {
    #[cfg(target_os = "macos")]
    {
        if exe_dir.file_name().and_then(|name| name.to_str()) == Some("MacOS") {
            if let Some(resources) = exe_dir.parent().map(|parent| parent.join("Resources")) {
                if resources.join("start.html").is_file() {
                    return resources;
                }
            }
        }
    }
    exe_dir.to_path_buf()
}

fn page_url(file_name: &str) -> String {
    format!("http://127.0.0.1:{}/{}", server::API_PORT, file_name)
}

fn current_session_token(token: &server::SharedSessionToken) -> wry::Result<String> {
    token
        .lock()
        .map(|token| token.clone())
        .map_err(|_| wry::Error::Io(std::io::Error::other("Session token lock is unavailable")))
}

pub(crate) fn set_session_cookie(webview: &wry::WebView, token: &str) -> wry::Result<()> {
    for domain in ["127.0.0.1", "localhost"] {
        let cookie = wry::cookie::Cookie::build(("ozvyx_session", token))
            .domain(domain)
            .path("/")
            .http_only(true)
            .secure(true)
            .same_site(wry::cookie::SameSite::Strict)
            .build();
        webview.set_cookie(&cookie)?;
        let cookies = webview.cookies_for_url(&format!("https://{domain}/"))?;
        if !cookies.iter().any(|cookie| {
            cookie.name() == "ozvyx_session"
                && cookie.value() == token
                && cookie.http_only() == Some(true)
        }) {
            return Err(wry::Error::Io(std::io::Error::other(
                "Session cookie was not applied with HttpOnly",
            )));
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build_content_webview<F>(
    window: &tao::window::Window,
    parent: Option<&wry::WebView>,
    script: String,
    ipc_handler: F,
    navigation: Arc<engine::NavigationState>,
    incognito: bool,
    profile_name: String,
    download_manager: Arc<Mutex<downloads::DownloadManager>>,
) -> wry::Result<wry::WebView>
where
    F: Fn(wry::http::Request<String>) + 'static,
{
    let navigation_policy = Arc::clone(&navigation);
    let mut builder = WebViewBuilder::new()
        .with_url("about:blank")
        .with_initialization_script(script)
        .with_ipc_handler(ipc_handler)
        .with_navigation_handler(move |url| {
            engine::validate_webview_url(&url) && navigation_policy.allowed(&url)
        })
        .with_incognito(incognito)
        .with_general_autofill_enabled(!incognito)
        .with_clipboard(false)
        .with_visible(false)
        .with_focused(false);
    if incognito {
        builder = builder.with_permission_handler(|_| wry::PermissionResponse::Deny);
    }
    #[cfg(windows)]
    {
        use wry::{WebViewBuilderExtWindows, WebViewExtWindows};
        builder = builder.with_additional_browser_args(WEBVIEW_BROWSER_ARGS);
        builder = builder.with_profile_name(profile_name);
        if let Some(parent) = parent {
            builder = builder.with_environment(parent.environment());
        }
    }
    #[cfg(not(windows))]
    {
        let _ = parent;
        let _ = profile_name;
    }
    let builder = downloads::attach_download_handlers(builder, download_manager);
    builder.build(window)
}

#[cfg(windows)]
fn show_startup_splash(window: &tao::window::Window) {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{
        CreateSolidBrush, DeleteObject, FillRect, GetDC, ReleaseDC,
    };

    let size = window.inner_size();
    if size.width == 0 || size.height == 0 {
        return;
    }
    let hwnd = window.hwnd() as _;
    unsafe {
        let dc = GetDC(hwnd);
        if dc.is_null() {
            return;
        }
        let background = CreateSolidBrush(0x0020_1818);
        let full = RECT {
            left: 0,
            top: 0,
            right: size.width as i32,
            bottom: size.height as i32,
        };
        FillRect(dc, &full, background);
        DeleteObject(background);
        let top_brush = CreateSolidBrush(0x002d_2424);
        let top = RECT {
            left: 0,
            top: 0,
            right: size.width as i32,
            bottom: 42,
        };
        FillRect(dc, &top, top_brush);
        DeleteObject(top_brush);
        let accent = CreateSolidBrush(0x00f6_5c8b);
        let center_x = size.width as i32 / 2;
        let center_y = size.height as i32 / 2;
        let indicator = RECT {
            left: center_x - 60,
            top: center_y,
            right: center_x + 60,
            bottom: center_y + 4,
        };
        FillRect(dc, &indicator, accent);
        DeleteObject(accent);
        ReleaseDC(hwnd, dc);
    }
    window.set_title("OzvyxBrowser — Загрузка...");
}

#[cfg(not(windows))]
fn show_startup_splash(_window: &tao::window::Window) {}

pub(crate) fn load_window_icon() -> Option<tao::window::Icon> {
    const ICON_SIZE: u32 = 64;
    let pixels = include_bytes!("../assets/ozvyx-browser.rgba").to_vec();
    tao::window::Icon::from_rgba(pixels, ICON_SIZE, ICON_SIZE).ok()
}

fn main() -> wry::Result<()> {
    let event_loop = EventLoopBuilder::<TabEvent>::with_user_event().build();
    let window_builder = WindowBuilder::new()
        .with_title("OzvyxBrowser")
        .with_decorations(false)
        .with_inner_size(tao::dpi::PhysicalSize::new(1280u32, 800u32))
        .with_min_inner_size(tao::dpi::PhysicalSize::new(640u32, 480u32))
        .with_position(tao::dpi::PhysicalPosition::new(100, 100));
    #[cfg(windows)]
    let window_builder = window_builder.with_undecorated_shadow(false);
    let window = window_builder.build(&event_loop).unwrap();
    show_startup_splash(&window);

    let dir = exe_dir();
    let static_dir = resource_dir(&dir);
    let storage_dir = data_dir(&dir);
    let settings_path = storage_dir
        .join("settings.json")
        .to_string_lossy()
        .to_string();
    let index_path = storage_dir.join("index.json").to_string_lossy().to_string();
    let bookmarks_path = storage_dir
        .join("bookmarks.json")
        .to_string_lossy()
        .to_string();
    let secrets_path = storage_dir
        .join("secrets.json")
        .to_string_lossy()
        .to_string();
    let quick_path = storage_dir.join("quick.json").to_string_lossy().to_string();
    let history_path = storage_dir
        .join("history.json")
        .to_string_lossy()
        .to_string();

    let index = Arc::new(Mutex::new(index::load_index(&index_path)));
    let settings = Arc::new(Mutex::new(storage::Settings::load(&settings_path)));
    let bookmarks = Arc::new(Mutex::new(storage::load_bookmarks(&bookmarks_path)));
    let secrets = Arc::new(Mutex::new(storage::load_secrets(&secrets_path)));
    let quick = Arc::new(Mutex::new(storage::load_quick(&quick_path)));
    let history = Arc::new(Mutex::new(storage::load_history(&history_path)));
    let update_info = Arc::new(Mutex::new(None));
    let incognito = Arc::new(AtomicBool::new(settings.lock().unwrap().incognito));
    let custom_engine = Arc::new(AtomicBool::new(cfg!(feature = "native-renderer")));
    let normal_download_manager = Arc::new(Mutex::new(downloads::DownloadManager::new()));
    let incognito_download_manager = Arc::new(Mutex::new(downloads::DownloadManager::new()));
    let normal_session_token = server::new_session_token();
    let incognito_session_token = Arc::new(Mutex::new(server::new_session_token()));

    let state = ServerState {
        custom_engine: Arc::clone(&custom_engine),
        index: Arc::clone(&index),
        settings: Arc::clone(&settings),
        bookmarks: Arc::clone(&bookmarks),
        secrets: Arc::clone(&secrets),
        quick,
        history,
        update_info: Arc::clone(&update_info),
        downloads: Arc::clone(&normal_download_manager),
        incognito_downloads: Arc::clone(&incognito_download_manager),
        settings_path,
        index_path: index_path.clone(),
        bookmarks_path: bookmarks_path.clone(),
        secrets_path,
        quick_path,
        history_path,
        data_dir: storage_dir.to_string_lossy().to_string(),
        static_dir: static_dir.to_string_lossy().to_string(),
        normal_session_token: normal_session_token.clone(),
        incognito_session_token: incognito_session_token.clone(),
    };
    if let Err(e) = server::start_server(state) {
        let _ = std::fs::write(
            storage_dir.join("api.log"),
            format!("BIND FAILED on port {}: {}\n", server::API_PORT, e),
        );
        return Err(e.into());
    }
    update::start_background_check(
        Arc::clone(&settings),
        Arc::clone(&secrets),
        Arc::clone(&update_info),
        Arc::clone(&incognito),
    );

    let (theme, search_engine, show_toolbar, toolbar_position, animations, accent) = {
        let s = settings.lock().unwrap();
        (
            s.theme.clone(),
            s.search_engine.clone(),
            s.show_toolbar,
            s.toolbar_position.clone(),
            s.animations,
            s.accent.clone(),
        )
    };

    let home_url = page_url("start.html");
    let search_url = page_url("search.html");
    let settings_url = page_url("settings.html");
    let bookmarks_url = page_url("bookmarks.html");
    let downloads_url = page_url("downloads.html");
    let chrome_url = page_url("chrome.html");
    let make_chrome_js =
        |chrome_ui: bool, show_strip: bool, show_toolbar: bool, incognito: bool| {
            chrome::CHROME_JS
                .replace("__HOME_URL__", &home_url)
                .replace("__SEARCH_URL__", &search_url)
                .replace("__SETTINGS_URL__", &settings_url)
                .replace("__BOOKMARKS_URL__", &bookmarks_url)
                .replace("__DOWNLOADS_URL__", &downloads_url)
                .replace("__THEME__", &theme)
                .replace("__ACCENT__", &accent)
                .replace("__SEARCH_ENGINE__", &search_engine)
                .replace("__CHROME_UI__", if chrome_ui { "true" } else { "false" })
                .replace("__INCOGNITO__", if incognito { "true" } else { "false" })
                .replace("__SHOW_STRIP__", if show_strip { "true" } else { "false" })
                .replace(
                    "__SHOW_TOOLBAR__",
                    if show_toolbar { "true" } else { "false" },
                )
                .replace("__TOOLBAR_POSITION__", &toolbar_position)
                .replace("__ANIMATIONS__", if animations { "true" } else { "false" })
        };
    let content_js = make_chrome_js(false, false, false, false);
    let incognito_content_js = make_chrome_js(false, false, false, true);
    let panel_js = make_chrome_js(true, true, show_toolbar, false);

    let proxy = event_loop.create_proxy();
    let active_tab_id = Arc::new(AtomicU32::new(1));
    let normal_sender_tab_id = Arc::new(AtomicU32::new(1));
    let incognito_sender_tab_id = Arc::new(AtomicU32::new(1));
    let internal_navigation = Arc::new(engine::NavigationState::new());
    let normal_ipc = ipc::IpcShared::new(
        tabs::IpcContext::Normal,
        Arc::clone(&internal_navigation),
        Arc::clone(&normal_sender_tab_id),
        Arc::clone(&incognito),
        Arc::clone(&bookmarks),
        bookmarks_path.clone(),
        proxy.clone(),
    );
    let webview = build_content_webview(
        &window,
        None,
        content_js.clone(),
        normal_ipc.handler(),
        Arc::clone(&internal_navigation),
        false,
        "ozvyx-normal".to_string(),
        Arc::clone(&normal_download_manager),
    )?;
    #[cfg(windows)]
    crate::webview_security::verify_profile(&webview, "ozvyx-normal", false)?;
    set_session_cookie(&webview, &normal_session_token)?;
    window.set_title("OzvyxBrowser");

    let incognito_cookie_token = incognito_session_token.clone();
    let incognito_factory = {
        let script = incognito_content_js.clone();
        let sender_tab_id = Arc::clone(&incognito_sender_tab_id);
        let active_incognito = Arc::clone(&incognito);
        let bookmarks = Arc::clone(&bookmarks);
        let bookmarks_path = bookmarks_path.clone();
        let proxy = proxy.clone();
        let download_manager = Arc::clone(&incognito_download_manager);
        move |window: &tao::window::Window,
              parent: &wry::WebView|
              -> wry::Result<(wry::WebView, Arc<engine::NavigationState>)> {
            let navigation = Arc::new(engine::NavigationState::new());
            let profile_token = crate::random::token();
            let profile_name = format!("ozvyx-private-{}", &profile_token[..16]);
            let ipc = ipc::IpcShared::new(
                tabs::IpcContext::Incognito,
                Arc::clone(&navigation),
                Arc::clone(&sender_tab_id),
                Arc::clone(&active_incognito),
                Arc::clone(&bookmarks),
                bookmarks_path.clone(),
                proxy.clone(),
            );
            let webview = build_content_webview(
                window,
                Some(parent),
                script.clone(),
                ipc.handler(),
                Arc::clone(&navigation),
                true,
                profile_name.clone(),
                Arc::clone(&download_manager),
            )?;
            #[cfg(windows)]
            crate::webview_security::verify_profile(&webview, &profile_name, true)?;
            let token = current_session_token(&incognito_cookie_token)?;
            set_session_cookie(&webview, &token)?;
            Ok((webview, navigation))
        }
    };

    let chrome_normal_token = normal_session_token.clone();
    let chrome_incognito_token = incognito_session_token.clone();
    let chrome_factory = {
        let active_incognito = Arc::clone(&incognito);
        let bookmarks = Arc::clone(&bookmarks);
        let bookmarks_path = bookmarks_path.clone();
        let proxy = proxy.clone();
        move |window: &tao::window::Window, parent: &wry::WebView, private: bool, tab_id: u32| {
            let profile_token = crate::random::token();
            let profile_name = format!(
                "ozvyx-chrome-{}-{}",
                if private { "private" } else { "normal" },
                &profile_token[..12]
            );
            let panel_navigation = Arc::new(engine::NavigationState::new());
            let panel_tab_id = Arc::new(AtomicU32::new(tab_id));
            let chrome_ipc = ipc::IpcShared::new(
                tabs::IpcContext::Chrome { private },
                Arc::clone(&panel_navigation),
                panel_tab_id,
                Arc::clone(&active_incognito),
                Arc::clone(&bookmarks),
                bookmarks_path.clone(),
                proxy.clone(),
            );
            let panel_navigation_policy = Arc::clone(&panel_navigation);
            let panel_builder = WebViewBuilder::new()
                .with_url(chrome_url.as_str())
                .with_incognito(private)
                .with_initialization_script(panel_js.as_str())
                .with_ipc_handler(chrome_ipc.handler())
                .with_navigation_handler(move |url| {
                    url == "about:blank"
                        || (engine::is_local_api(&url) && panel_navigation_policy.allowed(&url))
                })
                .with_general_autofill_enabled(false)
                .with_clipboard(false)
                .with_transparent(true)
                .with_visible(false)
                .with_focused(false);

            #[cfg(windows)]
            let panel_builder = {
                use wry::{WebViewBuilderExtWindows, WebViewExtWindows};
                panel_builder
                    .with_additional_browser_args(WEBVIEW_BROWSER_ARGS)
                    .with_environment(parent.environment())
                    .with_profile_name(profile_name.clone())
            };
            #[cfg(not(windows))]
            let _ = parent;

            let panel = panel_builder.build(window)?;
            #[cfg(windows)]
            crate::webview_security::verify_profile(&panel, &profile_name, private)?;
            let token = if private {
                current_session_token(&chrome_incognito_token)?
            } else {
                chrome_normal_token.clone()
            };
            set_session_cookie(&panel, &token)?;
            Ok(panel)
        }
    };

    let tabs = tabs::Tabs::new(&home_url, incognito.load(Ordering::Relaxed));
    active_tab_id.store(tabs.active, Ordering::Relaxed);

    #[cfg(feature = "native-renderer")]
    let native_window = Some(crate::native_window::NativeWindow::new());
    #[cfg(not(feature = "native-renderer"))]
    let native_window = None;
    let mut application = app::App::new(
        window,
        native_window,
        webview,
        chrome_factory,
        tabs,
        app::AppContext {
            custom_engine: Arc::clone(&custom_engine),
            internal_navigation: Arc::clone(&internal_navigation),
            incognito_webview_factory: Some(Box::new(incognito_factory)),
            incognito: Arc::clone(&incognito),
            active_tab_id: Arc::clone(&active_tab_id),
            normal_sender_tab_id: Arc::clone(&normal_sender_tab_id),
            incognito_sender_tab_id: Arc::clone(&incognito_sender_tab_id),
            #[cfg(feature = "native-renderer")]
            proxy: proxy.clone(),
            home_url: home_url.clone(),
            incognito_session_token: Arc::clone(&incognito_session_token),
            incognito_downloads: Arc::clone(&incognito_download_manager),
        },
    );
    application.initialize();
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        application.handle_event(event, control_flow);
    });
}

#[cfg(test)]
mod tests {
    use super::data_dir;

    #[test]
    fn legacy_portable_data_dir_is_preserved() {
        let dir = std::env::temp_dir().join(format!("ozvyx-data-dir-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("settings.json"), "{}").unwrap();
        assert_eq!(data_dir(&dir), dir);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
