//! Вкладки браузера: состояние вкладок и отдельный слой панели.
//!
//! Сайт и панель используют отдельные WebView. Вкладки — это состояние:
//! у каждой хранятся id, заголовок и последний URL. Переключение вкладки —
//! это load_url сохранённого URL активной вкладки. Слой панели общается
//! с основным WebView через IPC и присылает новые границы области сайта.

use wry::WebView;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IpcContext {
    Normal,
    Incognito,
    Chrome { private: bool },
    Native,
}

impl IpcContext {
    pub fn is_chrome(self) -> bool {
        matches!(self, Self::Chrome { .. })
    }

    pub fn is_privileged(self) -> bool {
        self.is_chrome() || self == Self::Native
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ChromeRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl ChromeRect {
    pub fn from_json(value: &serde_json::Value) -> Option<Self> {
        let number = |key: &str| value[key].as_i64();
        Some(Self {
            x: number("x")?.clamp(-100_000, 100_000) as i32,
            y: number("y")?.clamp(-100_000, 100_000) as i32,
            width: number("width")?.clamp(0, 100_000) as u32,
            height: number("height")?.clamp(0, 100_000) as u32,
        })
    }
}

pub enum TabEvent {
    /// Страница просит актуальное состояние полосы.
    TabsInit { context: IpcContext, tab_id: u32 },
    /// Действие с полосы: new / switch / close.
    TabAction {
        context: IpcContext,
        tab_id: u32,
        action: String,
        id: u32,
    },
    /// Активная страница сообщила заголовок и URL.
    PageInfo {
        context: IpcContext,
        tab_id: u32,
        source: String,
        title: String,
        url: String,
    },
    /// Страница запросила навигацию через маршрут движка.
    Navigate {
        context: IpcContext,
        tab_id: u32,
        url: String,
    },
    /// Страница запросила действие с окном браузера.
    WindowAction {
        context: IpcContext,
        tab_id: u32,
        action: String,
    },
    /// Слой панели сообщил новые границы сайта и видимых элементов.
    ChromeLayout {
        context: IpcContext,
        tab_id: u32,
        content: ChromeRect,
        regions: Vec<ChromeRect>,
    },
    /// Настройки панели изменились на внутренней странице.
    ChromeSettings {
        context: IpcContext,
        tab_id: u32,
        show_toolbar: Option<bool>,
        toolbar_position: Option<String>,
        theme: Option<String>,
        search_engine: Option<String>,
        accent: Option<String>,
        animations: Option<bool>,
        incognito: Option<bool>,
    },
    /// Панель запросила навигацию в основном WebView.
    ContentAction {
        context: IpcContext,
        tab_id: u32,
        action: String,
    },
    /// Собственный движок завершил загрузку страницы.
    #[cfg(feature = "native-renderer")]
    NativeLoaded {
        tab_id: u32,
        request_id: u64,
        url: String,
        result: Result<(String, String), String>,
    },
}

pub struct Tab {
    pub id: u32,
    pub title: String,
    pub url: String,
    pub incognito: bool,
}

pub struct Tabs {
    pub items: Vec<Tab>,
    pub active: u32,
    pub next_id: u32,
}

impl Tabs {
    pub fn new(home_url: &str, incognito: bool) -> Self {
        Self {
            items: vec![Tab {
                id: 1,
                title: "Новая вкладка".to_string(),
                url: home_url.to_string(),
                incognito,
            }],
            active: 1,
            next_id: 2,
        }
    }

    pub fn active_tab(&self) -> Option<&Tab> {
        self.items.iter().find(|t| t.id == self.active)
    }

    pub fn active_incognito(&self) -> bool {
        self.active_tab().map(|t| t.incognito).unwrap_or(false)
    }

    pub fn toggle_active_incognito(&mut self) -> bool {
        if let Some(tab) = self.active_tab_mut() {
            tab.incognito = !tab.incognito;
            tab.incognito
        } else {
            false
        }
    }

    pub fn add_tab(&mut self, home_url: &str, incognito: bool) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.items.push(Tab {
            id,
            title: "Новая вкладка".to_string(),
            url: home_url.to_string(),
            incognito,
        });
        self.active = id;
        id
    }

    /// Переключает активную вкладку, возвращает URL для загрузки.
    pub fn set_active(&mut self, id: u32) -> Option<String> {
        if self.items.iter().any(|t| t.id == id) {
            self.active = id;
            self.active_tab().map(|t| t.url.clone())
        } else {
            None
        }
    }

    /// Закрывает вкладку. Возвращает URL для загрузки («» — навигация не нужна).
    /// Если вкладок не осталось — автоматически открывает стартовую.
    pub fn close(&mut self, id: u32, home_url: &str) -> String {
        self.items.retain(|t| t.id != id);
        if self.items.is_empty() {
            self.add_tab(home_url, false);
            return home_url.to_string();
        }
        let active_alive = self.items.iter().any(|t| t.id == self.active);
        if !active_alive && let Some(last) = self.items.last() {
            self.active = last.id;
            return last.url.clone();
        }
        String::new()
    }

    pub fn update_active(&mut self, title: String, url: String) {
        if let Some(t) = self.active_tab_mut() {
            if !title.is_empty() {
                t.title = title;
            }
            if !url.is_empty() {
                t.url = url;
            }
        }
    }

    fn active_tab_mut(&mut self) -> Option<&mut Tab> {
        let active = self.active;
        self.items.iter_mut().find(|t| t.id == active)
    }

    pub fn state_json(&self) -> String {
        let items: Vec<serde_json::Value> = self
            .items
            .iter()
            .map(|t| {
                serde_json::json!({
                    "id": t.id,
                    "title": t.title,
                    "url": t.url,
                    "incognito": t.incognito,
                })
            })
            .collect();
        serde_json::json!({
            "tabs": items,
            "active": self.active,
        })
        .to_string()
    }

    pub fn push_state(&self, webview: &WebView) {
        let js = format!(
            "if(window.__ozvyxSetTabs){{window.__ozvyxSetTabs({});}}",
            self.state_json()
        );
        let _ = webview.evaluate_script(&js);
    }
}

#[cfg(test)]
mod tests {
    use super::ChromeRect;

    #[test]
    fn chrome_rect_clamps_untrusted_coordinates() {
        let value = serde_json::json!({
            "x": -999_999_999_999_i64,
            "y": 999_999_999_999_i64,
            "width": -4,
            "height": 100_001,
        });
        let rect = ChromeRect::from_json(&value).unwrap();
        assert_eq!(rect.x, -100_000);
        assert_eq!(rect.y, 100_000);
        assert_eq!(rect.width, 0);
        assert_eq!(rect.height, 100_000);
    }
}
