//! Нативное окно собственного движка.

use fontdue::Font;
use tao::{
    dpi::{PhysicalPosition, PhysicalSize},
    event::{ElementState, KeyEvent, MouseScrollDelta},
    keyboard::{Key, ModifiersState},
    window::Window,
};

use crate::{
    native_engine::{self, Canvas, RenderedPage},
    tabs::Tabs,
};

const TAB_BAR_HEIGHT: i32 = 36;
const NAV_BAR_HEIGHT: i32 = 48;
const CHROME_HEIGHT: i32 = TAB_BAR_HEIGHT + NAV_BAR_HEIGHT;
const TAB_WIDTH: i32 = 180;
const WINDOW_CONTROL_WIDTH: i32 = 44;
const WINDOW_CONTROLS_WIDTH: i32 = WINDOW_CONTROL_WIDTH * 3;

#[derive(Clone, Debug)]
pub enum NativeAction {
    DragWindow,
    MinimizeWindow,
    MaximizeWindow,
    CloseWindow,
    Navigate(String),
    Back,
    Forward,
    Reload,
    NewTab,
    NewIncognitoTab,
    SwitchTab(u32),
    CloseTab(u32),
    CloseActiveTab,
}

#[derive(Default)]
pub struct NativeState {
    pub url: String,
    pub html: String,
    pub page: Option<RenderedPage>,
    pub loading: bool,
    pub error: Option<String>,
    pub scroll: i32,
    pub address: String,
    pub address_focused: bool,
    pub history: Vec<String>,
    pub history_index: usize,
    pub request_id: u64,
}

impl NativeState {
    pub fn start_loading(&mut self, url: String) {
        self.request_id = self.request_id.wrapping_add(1);
        self.url = url.clone();
        self.address = url;
        self.html.clear();
        self.page = None;
        self.loading = true;
        self.error = None;
        self.scroll = 0;
        self.address_focused = false;
    }

    pub fn set_html(&mut self, url: String, html: String) {
        self.url = url.clone();
        self.address = url;
        self.html = html;
        self.page = None;
        self.loading = false;
        self.error = None;
        self.scroll = 0;
    }

    pub fn finish_history(&mut self, url: String) {
        self.history.truncate(self.history_index + 1);
        if self.history.last().map(String::as_str) != Some(url.as_str()) {
            self.history.push(url);
        }
        self.history_index = self.history.len().saturating_sub(1);
    }

    pub fn back(&mut self) -> Option<String> {
        if self.history_index == 0 {
            return None;
        }
        self.history_index -= 1;
        Some(self.history[self.history_index].clone())
    }

    pub fn forward(&mut self) -> Option<String> {
        if self.history_index + 1 >= self.history.len() {
            return None;
        }
        self.history_index += 1;
        Some(self.history[self.history_index].clone())
    }
}

pub struct NativeWindow {
    pub state: NativeState,
    font: Option<Font>,
    cursor: PhysicalPosition<f64>,
    modifiers: ModifiersState,
}

impl NativeWindow {
    pub fn new() -> Self {
        Self {
            state: NativeState::default(),
            font: native_engine::load_font(),
            cursor: PhysicalPosition::new(0.0, 0.0),
            modifiers: ModifiersState::default(),
        }
    }

    pub fn set_cursor(&mut self, position: PhysicalPosition<f64>) {
        self.cursor = position;
    }

    pub fn cursor_position(&self) -> (f64, f64) {
        (self.cursor.x, self.cursor.y)
    }

    pub fn ime_text(&mut self, window: &Window, text: &str) {
        if self.state.address_focused {
            self.state.address.push_str(text);
            window.request_redraw();
        }
    }

    pub fn set_html(&mut self, window: &Window, url: String, html: String) {
        self.state.set_html(url, html);
        window.request_redraw();
    }

    pub fn start_loading(&mut self, window: &Window, url: String) -> u64 {
        self.state.start_loading(url);
        window.request_redraw();
        self.state.request_id
    }

    pub fn set_error(&mut self, window: &Window, message: String) {
        self.state.loading = false;
        self.state.html.clear();
        self.state.page = None;
        self.state.error = Some(message);
        window.request_redraw();
    }

    pub fn render_current(&mut self, width: u32) {
        if self.state.html.is_empty() {
            return;
        }
        if self
            .state
            .page
            .as_ref()
            .map(|page| page.width == width.max(1) && page.url == self.state.url)
            .unwrap_or(false)
        {
            return;
        }
        let html = self.state.html.clone();
        let url = self.state.url.clone();
        let page = native_engine::render_html(&html, &url, width.max(1), self.font.as_ref());
        self.state.page = Some(page);
    }

    pub fn present(&mut self, window: &Window, tabs: &Tabs) -> Result<(), String> {
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            return Ok(());
        }
        self.render_current(size.width);
        let canvas = self.compose(tabs, size);
        crate::native_presenter::present(window, &canvas.pixels, size)
    }

    fn compose(&mut self, tabs: &Tabs, size: PhysicalSize<u32>) -> Canvas {
        let width = size.width as i32;
        let height = size.height as i32;
        let mut canvas = Canvas::new(size.width, size.height, 0x0018_1820);
        canvas.rect(0, 0, width, TAB_BAR_HEIGHT, 0x0024_242d);
        canvas.rect(0, TAB_BAR_HEIGHT, width, NAV_BAR_HEIGHT, 0x0017_171d);

        for (id, rect) in tab_rects(tabs, width) {
            let active = tabs.active == id;
            canvas.rect(
                rect.x,
                rect.y,
                rect.width,
                rect.height,
                if active { 0x0034_343e } else { 0x0026_262c },
            );
            if let Some(tab) = tabs.items.iter().find(|tab| tab.id == id) {
                draw_fitted_text(
                    &mut canvas,
                    self.font.as_ref(),
                    &tab.title,
                    rect.x + 10,
                    rect.y + 8,
                    rect.width - 34,
                    13.0,
                    if active { 0x00ff_ffff } else { 0x00b8_b8c0 },
                );
            }
            canvas.text(
                self.font.as_ref(),
                "x",
                (rect.x + rect.width - 22) as f32,
                (rect.y + 8) as f32,
                13.0,
                0x00b8_b8c0,
            );
        }
        let plus_x = new_tab_x(tabs, width);
        canvas.text(
            self.font.as_ref(),
            "+",
            plus_x as f32,
            7.0,
            20.0,
            0x00b8_b8c0,
        );

        for index in 0..3 {
            let rect = window_control_rect(width, index);
            let label = match index {
                0 => "-",
                1 => "[]",
                _ => "x",
            };
            draw_button(
                &mut canvas,
                self.font.as_ref(),
                label,
                rect.x,
                rect.y,
                rect.width,
            );
        }

        draw_button(&mut canvas, self.font.as_ref(), "<", 12, 44, 32);
        draw_button(&mut canvas, self.font.as_ref(), ">", 48, 44, 32);
        draw_button(&mut canvas, self.font.as_ref(), "R", 84, 44, 32);
        let address = address_rect(width);
        canvas.rect(
            address.x,
            address.y,
            address.width,
            address.height,
            0x0022_2229,
        );
        canvas.rect(
            address.x,
            address.y,
            address.width,
            1,
            if self.state.address_focused {
                0x008b_5cf6
            } else {
                0x0044_444e
            },
        );
        let address_text = if self.state.address_focused {
            self.state.address.clone()
        } else if self.state.url.is_empty() {
            " Adres or search".to_string()
        } else {
            self.state.url.clone()
        };
        draw_fitted_text(
            &mut canvas,
            self.font.as_ref(),
            address_text.trim(),
            address.x + 10,
            address.y + 8,
            address.width - 20,
            14.0,
            0x00e8_e8ee,
        );
        draw_button(&mut canvas, self.font.as_ref(), "Go", width - 48, 44, 40);

        let content_y = CHROME_HEIGHT;
        if self.state.loading {
            canvas.text(
                self.font.as_ref(),
                "Loading...",
                PAGE_MARGIN as f32,
                (content_y + 24) as f32,
                18.0,
                0x00b8_b8c0,
            );
        } else if let Some(error) = self.state.error.as_ref() {
            canvas.text(
                self.font.as_ref(),
                "Could not open page",
                PAGE_MARGIN as f32,
                (content_y + 24) as f32,
                22.0,
                0x00ff_8888,
            );
            canvas.text(
                self.font.as_ref(),
                error,
                PAGE_MARGIN as f32,
                (content_y + 62) as f32,
                14.0,
                0x00b8_b8c0,
            );
        } else if let Some(page) = self.state.page.as_ref() {
            let viewport_height = (height - content_y).max(0) as u32;
            let max_scroll = (page.height.saturating_sub(viewport_height)) as i32;
            self.state.scroll = self.state.scroll.clamp(0, max_scroll);
            let background = page.pixels.first().copied().unwrap_or(0x00ff_ffff);
            for y in content_y..height {
                let source_y = self.state.scroll + (y - content_y);
                for x in 0..width {
                    let pixel = if source_y >= 0
                        && source_y < page.height as i32
                        && x < page.width as i32
                    {
                        let source = source_y as usize * page.width as usize + x as usize;
                        page.pixels.get(source).copied().unwrap_or(background)
                    } else {
                        background
                    };
                    canvas.pixels[y as usize * size.width as usize + x as usize] = pixel;
                }
            }
        }
        canvas
    }

    pub fn click(&mut self, window: &Window, tabs: &Tabs, x: f64, y: f64) -> NativeAction {
        self.cursor = PhysicalPosition::new(x, y);
        let width = window.inner_size().width as i32;
        if y < TAB_BAR_HEIGHT as f64 {
            for index in 0..3 {
                if window_control_rect(width, index).contains(x as i32, y as i32) {
                    return match index {
                        0 => NativeAction::MinimizeWindow,
                        1 => NativeAction::MaximizeWindow,
                        _ => NativeAction::CloseWindow,
                    };
                }
            }
            for (id, rect) in tab_rects(tabs, width) {
                if rect.contains(x as i32, y as i32) {
                    if x as i32 >= rect.x + rect.width - 24 {
                        return NativeAction::CloseTab(id);
                    }
                    return NativeAction::SwitchTab(id);
                }
            }
            let plus_x = new_tab_x(tabs, width);
            if x as i32 >= plus_x && x as i32 <= plus_x + 32 {
                return NativeAction::NewTab;
            }
            return NativeAction::DragWindow;
        }
        if y < CHROME_HEIGHT as f64 {
            if (12..44).contains(&(x as i32)) && (44..76).contains(&(y as i32)) {
                return NativeAction::Back;
            }
            if (48..80).contains(&(x as i32)) && (44..76).contains(&(y as i32)) {
                return NativeAction::Forward;
            }
            if (84..116).contains(&(x as i32)) && (44..76).contains(&(y as i32)) {
                return NativeAction::Reload;
            }
            if x as i32 >= width - 48 && (44..76).contains(&(y as i32)) {
                let url = self.state.address.trim().to_string();
                self.state.address_focused = false;
                return if url.is_empty() {
                    NativeAction::Navigate(String::new())
                } else {
                    NativeAction::Navigate(url)
                };
            }
            let address = address_rect(width);
            if address.contains(x as i32, y as i32) {
                self.state.address_focused = true;
                self.state.address = self.state.url.clone();
                return NativeAction::Navigate(String::new());
            }
            return NativeAction::Navigate(String::new());
        }
        if let Some(page) = self.state.page.as_ref() {
            let page_y = y as i32 + self.state.scroll;
            if let Some(link) = page.links.iter().find(|link| {
                link.x <= x as i32
                    && x as i32 <= link.x + link.width
                    && link.y <= page_y
                    && page_y <= link.y + link.height
            }) {
                return if crate::engine::is_external_http(&link.url) {
                    NativeAction::Navigate(link.url.clone())
                } else {
                    NativeAction::Navigate(String::new())
                };
            }
        }
        NativeAction::Navigate(String::new())
    }

    pub fn key(&mut self, event: &KeyEvent, modifiers: ModifiersState) -> NativeAction {
        self.modifiers = modifiers;
        if event.state != ElementState::Pressed {
            return NativeAction::Navigate(String::new());
        }
        let control = modifiers.contains(ModifiersState::CONTROL);
        let alt = modifiers.contains(ModifiersState::ALT);
        if control && let Key::Character(character) = &event.logical_key {
            if modifiers.contains(ModifiersState::SHIFT) && character.eq_ignore_ascii_case("n") {
                return NativeAction::NewIncognitoTab;
            }
            match character.to_ascii_lowercase().as_str() {
                "l" => {
                    self.state.address_focused = true;
                    self.state.address = self.state.url.clone();
                    return NativeAction::Navigate(String::new());
                }
                "t" => return NativeAction::NewTab,
                "w" => return NativeAction::CloseActiveTab,
                _ => {}
            }
        }
        if alt {
            match &event.logical_key {
                Key::ArrowLeft => return NativeAction::Back,
                Key::ArrowRight => return NativeAction::Forward,
                _ => {}
            }
        }
        if !self.state.address_focused {
            return NativeAction::Navigate(String::new());
        }
        match &event.logical_key {
            Key::Enter => {
                self.state.address_focused = false;
                NativeAction::Navigate(self.state.address.trim().to_string())
            }
            Key::Escape => {
                self.state.address_focused = false;
                self.state.address = self.state.url.clone();
                NativeAction::Navigate(String::new())
            }
            Key::Backspace => {
                self.state.address.pop();
                NativeAction::Navigate(String::new())
            }
            Key::Character(text) => {
                self.state.address.push_str(text);
                NativeAction::Navigate(String::new())
            }
            _ => NativeAction::Navigate(String::new()),
        }
    }

    pub fn scroll(&mut self, window: &Window, delta: MouseScrollDelta) {
        let amount = match delta {
            MouseScrollDelta::LineDelta(_, y) => y * 40.0,
            MouseScrollDelta::PixelDelta(position) => position.y as f32,
            _ => 0.0,
        };
        self.state.scroll = (self.state.scroll as f32 - amount) as i32;
        self.state.scroll = self.state.scroll.max(0);
        window.request_redraw();
    }
}

const PAGE_MARGIN: i32 = 24;

#[derive(Clone, Copy)]
struct Rect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

impl Rect {
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x <= self.x + self.width && y >= self.y && y <= self.y + self.height
    }
}

fn new_tab_x(tabs: &Tabs, window_width: i32) -> i32 {
    let right = (window_width - WINDOW_CONTROLS_WIDTH - 40).max(8);
    (8 + tabs.items.len() as i32 * (TAB_WIDTH + 4)).min(right)
}

fn window_control_rect(window_width: i32, index: i32) -> Rect {
    Rect {
        x: window_width - WINDOW_CONTROLS_WIDTH + index * WINDOW_CONTROL_WIDTH,
        y: 2,
        width: WINDOW_CONTROL_WIDTH,
        height: 32,
    }
}

fn tab_rects(tabs: &Tabs, window_width: i32) -> Vec<(u32, Rect)> {
    let mut result = Vec::new();
    let right = (window_width - WINDOW_CONTROLS_WIDTH - 8).max(0);
    for (index, tab) in tabs.items.iter().enumerate() {
        let x = 8 + index as i32 * (TAB_WIDTH + 4);
        if x + TAB_WIDTH > right {
            break;
        }
        result.push((
            tab.id,
            Rect {
                x,
                y: 4,
                width: TAB_WIDTH,
                height: 32,
            },
        ));
    }
    result
}

fn address_rect(window_width: i32) -> Rect {
    Rect {
        x: 124,
        y: 44,
        width: (window_width - 180).max(80),
        height: 32,
    }
}

fn draw_button(canvas: &mut Canvas, font: Option<&Font>, label: &str, x: i32, y: i32, width: i32) {
    canvas.rect(x, y, width, 32, 0x0022_2229);
    draw_fitted_text(
        canvas,
        font,
        label,
        x + 6,
        y + 8,
        width - 12,
        14.0,
        0x00e8_e8ee,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_fitted_text(
    canvas: &mut Canvas,
    font: Option<&Font>,
    text: &str,
    x: i32,
    y: i32,
    max_width: i32,
    size: f32,
    color: u32,
) {
    if max_width <= 0 {
        return;
    }
    let mut fitted = text.to_string();
    while !fitted.is_empty() && native_engine::text_width(font, &fitted, size) > max_width as f32 {
        fitted.pop();
    }
    canvas.text(font, &fitted, x as f32, y as f32, size, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_moves_back_and_forward() {
        let mut state = NativeState::default();
        state.finish_history("https://example.com/".to_string());
        state.finish_history("https://example.com/next".to_string());
        assert_eq!(state.back().as_deref(), Some("https://example.com/"));
        assert_eq!(state.forward().as_deref(), Some("https://example.com/next"));
    }

    #[test]
    fn address_rect_leaves_room_for_buttons() {
        let rect = address_rect(1280);
        assert!(rect.x > 116);
        assert!(rect.x + rect.width < 1280 - 48);
    }
}
