use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[cfg(feature = "native-renderer")]
use tao::event::MouseButton;
#[cfg(feature = "native-renderer")]
use tao::event_loop::EventLoopProxy;
use tao::{
    dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize},
    event::{ElementState, Event, KeyEvent, WindowEvent},
    event_loop::ControlFlow,
    keyboard::{Key, ModifiersState},
    window::Window,
};
use wry::WebView;

use crate::{
    engine,
    tabs::{ChromeRect, TabEvent, Tabs},
};
#[cfg(feature = "native-renderer")]
use crate::{
    native_engine,
    native_window::{NativeAction, NativeWindow},
};
#[cfg(not(feature = "native-renderer"))]
type NativeWindow = ();

type ChromeFactory = Box<dyn FnOnce(&Window, &WebView) -> wry::Result<WebView>>;
pub type IncognitoWebViewFactory =
    Box<dyn FnOnce(&Window) -> wry::Result<(WebView, Arc<engine::NavigationState>)>>;

pub struct AppContext {
    pub custom_engine: Arc<AtomicBool>,
    pub internal_navigation: Arc<engine::NavigationState>,
    pub incognito_webview_factory: Option<IncognitoWebViewFactory>,
    pub incognito: Arc<AtomicBool>,
    #[cfg(feature = "native-renderer")]
    pub proxy: EventLoopProxy<TabEvent>,
    pub home_url: String,
}

pub struct App {
    window: Window,
    native_window: Option<NativeWindow>,
    native_active: bool,
    webview: WebView,
    incognito_webview: Option<WebView>,
    incognito_navigation: Option<Arc<engine::NavigationState>>,
    incognito_webview_factory: Option<IncognitoWebViewFactory>,
    chrome_webview: Option<WebView>,
    chrome_factory: Option<ChromeFactory>,
    chrome_init_deadline: Option<std::time::Instant>,
    last_chrome_layout: Option<(ChromeRect, Vec<ChromeRect>)>,
    tabs: Tabs,
    custom_engine: Arc<AtomicBool>,
    internal_navigation: Arc<engine::NavigationState>,
    incognito: Arc<AtomicBool>,
    #[cfg(feature = "native-renderer")]
    proxy: EventLoopProxy<TabEvent>,
    home_url: String,
    modifiers: ModifiersState,
}

pub fn should_use_native(url: &str, custom: bool) -> bool {
    custom && engine::is_external_http(url)
}

fn into_wry_rect(rect: ChromeRect) -> wry::Rect {
    wry::Rect {
        position: LogicalPosition::new(rect.x as f64, rect.y as f64).into(),
        size: LogicalSize::new(rect.width as f64, rect.height as f64).into(),
    }
}

impl App {
    pub fn new<F>(
        window: Window,
        native_window: Option<NativeWindow>,
        webview: WebView,
        chrome_factory: F,
        tabs: Tabs,
        context: AppContext,
    ) -> Self
    where
        F: FnOnce(&Window, &WebView) -> wry::Result<WebView> + 'static,
    {
        Self {
            window,
            native_window,
            native_active: false,
            webview,
            incognito_webview: None,
            incognito_navigation: None,
            incognito_webview_factory: context.incognito_webview_factory,
            chrome_webview: None,
            chrome_factory: Some(Box::new(chrome_factory)),
            chrome_init_deadline: None,
            last_chrome_layout: None,
            tabs,
            custom_engine: context.custom_engine,
            internal_navigation: context.internal_navigation,
            incognito: context.incognito,
            #[cfg(feature = "native-renderer")]
            proxy: context.proxy,
            home_url: context.home_url,
            modifiers: ModifiersState::default(),
        }
    }

    pub fn initialize(&mut self) {
        let url = self
            .tabs
            .active_tab()
            .map(|tab| tab.url.clone())
            .unwrap_or_else(|| self.home_url.clone());
        self.navigate_with_history(url, false);
    }

    fn active_webview(&self) -> Option<&WebView> {
        if self.tabs.active_incognito() {
            self.incognito_webview.as_ref()
        } else {
            Some(&self.webview)
        }
    }

    fn active_navigation(&self) -> Option<Arc<engine::NavigationState>> {
        if self.tabs.active_incognito() {
            self.incognito_navigation.clone()
        } else {
            Some(Arc::clone(&self.internal_navigation))
        }
    }

    fn set_active_incognito(&mut self, value: bool) {
        if self.tabs.active_incognito() == value {
            return;
        }
        self.tabs.toggle_active_incognito();
        self.incognito.store(value, Ordering::Relaxed);
        if let Some(url) = self.tabs.active_tab().map(|tab| tab.url.clone()) {
            self.navigate(url);
        } else {
            self.push_tabs_state();
        }
    }

    fn ensure_incognito_webview(&mut self) -> bool {
        if !self.tabs.active_incognito() || self.incognito_webview.is_some() {
            return true;
        }
        let Some(factory) = self.incognito_webview_factory.take() else {
            return false;
        };
        match factory(&self.window) {
            Ok((webview, navigation)) => {
                let _ = webview.set_visible(false);
                self.incognito_webview = Some(webview);
                self.incognito_navigation = Some(navigation);
                self.set_webview_bounds(self.window.inner_size());
                if let Some(webview) = self.incognito_webview.as_ref() {
                    self.tabs.push_state(webview);
                }
                true
            }
            Err(error) => {
                let _ = std::fs::write(
                    std::env::temp_dir().join("ozvyx-incognito-init.log"),
                    error.to_string(),
                );
                false
            }
        }
    }

    pub fn handle_event(&mut self, event: Event<'_, TabEvent>, control_flow: &mut ControlFlow) {
        self.ensure_chrome_webview(control_flow);
        match event {
            Event::UserEvent(event) => self.handle_tab_event(event, control_flow),
            Event::WindowEvent {
                window_id, event, ..
            } if window_id == self.window.id() => {
                #[cfg(feature = "native-renderer")]
                if self.native_active {
                    self.handle_native_event(event, control_flow);
                } else {
                    self.handle_main_event(event, control_flow);
                }
                #[cfg(not(feature = "native-renderer"))]
                self.handle_main_event(event, control_flow);
            }
            #[cfg(feature = "native-renderer")]
            Event::RedrawRequested(window_id)
                if window_id == self.window.id() && self.native_active =>
            {
                self.present_native();
            }
            _ => {}
        }
    }

    fn handle_main_event(&mut self, event: WindowEvent<'_>, control_flow: &mut ControlFlow) {
        match event {
            WindowEvent::Resized(size) => {
                self.set_webview_bounds(size);
            }
            WindowEvent::CloseRequested => *control_flow = ControlFlow::Exit,
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers,
            WindowEvent::KeyboardInput { event, .. } => {
                self.handle_main_keyboard(&event, control_flow);
            }
            _ => {}
        }
    }

    fn handle_main_keyboard(&mut self, event: &KeyEvent, control_flow: &mut ControlFlow) {
        if event.state != ElementState::Pressed {
            return;
        }
        let control = self.modifiers.contains(ModifiersState::CONTROL);
        let alt = self.modifiers.contains(ModifiersState::ALT);
        if control {
            if matches!(&event.logical_key, Key::Tab) && self.tabs.items.len() > 1 {
                let current = self
                    .tabs
                    .items
                    .iter()
                    .position(|tab| tab.id == self.tabs.active)
                    .unwrap_or(0);
                let next = if self.modifiers.contains(ModifiersState::SHIFT) {
                    (current + self.tabs.items.len() - 1) % self.tabs.items.len()
                } else {
                    (current + 1) % self.tabs.items.len()
                };
                let id = self.tabs.items[next].id;
                self.handle_tab_event(
                    TabEvent::TabAction {
                        action: "switch".to_string(),
                        id,
                    },
                    control_flow,
                );
                return;
            }
            if let Key::Character(character) = &event.logical_key {
                let character = character.to_ascii_lowercase();
                let action = if self.modifiers.contains(ModifiersState::SHIFT) && character == "n" {
                    Some("new_incognito")
                } else {
                    match character.as_str() {
                        "t" => Some("new"),
                        "w" => Some("close"),
                        _ => None,
                    }
                };
                if let Some(action) = action {
                    let id = if action == "close" {
                        self.tabs.active
                    } else {
                        0
                    };
                    self.handle_tab_event(
                        TabEvent::TabAction {
                            action: action.to_string(),
                            id,
                        },
                        control_flow,
                    );
                    return;
                }
                match character.as_str() {
                    "l" => {
                        self.handle_content_action("focus_address");
                        return;
                    }
                    "r" => {
                        self.handle_content_action("reload");
                        return;
                    }
                    _ => {}
                }
            }
            match &event.logical_key {
                Key::F5 => {
                    self.handle_content_action("reload");
                    return;
                }
                Key::F6 => {
                    self.handle_content_action("focus_address");
                    return;
                }
                _ => {}
            }
        }
        if alt {
            match &event.logical_key {
                Key::ArrowLeft => self.handle_content_action("back"),
                Key::ArrowRight => self.handle_content_action("forward"),
                _ => {}
            }
        }
    }

    #[cfg(feature = "native-renderer")]
    fn handle_native_event(&mut self, event: WindowEvent<'_>, control_flow: &mut ControlFlow) {
        match event {
            WindowEvent::Resized(size) => {
                self.set_webview_bounds(size);
                self.window.request_redraw();
            }
            WindowEvent::CloseRequested => *control_flow = ControlFlow::Exit,
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(native) = self.native_window.as_mut() {
                    native.set_cursor(position);
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let action = self.native_window.as_mut().map(|native| {
                    let (x, y) = native.cursor_position();
                    native.click(&self.window, &self.tabs, x, y)
                });
                if let Some(action) = action {
                    self.handle_native_action(action, control_flow);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if let Some(native) = self.native_window.as_mut() {
                    native.scroll(&self.window, delta);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let action = self
                    .native_window
                    .as_mut()
                    .map(|native| native.key(&event, self.modifiers));
                if let Some(action) = action {
                    self.handle_native_action(action, control_flow);
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers,
            WindowEvent::ReceivedImeText(text) => {
                if let Some(native) = self.native_window.as_mut() {
                    native.ime_text(&self.window, &text);
                }
            }
            _ => {}
        }
    }

    fn handle_tab_event(&mut self, event: TabEvent, control_flow: &mut ControlFlow) {
        match event {
            TabEvent::TabsInit => self.push_tabs_state(),
            TabEvent::TabAction { action, id } => {
                let mut destination = None;
                match action.as_str() {
                    "new" => {
                        self.tabs.add_tab(&self.home_url, false);
                        destination = Some(self.home_url.clone());
                    }
                    "new_incognito" => {
                        self.tabs.add_tab(&self.home_url, true);
                        destination = Some(self.home_url.clone());
                    }
                    "toggle_incognito" => {
                        self.tabs.toggle_active_incognito();
                        destination = self.tabs.active_tab().map(|tab| tab.url.clone());
                    }
                    "switch" => {
                        destination = self.tabs.set_active(id);
                    }
                    "close" => {
                        let url = self.tabs.close(id, &self.home_url);
                        if !url.is_empty() {
                            destination = Some(url);
                        }
                    }
                    _ => {}
                }
                self.incognito
                    .store(self.tabs.active_incognito(), Ordering::Relaxed);
                if let Some(url) = destination {
                    self.navigate(url);
                } else {
                    self.push_tabs_state();
                    self.present_native();
                }
            }
            TabEvent::Navigate { url } => self.navigate(url),
            TabEvent::WindowAction { action } => self.handle_window_action(&action, control_flow),
            TabEvent::ChromeLayout { content, regions } => {
                self.apply_chrome_layout(content, regions)
            }
            TabEvent::ChromeSettings {
                show_toolbar,
                toolbar_position,
                theme,
                search_engine,
                accent,
                animations,
                incognito,
            } => {
                if let Some(value) = incognito {
                    self.set_active_incognito(value);
                }
                self.apply_chrome_settings(
                    show_toolbar,
                    toolbar_position,
                    theme,
                    search_engine,
                    accent,
                    animations,
                );
            }
            TabEvent::ContentAction { action } => self.handle_content_action(&action),
            TabEvent::PageInfo { title, url } => {
                self.tabs.update_active(title, url);
                self.push_tabs_state();
            }
            #[cfg(feature = "native-renderer")]
            TabEvent::NativeLoaded {
                request_id,
                url,
                result,
            } => self.handle_native_loaded(request_id, url, result),
        }
    }

    fn ensure_chrome_webview(&mut self, control_flow: &mut ControlFlow) {
        if self.chrome_webview.is_some() || self.chrome_factory.is_none() {
            return;
        }
        let now = std::time::Instant::now();
        let deadline = *self
            .chrome_init_deadline
            .get_or_insert(now + std::time::Duration::from_millis(50));
        if now < deadline {
            *control_flow = ControlFlow::WaitUntil(deadline);
            return;
        }
        let Some(factory) = self.chrome_factory.take() else {
            return;
        };
        self.chrome_init_deadline = None;
        match factory(&self.window, &self.webview) {
            Ok(panel) => {
                let size = self.window.inner_size();
                let _ = panel.set_bounds(wry::Rect {
                    position: PhysicalPosition::new(0, 0).into(),
                    size: size.into(),
                });
                let _ = panel.set_visible(false);
                self.tabs.push_state(&panel);
                let _ = panel.evaluate_script(
                    "if(window.__ozvyxRefreshLayout){window.__ozvyxRefreshLayout();}",
                );
                self.chrome_webview = Some(panel);
                self.window.set_window_icon(crate::load_window_icon());
            }
            Err(error) => {
                let _ = std::fs::write(
                    std::env::temp_dir().join("ozvyx-chrome-init.log"),
                    error.to_string(),
                );
            }
        }
    }

    fn push_tabs_state(&self) {
        self.tabs.push_state(&self.webview);
        if let Some(webview) = self.incognito_webview.as_ref() {
            self.tabs.push_state(webview);
        }
        if let Some(chrome) = self.chrome_webview.as_ref() {
            self.tabs.push_state(chrome);
        }
    }

    fn apply_chrome_layout(&mut self, content: ChromeRect, regions: Vec<ChromeRect>) {
        self.last_chrome_layout = Some((content, regions.clone()));
        if self.native_active {
            return;
        }
        let rect = into_wry_rect(content);
        let _ = self.webview.set_bounds(rect);
        if let Some(webview) = self.incognito_webview.as_ref() {
            let _ = webview.set_bounds(rect);
        }
        if let Some(chrome) = self.chrome_webview.as_ref() {
            crate::chrome_layer::set_chrome_region(chrome, &regions);
        }
    }

    fn apply_chrome_settings(
        &mut self,
        show_toolbar: Option<bool>,
        toolbar_position: Option<String>,
        theme: Option<String>,
        search_engine: Option<String>,
        accent: Option<String>,
        animations: Option<bool>,
    ) {
        if show_toolbar.is_none()
            && toolbar_position.is_none()
            && theme.is_none()
            && search_engine.is_none()
            && accent.is_none()
            && animations.is_none()
        {
            return;
        }
        let settings = serde_json::json!({
            "show_toolbar": show_toolbar,
            "toolbar_position": toolbar_position,
            "theme": theme,
            "search_engine": search_engine,
            "accent": accent,
            "animations": animations,
        });
        let js = format!(
            "if(window.__ozvyxSettingsChanged){{window.__ozvyxSettingsChanged({});}}",
            settings
        );
        if let Some(chrome) = self.chrome_webview.as_ref() {
            let _ = chrome.evaluate_script(&js);
        }
    }

    fn handle_content_action(&mut self, action: &str) {
        if action == "focus_address" {
            if let Some(chrome) = self.chrome_webview.as_ref() {
                let _ = chrome.evaluate_script(
                    "if(window.__ozvyxFocusAddress){window.__ozvyxFocusAddress();}",
                );
            }
            return;
        }
        let Some(webview) = self.active_webview() else {
            return;
        };
        match action {
            "back" => {
                let _ = webview.go_back();
            }
            "forward" => {
                let _ = webview.go_forward();
            }
            "reload" => {
                let _ = webview.reload();
            }
            _ => {}
        }
    }

    fn handle_window_action(&mut self, action: &str, control_flow: &mut ControlFlow) {
        match action {
            "minimize" => self.window.set_minimized(true),
            "maximize" => self.window.set_maximized(!self.window.is_maximized()),
            "close" => *control_flow = ControlFlow::Exit,
            "drag" => {
                let _ = self.window.drag_window();
            }
            _ => {}
        }
    }

    #[cfg(feature = "native-renderer")]
    fn handle_native_loaded(
        &mut self,
        request_id: u64,
        url: String,
        result: Result<(String, String), String>,
    ) {
        let is_current = self
            .native_window
            .as_ref()
            .map(|native| native.state.request_id == request_id)
            .unwrap_or(false);
        if !is_current || self.tabs.active_incognito() {
            return;
        }
        if !should_use_native(&url, self.custom_engine.load(Ordering::Relaxed)) {
            self.navigate(url);
            return;
        }
        match result {
            Ok((final_url, html)) => {
                if let Some(native) = self.native_window.as_mut() {
                    native.set_html(&self.window, final_url.clone(), html);
                }
                self.present_native();
                let title = self
                    .native_window
                    .as_ref()
                    .and_then(|native| native.state.page.as_ref().map(|page| page.title.clone()))
                    .unwrap_or_default();
                self.tabs.update_active(title, final_url);
            }
            Err(error) => {
                if let Some(native) = self.native_window.as_mut() {
                    native.set_error(&self.window, error);
                }
                self.present_native();
            }
        }
    }

    fn load_webview_url(&self, url: &str) {
        if !engine::validate_webview_url(url) {
            return;
        }
        let Some(webview) = self.active_webview() else {
            return;
        };
        let Some(navigation) = self.active_navigation() else {
            return;
        };
        navigation.prepare(url);
        let _ = webview.load_url(url);
    }

    fn navigate(&mut self, url: String) {
        self.navigate_with_history(url, true);
    }

    fn navigate_with_history(&mut self, url: String, record_history: bool) {
        let url = url.trim().to_string();
        if url.is_empty() || !engine::is_allowed_navigation_url(&url) {
            return;
        }
        let incognito = self.tabs.active_incognito();
        self.incognito.store(incognito, Ordering::Relaxed);
        if incognito && !self.ensure_incognito_webview() {
            return;
        }
        if !incognito
            && should_use_native(&url, self.custom_engine.load(Ordering::Relaxed))
            && self.native_window.is_some()
        {
            self.load_native(url, record_history);
        } else {
            self.show_webview();
            self.load_webview_url(&url);
        }
    }

    #[cfg(feature = "native-renderer")]
    fn load_native(&mut self, url: String, record_history: bool) {
        let request_id = {
            let Some(native) = self.native_window.as_mut() else {
                self.show_webview();
                self.load_webview_url(&url);
                return;
            };
            if record_history {
                native.state.finish_history(url.clone());
            }
            native.start_loading(&self.window, url.clone())
        };
        self.show_native();
        self.tabs.update_active(String::new(), url.clone());
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let result = native_engine::fetch(&url);
            let _ = proxy.send_event(TabEvent::NativeLoaded {
                request_id,
                url,
                result,
            });
        });
    }

    #[cfg(not(feature = "native-renderer"))]
    fn load_native(&mut self, url: String, _record_history: bool) {
        self.show_webview();
        self.load_webview_url(&url);
    }

    #[cfg(feature = "native-renderer")]
    fn handle_native_action(&mut self, action: NativeAction, control_flow: &mut ControlFlow) {
        match action {
            NativeAction::DragWindow => self.handle_window_action("drag", control_flow),
            NativeAction::MinimizeWindow => self.handle_window_action("minimize", control_flow),
            NativeAction::MaximizeWindow => self.handle_window_action("maximize", control_flow),
            NativeAction::CloseWindow => self.handle_window_action("close", control_flow),
            NativeAction::Navigate(url) => {
                if url.is_empty() {
                    self.present_native();
                } else {
                    self.navigate(url);
                }
            }
            NativeAction::Back => {
                let url = self
                    .native_window
                    .as_mut()
                    .and_then(|native| native.state.back());
                if let Some(url) = url {
                    self.load_native(url, false);
                }
            }
            NativeAction::Forward => {
                let url = self
                    .native_window
                    .as_mut()
                    .and_then(|native| native.state.forward());
                if let Some(url) = url {
                    self.load_native(url, false);
                }
            }
            NativeAction::Reload => {
                let url = self
                    .native_window
                    .as_ref()
                    .map(|native| native.state.url.clone())
                    .unwrap_or_default();
                if !url.is_empty() {
                    self.load_native(url, false);
                }
            }
            NativeAction::NewTab => {
                self.tabs.add_tab(&self.home_url, false);
                self.navigate(self.home_url.clone());
            }
            NativeAction::NewIncognitoTab => {
                self.tabs.add_tab(&self.home_url, true);
                self.navigate(self.home_url.clone());
            }
            NativeAction::SwitchTab(id) => {
                if let Some(url) = self.tabs.set_active(id) {
                    self.navigate(url);
                }
            }
            NativeAction::CloseTab(id) => {
                let url = self.tabs.close(id, &self.home_url);
                if url.is_empty() {
                    self.present_native();
                } else {
                    self.navigate(url);
                }
            }
            NativeAction::CloseActiveTab => {
                let id = self.tabs.active;
                let url = self.tabs.close(id, &self.home_url);
                if url.is_empty() {
                    self.present_native();
                } else {
                    self.navigate(url);
                }
            }
        }
        self.incognito
            .store(self.tabs.active_incognito(), Ordering::Relaxed);
    }

    #[cfg(feature = "native-renderer")]
    fn show_native(&mut self) {
        if self.native_window.is_none() {
            return;
        }
        self.native_active = true;
        let _ = self.webview.set_visible(false);
        if let Some(webview) = self.incognito_webview.as_ref() {
            let _ = webview.set_visible(false);
        }
        if let Some(chrome) = self.chrome_webview.as_ref() {
            let _ = chrome.set_visible(false);
        }
        self.window.set_visible(true);
        self.window.set_focus();
        self.present_native();
    }

    fn show_webview(&mut self) {
        self.native_active = false;
        self.window.set_visible(true);
        let incognito = self.tabs.active_incognito();
        if incognito && self.incognito_webview.is_none() {
            let _ = self.webview.set_visible(false);
            return;
        }
        let _ = self.webview.set_visible(!incognito);
        if let Some(webview) = self.incognito_webview.as_ref() {
            let _ = webview.set_visible(incognito);
        }
        self.set_webview_bounds(self.window.inner_size());
        if let Some((content, regions)) = self.last_chrome_layout.clone() {
            self.apply_chrome_layout(content, regions);
        }
        self.window.set_focus();
        self.push_tabs_state();
    }

    #[cfg(feature = "native-renderer")]
    fn present_native(&mut self) {
        if !self.native_active {
            return;
        }
        let result = {
            let Some(native) = self.native_window.as_mut() else {
                return;
            };
            native.present(&self.window, &self.tabs)
        };
        if result.is_err() {
            self.show_webview();
        }
    }

    #[cfg(not(feature = "native-renderer"))]
    fn present_native(&mut self) {}

    fn set_webview_bounds(&self, size: PhysicalSize<u32>) {
        let scale = self.window.scale_factor();
        let logical_width = (size.width as f64 / scale).max(0.0) as u32;
        let logical_height = (size.height as f64 / scale).max(0.0) as u32;
        let top = 42.min(logical_height);
        let content = ChromeRect {
            x: 0,
            y: top as i32,
            width: logical_width,
            height: logical_height - top,
        };
        let rect = into_wry_rect(content);
        let _ = self.webview.set_bounds(rect);
        if let Some(webview) = self.incognito_webview.as_ref() {
            let _ = webview.set_bounds(rect);
        }
        if let Some(chrome) = self.chrome_webview.as_ref() {
            let _ = chrome.set_bounds(wry::Rect {
                position: PhysicalPosition::new(0, 0).into(),
                size: size.into(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{into_wry_rect, should_use_native};
    use crate::tabs::ChromeRect;

    #[test]
    fn chrome_rect_uses_logical_coordinates() {
        let rect = into_wry_rect(ChromeRect {
            x: 10,
            y: 20,
            width: 1280,
            height: 720,
        });
        assert!(matches!(rect.position, wry::dpi::Position::Logical(_)));
        assert!(matches!(rect.size, wry::dpi::Size::Logical(_)));
    }

    #[test]
    fn custom_mode_uses_native_engine_for_external_pages() {
        assert!(should_use_native("https://example.com/path", true));
        assert!(!should_use_native("https://example.com/path", false));
        assert!(!should_use_native(
            "http://127.0.0.1:18765/start.html",
            true
        ));
    }
}
