use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU32, Ordering},
};

use tao::event_loop::EventLoopProxy;

const MAX_IPC_BODY_BYTES: usize = 64 * 1024;

use crate::{
    engine,
    storage::{self, Bookmark},
    tabs::{IpcContext, TabEvent},
};

#[derive(Clone)]
pub struct IpcShared {
    context: IpcContext,
    navigation: Arc<engine::NavigationState>,
    tab_id: Arc<AtomicU32>,
    active_incognito: Arc<AtomicBool>,
    bookmarks: Arc<Mutex<Vec<Bookmark>>>,
    bookmarks_path: String,
    proxy: EventLoopProxy<TabEvent>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SourceKind {
    Internal,
    External,
}

impl IpcShared {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        context: IpcContext,
        navigation: Arc<engine::NavigationState>,
        tab_id: Arc<AtomicU32>,
        active_incognito: Arc<AtomicBool>,
        bookmarks: Arc<Mutex<Vec<Bookmark>>>,
        bookmarks_path: String,
        proxy: EventLoopProxy<TabEvent>,
    ) -> Self {
        Self {
            context,
            navigation,
            tab_id,
            active_incognito,
            bookmarks,
            bookmarks_path,
            proxy,
        }
    }

    pub fn handler(&self) -> impl Fn(wry::http::Request<String>) + 'static {
        let this = self.clone();
        move |request| this.handle(request)
    }

    fn handle(&self, request: wry::http::Request<String>) {
        if request.body().len() > MAX_IPC_BODY_BYTES {
            return;
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(request.body()) else {
            return;
        };
        let source = request.uri().to_string();
        let Some(source_kind) = self.source_kind(&source) else {
            return;
        };
        let message_type = value["type"].as_str().unwrap_or("");
        let external_focus =
            message_type == "content_action" && value["action"].as_str() == Some("focus_address");

        if self.context.is_chrome() && source_kind != SourceKind::Internal {
            return;
        }
        if !self.context_active() {
            return;
        }
        if !self.context.is_chrome()
            && source_kind == SourceKind::External
            && message_type != "page_info"
            && !external_focus
        {
            return;
        }
        if message_type != "page_info" && source_kind != SourceKind::Internal && !external_focus {
            return;
        }

        if message_type == "page_info" {
            let candidate = value["url"].as_str().unwrap_or("");
            if !engine::is_allowed_navigation_url(candidate)
                || !engine::same_origin(&source, candidate)
            {
                return;
            }
        }

        let tab_id = self.tab_id.load(Ordering::Relaxed);
        match message_type {
            "tabs_init" => {
                if !self.context.is_chrome() {
                    return;
                }
                let _ = self.proxy.send_event(TabEvent::TabsInit {
                    context: self.context,
                    tab_id,
                });
            }
            "tab_action" => {
                let action = value["action"].as_str().unwrap_or("").to_string();
                let id = value["id"].as_u64().unwrap_or(0) as u32;
                let _ = self.proxy.send_event(TabEvent::TabAction {
                    context: self.context,
                    tab_id,
                    action,
                    id,
                });
            }
            "navigate" => {
                let url = value["url"].as_str().unwrap_or("").to_string();
                if engine::is_allowed_navigation_url(&url) {
                    let _ = self.proxy.send_event(TabEvent::Navigate {
                        context: self.context,
                        tab_id,
                        url,
                    });
                }
            }
            "window_action" => {
                if !self.context.is_chrome() {
                    return;
                }
                let action = value["action"].as_str().unwrap_or("").to_string();
                let _ = self.proxy.send_event(TabEvent::WindowAction {
                    context: self.context,
                    tab_id,
                    action,
                });
            }
            "page_info" => {
                if self.context.is_chrome() {
                    return;
                }
                let title = value["title"].as_str().unwrap_or("").to_string();
                let url = value["url"].as_str().unwrap_or("").to_string();
                let _ = self.proxy.send_event(TabEvent::PageInfo {
                    context: self.context,
                    tab_id,
                    source,
                    title,
                    url,
                });
            }
            "bookmark_action" => {
                if source_kind != SourceKind::Internal
                    || self.context == IpcContext::Incognito
                    || self.context == IpcContext::Native
                    || self.active_incognito.load(Ordering::Relaxed)
                {
                    return;
                }
                let action = value["action"].as_str().unwrap_or("");
                let url = value["url"].as_str().unwrap_or("").trim().to_string();
                let title = value["title"].as_str().unwrap_or("").trim().to_string();
                let title = if title.is_empty() { url.clone() } else { title };
                if (action != "add" && action != "remove")
                    || !engine::is_external_http(&url)
                    || url.len() > 2_048
                    || title.len() > 4_096
                {
                    return;
                }
                let Ok(mut bookmarks) = self.bookmarks.lock() else {
                    return;
                };
                if action == "add" {
                    if let Some(existing) = bookmarks.iter_mut().find(|b| b.url == url) {
                        existing.title = title;
                    } else {
                        bookmarks.push(Bookmark { url, title });
                    }
                } else {
                    bookmarks.retain(|b| b.url != url);
                }
                storage::save_bookmarks(&bookmarks, &self.bookmarks_path);
            }
            "chrome_layout" => {
                if !self.context.is_chrome() {
                    return;
                }
                if let (Some(content), Some(values)) = (
                    crate::tabs::ChromeRect::from_json(&value["content"]),
                    value["regions"].as_array(),
                ) {
                    let regions = values
                        .iter()
                        .filter_map(crate::tabs::ChromeRect::from_json)
                        .collect();
                    let _ = self.proxy.send_event(TabEvent::ChromeLayout {
                        context: self.context,
                        tab_id,
                        content,
                        regions,
                    });
                }
            }
            "chrome_settings" => {
                let show_toolbar = value["show_toolbar"].as_bool();
                let toolbar_position = value["toolbar_position"].as_str().map(str::to_string);
                let theme = value["theme"].as_str().map(str::to_string);
                let search_engine = value["search_engine"].as_str().map(str::to_string);
                let accent = value["accent"].as_str().map(str::to_string);
                let animations = value["animations"].as_bool();
                let incognito = if self.context.is_chrome() {
                    value["incognito"].as_bool()
                } else {
                    None
                };
                let _ = self.proxy.send_event(TabEvent::ChromeSettings {
                    context: self.context,
                    tab_id,
                    show_toolbar,
                    toolbar_position,
                    theme,
                    search_engine,
                    accent,
                    animations,
                    incognito,
                });
            }
            "content_action" => {
                let action = value["action"].as_str().unwrap_or("").to_string();
                if !action.is_empty() {
                    let _ = self.proxy.send_event(TabEvent::ContentAction {
                        context: self.context,
                        tab_id,
                        action,
                    });
                }
            }
            _ => {}
        }
    }

    fn source_kind(&self, source: &str) -> Option<SourceKind> {
        let current_url = self.navigation.current_url();
        if !current_url.is_empty() && !engine::same_document_url(source, &current_url) {
            return None;
        }
        let local = engine::is_local_api(source);
        let current_internal = self.navigation.is_current_internal();
        match (local, current_internal) {
            (true, true) => Some(SourceKind::Internal),
            (false, false) => Some(SourceKind::External),
            _ => None,
        }
    }

    fn context_active(&self) -> bool {
        context_matches_active(self.context, self.active_incognito.load(Ordering::Relaxed))
    }
}

fn context_matches_active(context: IpcContext, active_private: bool) -> bool {
    match context {
        IpcContext::Normal | IpcContext::Native => !active_private,
        IpcContext::Incognito => active_private,
        IpcContext::Chrome { private } => active_private == private,
    }
}

#[cfg(test)]
mod tests {
    use super::context_matches_active;
    use crate::tabs::IpcContext;

    #[test]
    fn chrome_ipc_requires_the_same_private_context() {
        assert!(context_matches_active(
            IpcContext::Chrome { private: false },
            false
        ));
        assert!(!context_matches_active(
            IpcContext::Chrome { private: false },
            true
        ));
        assert!(context_matches_active(
            IpcContext::Chrome { private: true },
            true
        ));
        assert!(!context_matches_active(
            IpcContext::Chrome { private: true },
            false
        ));
    }

    #[test]
    fn content_contexts_cannot_cross_private_boundary() {
        assert!(context_matches_active(IpcContext::Normal, false));
        assert!(!context_matches_active(IpcContext::Normal, true));
        assert!(context_matches_active(IpcContext::Incognito, true));
        assert!(!context_matches_active(IpcContext::Incognito, false));
        assert!(context_matches_active(IpcContext::Native, false));
        assert!(!context_matches_active(IpcContext::Native, true));
    }
}
