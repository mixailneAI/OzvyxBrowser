//! JS-интерфейс браузера, внедряемый в каждую страницу:
//! полоса вкладок сверху и панель навигации снизу.

pub const CHROME_JS: &str = r#"
(function () {
  if (window.__ozvyxChromeLoaded) return;
  window.__ozvyxChromeLoaded = true;

  var HOME = '__HOME_URL__';
  var SETTINGS = '__SETTINGS_URL__';
  var BOOKMARKS = '__BOOKMARKS_URL__';
  var DOWNLOADS = '__DOWNLOADS_URL__';
  var SEARCH_URL = '__SEARCH_URL__';
  var SEARCH_ENGINE = '__SEARCH_ENGINE__';
  var CHROME_UI = '__CHROME_UI__' === 'true';
  var INCOGNITO = '__INCOGNITO__' === 'true';
  var incognitoActive = INCOGNITO;
  var SHOW_STRIP = '__SHOW_STRIP__' === 'true';
  var SHOW_TOOLBAR = '__SHOW_TOOLBAR__' === 'true';
  var toolbarEnabled = SHOW_TOOLBAR;
  var TOOLBAR_POSITION = '__TOOLBAR_POSITION__';
  var currentToolbarPosition = TOOLBAR_POSITION;
  var LIGHT = '__THEME__' === 'light';
  var ANIM = '__ANIMATIONS__' === 'true';
  var ACCENT = '__ACCENT__';
  var API = location.origin === 'http://localhost:18765' ? location.origin : 'http://127.0.0.1:18765';
  var CONTENT_URL = HOME;
  var activeTabId = 0;
  var tabIds = [];
  var lastTabsData = null;
  var lastTabsSignature = '';
  var knownTabIds = {};

  function post(msg) {
    try {
      if (!CHROME_UI && msg.type !== 'chrome_settings') msg.incognito = INCOGNITO;
      if (window.ipc && window.ipc.postMessage) window.ipc.postMessage(JSON.stringify(msg));
    } catch (e) {}
  }

  var chromeHost = document.createElement('div');
  chromeHost.id = 'ozvyx-chrome-host';
  chromeHost.style.cssText = 'all:initial !important;display:block !important;position:fixed !important;inset:0 !important;pointer-events:none !important;z-index:10000 !important;';
  var chromeRoot = chromeHost.attachShadow ?
    chromeHost.attachShadow({ mode: 'open' }) : chromeHost;

  function mountChrome() {
    var host = document.body || document.documentElement;
    if (!host) return null;
    if (!chromeHost.parentNode) host.appendChild(chromeHost);
    return chromeRoot;
  }

  function pageUrl() {
    if (CHROME_UI) return CONTENT_URL;
    var root = document.documentElement;
    var original = root && root.getAttribute('data-ozvyx-original-url');
    if (original) return original;
    var meta = document.querySelector('meta[name="ozvyx-original-url"]');
    return (meta && meta.content) || location.href;
  }

  function isInternalPage(url) {
    return url.indexOf(API + '/') === 0;
  }

  function contentAction(action) {
    if (CHROME_UI) {
      post({ type: 'content_action', action: action });
      return;
    }
    if (action === 'back') history.back();
    else if (action === 'forward') history.forward();
    else if (action === 'reload') location.reload();
  }

  function navigateTo(url) {
    if (typeof url !== 'string' || !url) return;
    var internal = url.indexOf(API + '/') === 0;
    if (!internal && !/^https?:\/\//i.test(url)) return;
    if (CHROME_UI) {
      post({ type: 'navigate', url: url });
    } else if (location.href.indexOf(API + '/') === 0 &&
               /^https?:\/\//i.test(url) && url.indexOf(API + '/') !== 0) {
      post({ type: 'navigate', url: url });
    } else if (location.href.indexOf(API + '/') !== 0 && url.indexOf(API + '/') === 0) {
      return;
    } else {
      location.href = url;
    }
  }
  window.__ozvyxNavigate = navigateTo;

  document.addEventListener('click', function (e) {
    var target = e.target;
    if (target && target.closest && target.closest('button, input, select, textarea, [role="button"]')) return;
    var link = target && target.closest ? target.closest('a') : null;
    if (!link || !link.href || link.hasAttribute('download') ||
        (link.target && link.target !== '_self') || e.defaultPrevented ||
        e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
    if (location.href.indexOf(API + '/') !== 0 && link.href.indexOf(API + '/') === 0) {
      e.preventDefault();
      return;
    }
    if (location.href.indexOf(API + '/') === 0 &&
        /^https?:\/\//i.test(link.href) && link.href.indexOf(API + '/') !== 0) {
      e.preventDefault();
      post({ type: 'navigate', url: link.href });
    }
  }, true);

  var strip = document.createElement('div');
  strip.id = 'ozvyx-chrome-strip';
  strip.style.cssText = 'position:fixed;top:0;left:0;right:0;height:42px;display:flex;align-items:flex-end;gap:4px;padding:5px 8px 0;box-sizing:border-box;background:linear-gradient(180deg,#24242d,#17171d);border-bottom:1px solid rgba(255,255,255,0.08);box-shadow:0 5px 20px rgba(0,0,0,0.22);backdrop-filter:blur(14px);-webkit-backdrop-filter:blur(14px);--ozvyx-z-strip:1000;--ozvyx-z-top:1001;z-index:var(--ozvyx-z-strip);font:13px sans-serif;';
  strip.setAttribute('role', 'toolbar');
  strip.setAttribute('aria-label', 'Вкладки браузера');
  var tabsBox = document.createElement('div');
  tabsBox.id = 'ozvyx-tabs-box';
  tabsBox.style.cssText = 'display:flex;align-items:flex-end;gap:4px;flex:1 1 auto;max-width:none;min-width:0;overflow-x:auto;overflow-y:hidden;scrollbar-width:none;-ms-overflow-style:none;';
  var newTabBtn = document.createElement('button');
  newTabBtn.textContent = '+';
  newTabBtn.title = 'Новая вкладка (Ctrl+T)';
  newTabBtn.setAttribute('aria-label', 'Новая вкладка');
  newTabBtn.style.cssText = 'flex:0 0 auto;width:32px;height:32px;margin-left:4px;border:none;background:transparent;color:#b8b8c0;font-size:20px;cursor:pointer;border-radius:8px;transition:background .15s,color .15s,transform .15s;';
  newTabBtn.addEventListener('mouseenter', function () { newTabBtn.style.background = PAL.iconHover; newTabBtn.style.color = PAL.inputFg; });
  newTabBtn.addEventListener('mouseleave', function () { newTabBtn.style.background = 'transparent'; newTabBtn.style.color = PAL.icon; });
  newTabBtn.addEventListener('click', function () { post({ type: 'tab_action', action: 'new' }); });
  var INCOGNITO_ICON = '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 10h16"/><path d="M7 10V6a2 2 0 0 1 2-2h6a2 2 0 0 1 2 2v4"/><path d="M8 11v2a4 4 0 0 0 8 0v-2"/><path d="M10 14h.01M14 14h.01"/><path d="M10 17c1.3.7 2.7.7 4 0"/></svg>';
  var incognitoBtn = document.createElement('button');
  incognitoBtn.innerHTML = INCOGNITO_ICON;
  incognitoBtn.title = 'Новая инкогнито-вкладка (Ctrl+Shift+N)';
  incognitoBtn.setAttribute('aria-label', 'Новая инкогнито-вкладка');
  incognitoBtn.style.cssText = 'flex:0 0 auto;width:32px;height:32px;margin-left:2px;border:none;background:transparent;color:#8a8a93;cursor:pointer;border-radius:8px;display:flex;align-items:center;justify-content:center;transition:background .15s,color .15s,transform .15s;';
  incognitoBtn.addEventListener('mouseenter', function () { incognitoBtn.style.background = PAL.iconHover; incognitoBtn.style.color = PAL.inputFg; });
  incognitoBtn.addEventListener('mouseleave', function () { incognitoBtn.style.background = 'transparent'; incognitoBtn.style.color = PAL.icon; });
  incognitoBtn.addEventListener('click', function () { post({ type: 'tab_action', action: 'new_incognito' }); });
  strip.appendChild(tabsBox);
  strip.appendChild(newTabBtn);
  strip.appendChild(incognitoBtn);

  var WINDOW_ICONS = {
    minimize: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M5 12h14"/></svg>',
    maximize: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="5" y="5" width="14" height="14" rx="1"/></svg>',
    close: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M6 6l12 12M18 6L6 18"/></svg>',
    bookmarks: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3h12v18l-6-4-6 4z"/></svg>',
    downloads: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3v12m-5-5 5 5 5-5M5 21h14"/></svg>'
  };
  var windowControls = document.createElement('div');
  windowControls.style.cssText = 'display:flex;align-items:center;align-self:stretch;margin-left:4px;flex:0 0 auto;';
  windowControls.setAttribute('role', 'group');
  windowControls.setAttribute('aria-label', 'Команды браузера');
  function makeWindowButton(icon, label, action, isClose, onClick) {
    var b = document.createElement('button');
    b.type = 'button';
    b.innerHTML = icon;
    b.title = label;
    b.setAttribute('aria-label', label);
    b.style.cssText = 'flex:0 0 auto;width:44px;height:32px;border:none;background:transparent;color:#b8b8c0;cursor:pointer;display:flex;align-items:center;justify-content:center;border-radius:0;';
    b.addEventListener('mouseenter', function () {
      b.style.background = isClose ? 'rgba(239,68,68,0.85)' : PAL.iconHover;
      b.style.color = PAL.inputFg;
    });
    b.addEventListener('mouseleave', function () {
      b.style.background = 'transparent';
      b.style.color = PAL.icon;
    });
    b.addEventListener('click', function (e) {
      e.preventDefault();
      e.stopPropagation();
      if (onClick) onClick();
      else post({ type: 'window_action', action: action });
    });
    return b;
  }
  windowControls.appendChild(makeWindowButton(WINDOW_ICONS.downloads, 'Загрузки', 'downloads', false, function () { navigateTo(DOWNLOADS); }));
  windowControls.appendChild(makeWindowButton(WINDOW_ICONS.bookmarks, 'Закладки', 'bookmarks', false, function () { navigateTo(BOOKMARKS); }));
  windowControls.appendChild(makeWindowButton(WINDOW_ICONS.minimize, 'Свернуть', 'minimize', false));
  windowControls.appendChild(makeWindowButton(WINDOW_ICONS.maximize, 'Развернуть', 'maximize', false));
  windowControls.appendChild(makeWindowButton(WINDOW_ICONS.close, 'Закрыть', 'close', true));
  strip.appendChild(windowControls);
  strip.addEventListener('mousedown', function (e) {
    if (e.button !== 0) return;
    var target = e.target;
    if (target && target.closest && target.closest('button, [role="tab"], [role="button"], input, a')) return;
    post({ type: 'window_action', action: 'drag' });
  });

  function keepActiveTabVisible() {
    var active = tabsBox.querySelector('[aria-selected="true"]');
    if (!active) return;
    var box = tabsBox.getBoundingClientRect();
    var tab = active.getBoundingClientRect();
    if (tab.left < box.left) {
      tabsBox.scrollLeft -= box.left - tab.left;
    } else if (tab.right > box.right) {
      tabsBox.scrollLeft += tab.right - box.right;
    }
  }

  function visibleRect(element) {
    if (!element || !element.parentNode || !element.getClientRects().length) return null;
    var style = window.getComputedStyle(element);
    if (style.display === 'none' || style.visibility === 'hidden') return null;
    var rect = element.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return null;
    return {
      x: Math.round(rect.left), y: Math.round(rect.top),
      width: Math.round(rect.width), height: Math.round(rect.height)
    };
  }

  function refreshChromeLayout() {
    if (!CHROME_UI || !strip || !bar || !suggestBox) return;
    var stripRect = visibleRect(strip);
    var barRect = visibleRect(bar);
    var suggestionRect = barRect ? visibleRect(suggestBox) : null;
    var left = 0;
    var top = 0;
    var right = window.innerWidth;
    var bottom = window.innerHeight;
    if (stripRect) top = Math.max(top, stripRect.y + stripRect.height);
    if (barRect) {
      if (currentToolbarPosition === 'top') top = Math.max(top, barRect.y + barRect.height);
      else if (currentToolbarPosition === 'bottom') bottom = Math.min(bottom, barRect.y);
      else if (currentToolbarPosition === 'left') left = Math.max(left, barRect.x + barRect.width);
      else if (currentToolbarPosition === 'right') right = Math.min(right, barRect.x);
    }
    var regions = [];
    if (stripRect) regions.push(stripRect);
    if (barRect) regions.push(barRect);
    if (suggestionRect) regions.push(suggestionRect);
    post({
      type: 'chrome_layout',
      content: {
        x: Math.round(left), y: Math.round(top),
        width: Math.max(0, Math.round(right - left)),
        height: Math.max(0, Math.round(bottom - top))
      },
      regions: regions
    });
  }

  var layoutFrame = 0;
  function scheduleChromeLayout() {
    if (layoutFrame) return;
    layoutFrame = requestAnimationFrame(function () {
      layoutFrame = 0;
      refreshChromeLayout();
    });
  }

  function updateBarVisibility() {
    if (!CHROME_UI) return;
    if (!toolbarEnabled || isInternalPage(pageUrl())) {
      if (bar.parentNode) bar.parentNode.removeChild(bar);
      suggestBox.style.display = 'none';
    } else if (!bar.parentNode) {
      mountBar();
    }
    scheduleChromeLayout();
  }

  function setContentUrl(url) {
    if (url) CONTENT_URL = url;
    if (originalBtn) {
      originalBtn.style.display = /^https?:\/\//i.test(CONTENT_URL) && CONTENT_URL.indexOf(API + '/') !== 0 ? 'flex' : 'none';
    }
    if (input && !input.matches(':focus')) input.value = CONTENT_URL;
    var bookmarkUrlChanged = bookmarkUrl !== CONTENT_URL;
    updateBarVisibility();
    if (bookmarkBtn) {
      if (bookmarkUrlChanged) bookmarkSaved = false;
      updateBookmarkButton();
      if (bookmarkUrlChanged) refreshBookmarkState();
    }
  }

  window.__ozvyxSetContentUrl = setContentUrl;
  window.__ozvyxRefreshLayout = scheduleChromeLayout;
  window.__ozvyxSettingsChanged = function (s) {
    if (!s || typeof s !== 'object') return;
    if (typeof s.search_engine === 'string') {
      SEARCH_ENGINE = s.search_engine === 'google' ? 'google' : 'ozvyx';
    }
    if (!CHROME_UI) {
      post({
        type: 'chrome_settings',
        show_toolbar: typeof s.show_toolbar === 'boolean' ? s.show_toolbar : null,
        toolbar_position: typeof s.toolbar_position === 'string' ? s.toolbar_position : null,
        theme: typeof s.theme === 'string' ? s.theme : null,
        search_engine: typeof s.search_engine === 'string' ? s.search_engine : null,
        accent: typeof s.accent === 'string' ? s.accent : null,
        animations: typeof s.animations === 'boolean' ? s.animations : null,
        incognito: typeof s.incognito === 'boolean' ? s.incognito : null
      });
      return;
    }
    if (typeof s.search_engine === 'string') SEARCH_ENGINE = s.search_engine === 'google' ? 'google' : 'ozvyx';
    if (typeof s.accent === 'string' && /^#[0-9a-f]{6}$/i.test(s.accent)) {
      ACCENT = s.accent;
      applyChromeTheme(LIGHT ? 'light' : 'dark');
    }
    if (typeof s.animations === 'boolean') {
      ANIM = s.animations;
      var oldStyles = chromeRoot.querySelector('#ozvyx-chrome-styles');
      if (oldStyles) oldStyles.parentNode.removeChild(oldStyles);
      ensureStyles();
      strip.style.animation = ANIM ? 'ozvyxStripIn .28s cubic-bezier(.2,.8,.2,1) backwards' : 'none';
      bar.style.animation = ANIM ? 'ozvyxBarIn .3s cubic-bezier(.2,.8,.2,1) backwards' : 'none';
    }
    if (typeof s.theme === 'string') applyChromeTheme(s.theme);
    if (typeof s.show_toolbar === 'boolean') toolbarEnabled = s.show_toolbar;
    if (typeof s.toolbar_position === 'string') applyToolbarPosition(s.toolbar_position);
    updateBarVisibility();
  };

  function applyIncognitoUI(active) {
    incognitoActive = active;
    if (CHROME_UI) {
      chromeHost.style.setProperty('filter', active ? 'grayscale(1)' : 'none', 'important');
      return;
    }
    var internal = location.href.indexOf(API + '/') === 0;
    var root = document.documentElement;
    root.classList.toggle('ozvyx-incognito', active && internal);
    var style = document.getElementById('ozvyx-incognito-style');
    if (active && internal) {
      if (!style) {
        style = document.createElement('style');
        style.id = 'ozvyx-incognito-style';
        style.textContent = 'html.ozvyx-incognito body{filter:grayscale(1);}';
        (document.head || root).appendChild(style);
      }
    } else if (style && style.parentNode) {
      style.parentNode.removeChild(style);
    }
  }

  window.__ozvyxSetTabs = function (data) {
    var signature = JSON.stringify(data) + '|' + (LIGHT ? 'light' : 'dark');
    if (signature === lastTabsSignature) return;
    lastTabsData = data;
    var nextKnownTabIds = {};
    tabsBox.innerHTML = '';
    activeTabId = data.active || 0;
    tabIds = (data.tabs || []).map(function (t) { return t.id; });
    var activeIncognito = false;
    (data.tabs || []).forEach(function (t, index) {
      var isActive = t.id === data.active;
      var isNewTab = !knownTabIds[t.id];
      nextKnownTabIds[t.id] = true;
      if (isActive) activeIncognito = !!t.incognito;
      var activeBg = LIGHT ? '#ffffff' : '#34343e';
      var inactiveBg = LIGHT ? '#dedee7' : '#26262c';
      var activeHover = LIGHT ? '#f0f0f5' : '#3d3d49';
      var inactiveHover = LIGHT ? '#e9e9f0' : '#303038';
      var tabBorder = LIGHT ? 'rgba(0,0,0,0.10)' : '#34343c';
      var activeFg = LIGHT ? '#1c1c22' : '#fff';
      var inactiveFg = LIGHT ? '#5a5a64' : '#b8b8c0';
      var mutedFg = LIGHT ? '#6a6a72' : '#8a8a93';
      var d = document.createElement('div');
      d.className = 'ozvyx-tab';
      d.style.cssText = 'display:flex;align-items:center;gap:6px;max-width:220px;min-width:100px;height:32px;padding:0 6px 0 10px;box-sizing:border-box;background:' + (isActive ? activeBg : inactiveBg) + ';border:1px solid ' + tabBorder + ';border-bottom:none;border-radius:8px 8px 0 0;cursor:pointer;color:' + (isActive ? activeFg : inactiveFg) + ';';
      d.style.setProperty('--ozvyx-tab-index', Math.min(index, 8));
      if (!isNewTab) d.style.animation = 'none';
      d.setAttribute('role', 'tab');
      d.setAttribute('aria-selected', isActive ? 'true' : 'false');
      d.tabIndex = 0;
      d.addEventListener('mouseenter', function () { d.style.background = isActive ? activeHover : inactiveHover; });
      d.addEventListener('mouseleave', function () { d.style.background = isActive ? activeBg : inactiveBg; });
      var title = document.createElement('div');
      title.style.cssText = 'flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;';
      title.textContent = t.title || 'Новая вкладка';
      title.title = t.url || '';
      var incIcon = null;
      if (t.incognito) {
        incIcon = document.createElement('span');
        incIcon.innerHTML = INCOGNITO_ICON;
        incIcon.title = 'Инкогнито';
        incIcon.style.cssText = 'flex:0 0 auto;display:flex;align-items:center;color:' + mutedFg + ';';
      }
      var close = document.createElement('div');
      close.className = 'ozvyx-tab-close';
      close.textContent = '×';
      close.title = 'Закрыть вкладку';
      close.setAttribute('role', 'button');
      close.setAttribute('aria-label', 'Закрыть вкладку');
      close.tabIndex = 0;
      close.style.cssText = 'flex:0 0 auto;width:18px;height:18px;border-radius:5px;display:flex;align-items:center;justify-content:center;color:' + mutedFg + ';font-size:14px;cursor:pointer;';
      function requestClose(e) {
        e.preventDefault();
        e.stopPropagation();
        post({ type: 'tab_action', action: 'close', id: t.id });
      }
      close.addEventListener('mousedown', requestClose);
      close.addEventListener('keydown', function (e) {
        if (e.key === 'Enter' || e.key === ' ') requestClose(e);
      });
      d.appendChild(title);
      if (incIcon) d.appendChild(incIcon);
      d.appendChild(close);
      d.addEventListener('click', function () {
        if (!isActive) post({ type: 'tab_action', action: 'switch', id: t.id });
      });
      d.addEventListener('mousedown', function (e) {
        if (e.button === 1) requestClose(e);
      });
      d.addEventListener('keydown', function (e) {
        if ((e.key === 'Enter' || e.key === ' ') && !isActive) {
          e.preventDefault();
          post({ type: 'tab_action', action: 'switch', id: t.id });
        }
      });
      tabsBox.appendChild(d);
    });
    knownTabIds = nextKnownTabIds;
    lastTabsSignature = signature;
    applyIncognitoUI(activeIncognito);
    var activeTab = null;
    (data.tabs || []).forEach(function (t) {
      if (t.id === data.active) activeTab = t;
    });
    if (activeTab && activeTab.url && activeTab.url !== CONTENT_URL) setContentUrl(activeTab.url);
    else scheduleChromeLayout();
    keepActiveTabVisible();
  };

  function mountStrip() {
    if (!SHOW_STRIP) return;
    var root = mountChrome();
    if (!root) { setTimeout(mountStrip, 50); return; }
    ensureStyles();
    if (!strip.parentNode) root.appendChild(strip);
    applyChromeTheme(LIGHT ? 'light' : 'dark');
    post({ type: 'tabs_init' });
    scheduleChromeLayout();
  }

  function paletteForTheme(light) {
    return light ? {
      barBg: '#ffffff', barBorder: 'rgba(0,0,0,0.08)', suggestBg: '#ffffff',
      icon: '#3a3a42', iconHover: 'rgba(0,0,0,0.06)',
      inputBg: 'rgba(0,0,0,0.04)', inputBorder: 'rgba(0,0,0,0.12)', inputFg: '#1c1c22'
    } : {
      barBg: '#1e1e22', barBorder: 'rgba(255,255,255,0.09)', suggestBg: '#202027',
      icon: '#d4d4d8', iconHover: 'rgba(255,255,255,0.08)',
      inputBg: 'rgba(255,255,255,0.06)', inputBorder: 'rgba(255,255,255,0.1)', inputFg: '#fff'
    };
  }
  var PAL = paletteForTheme(LIGHT);

  function applyChromeTheme(theme) {
    LIGHT = theme === 'light';
    PAL = paletteForTheme(LIGHT);
    strip.style.background = LIGHT
      ? 'linear-gradient(180deg,#f4f4f8,#e9e9f0)'
      : 'linear-gradient(180deg,#24242d,#17171d)';
    strip.style.borderBottom = '1px solid ' +
      (LIGHT ? 'rgba(0,0,0,0.08)' : 'rgba(255,255,255,0.08)');
    strip.style.boxShadow = LIGHT
      ? '0 5px 20px rgba(0,0,0,0.10)'
      : '0 5px 20px rgba(0,0,0,0.22)';
    newTabBtn.style.color = PAL.icon;
    incognitoBtn.style.color = LIGHT ? '#6a6a72' : '#8a8a93';
    windowControls.querySelectorAll('button').forEach(function (b) {
      b.style.color = PAL.icon;
    });
    if (bar) {
      bar.style.background = PAL.barBg;
      bar.style.borderColor = PAL.barBorder;
      bar.querySelectorAll('button').forEach(function (b) {
        if (b.getAttribute('data-oz-accent') !== 'true') b.style.color = PAL.icon;
      });
      bar.querySelectorAll('button[data-oz-accent="true"]').forEach(function (b) {
        b.style.background = ACCENT;
      });
    }
    if (input) {
      input.style.background = PAL.inputBg;
      input.style.color = PAL.inputFg;
      input.style.borderColor = input.matches(':focus') ? ACCENT : PAL.inputBorder;
    }
    if (suggestBox) {
      suggestBox.style.background = PAL.suggestBg;
      suggestBox.style.borderColor = PAL.barBorder;
      suggestBox.querySelectorAll('div').forEach(function (d) {
        d.style.color = PAL.inputFg;
      });
    }
    if (lastTabsData && window.__ozvyxSetTabs) window.__ozvyxSetTabs(lastTabsData);
  }

  var ICONS = {
    back: '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M15 18l-6-6 6-6"/></svg>',
    forward: '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 18l6-6-6-6"/></svg>',
    reload: '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12a9 9 0 1 1-2.64-6.36"/><path d="M21 3v6h-6"/></svg>',
    home: '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 10.5L12 3l9 7.5"/><path d="M5 9.5V21h14V9.5"/></svg>',
    go: '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h14"/><path d="M13 6l6 6-6 6"/></svg>',
    settings: '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a2 2 0 1 1-2.83 2.83V9a1.65 1.65 0 0 0-1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/></svg>'
  };

  ICONS.external = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 3h7v7"/><path d="M10 14 21 3"/><path d="M21 14v5a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5"/></svg>';

  ICONS.bookmark = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3h12v18l-6-4-6 4z"/></svg>';
  ICONS.bookmarkActive = '<svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3h12v18l-6-4-6 4z"/></svg>';

  var bar = document.createElement('div');
  bar.id = 'ozvyx-chrome-bar';
  bar.style.cssText = 'position:fixed;bottom:8px;left:8px;right:8px;height:54px;' +
    'display:flex;gap:8px;align-items:center;padding:8px;box-sizing:border-box;' +
    'background:' + PAL.barBg + ';' +
    'border:1px solid ' + PAL.barBorder + ';border-radius:12px;' +
    'box-shadow:0 12px 32px rgba(0,0,0,0.35);--ozvyx-z-top:1001;z-index:var(--ozvyx-z-top);font:14px sans-serif;';
  bar.setAttribute('role', 'toolbar');
  bar.setAttribute('aria-label', 'Панель навигации');

  if (ANIM) {
    bar.style.animation = 'ozvyxBarIn .3s cubic-bezier(.2,.8,.2,1) backwards';
  }

  function ensureStyles() {
    if (chromeRoot.querySelector('#ozvyx-chrome-styles')) return;
    var styleSheet = document.createElement('style');
    styleSheet.id = 'ozvyx-chrome-styles';
    var motionReset = '#ozvyx-chrome-strip,#ozvyx-chrome-bar,#ozvyx-chrome-suggestions,#ozvyx-tabs-box,.ozvyx-tab,.ozvyx-tab-close,#ozvyx-chrome-strip button,#ozvyx-chrome-bar button,#ozvyx-chrome-bar input,#ozvyx-chrome-suggestions div{animation:none!important;transition:none!important;}';
    styleSheet.textContent =
      '@keyframes ozvyxStripIn{from{opacity:0;transform:translateY(-8px);}to{opacity:1;transform:translateY(0);}}' +
      '@keyframes ozvyxBarIn{from{opacity:0;transform:translateY(8px);}to{opacity:1;transform:translateY(0);}}' +
      '@keyframes ozvyxTabIn{from{opacity:0;transform:translateY(5px);}to{opacity:1;transform:translateY(0);}}' +
      '@keyframes ozvyxDropIn{from{opacity:0;transform:translateY(5px) scale(.98);}to{opacity:1;transform:translateY(0) scale(1);}}' +
      '#ozvyx-chrome-strip{animation:ozvyxStripIn .28s cubic-bezier(.2,.8,.2,1) backwards;will-change:transform,opacity;}' +
      '#ozvyx-chrome-bar{animation:ozvyxBarIn .3s cubic-bezier(.2,.8,.2,1) backwards;will-change:transform,opacity;}' +
      '#ozvyx-tabs-box{scroll-behavior:smooth;}' +
      '#ozvyx-tabs-box::-webkit-scrollbar{display:none;}' +
      '.ozvyx-tab{transition:background .18s ease,color .18s ease,transform .18s cubic-bezier(.2,.8,.2,1),opacity .18s ease;animation:ozvyxTabIn .22s ease backwards;animation-delay:calc(var(--ozvyx-tab-index,0) * 25ms);will-change:transform;}' +
      '.ozvyx-tab:hover{transform:translateY(-1px);}' +
      '.ozvyx-tab-close{transition:background .15s,color .15s,transform .15s;}' +
      '.ozvyx-tab-close:hover{transform:scale(1.12);}' +
      '#ozvyx-chrome-strip button,#ozvyx-chrome-bar button{transition:background .18s ease,color .18s ease,transform .18s cubic-bezier(.2,.8,.2,1);}' +
      '#ozvyx-chrome-strip button:hover,#ozvyx-chrome-bar button:hover{transform:translateY(-1px);}' +
      '#ozvyx-chrome-bar input{transition:border-color .15s,box-shadow .15s;}' +
      '#ozvyx-chrome-suggestions{animation:ozvyxDropIn .18s ease backwards;}' +
      '#ozvyx-chrome-suggestions div{transition:background .15s,transform .15s;}' +
      '#ozvyx-chrome-suggestions div:hover{transform:translateX(2px);}' +
      (ANIM ? '' : motionReset) +
      '@media (prefers-reduced-motion: reduce){' + motionReset + '}';
    chromeRoot.appendChild(styleSheet);
  }

  function mkBtn(icon, onClick, title, accent) {
    var b = document.createElement('button');
    b.innerHTML = icon;
    b.title = title || '';
    if (title) b.setAttribute('aria-label', title);
    var base = accent ? ACCENT : 'transparent';
    b.setAttribute('data-oz-accent', accent ? 'true' : 'false');
    b.style.cssText = 'display:flex;align-items:center;justify-content:center;flex:0 0 auto;' +
      'width:36px;height:36px;border:none;border-radius:10px;cursor:pointer;' +
      'background:' + base + ';color:' + (accent ? '#fff' : PAL.icon) + ';' +
      (ANIM ? 'transition:background .15s,color .15s,transform .15s;' : '');
    b.addEventListener('mouseenter', function () {
      b.style.background = accent ? ACCENT : PAL.iconHover;
      b.style.filter = accent ? 'brightness(1.12)' : '';
    });
    b.addEventListener('mouseleave', function () {
      b.style.background = accent ? ACCENT : 'transparent';
      b.style.filter = '';
    });
    b.addEventListener('click', onClick);
    return b;
  }

  var backBtn = mkBtn(ICONS.back, function () { contentAction('back'); }, 'Назад', false);
  var forwardBtn = mkBtn(ICONS.forward, function () { contentAction('forward'); }, 'Вперёд', false);
  var reloadBtn = mkBtn(ICONS.reload, function () { contentAction('reload'); }, 'Обновить', false);
  var homeBtn = mkBtn(ICONS.home, function () { navigateTo(HOME); }, 'Домой', false);
  var originalBtn = mkBtn(ICONS.external, function () {
    var url = pageUrl();
    if (/^https?:\/\//i.test(url) && url.indexOf(API + '/') !== 0) navigateTo(url);
  }, 'Открыть оригинал сайта', false);
  if (!/^https?:\/\//i.test(pageUrl()) || pageUrl().indexOf(API + '/') === 0) {
    originalBtn.style.display = 'none';
  }
  var settingsBtn = mkBtn(ICONS.settings, function () { navigateTo(SETTINGS); }, 'Настройки', false);
  var windowSettingsBtn = mkBtn(ICONS.settings, function () { navigateTo(SETTINGS); }, 'Настройки', false);
  windowSettingsBtn.style.cssText += ';flex:0 0 auto;width:44px;height:32px;border-radius:0;margin-left:0;';
  windowControls.insertBefore(windowSettingsBtn, windowControls.firstChild);

  var bookmarkBtn = mkBtn(ICONS.bookmark, toggleBookmark, 'Добавить в закладки', false);
  var bookmarkSaved = false;
  var bookmarkUrl = '';
  function updateBookmarkButton() {
    if (!bookmarkBtn) return;
    var url = pageUrl();
    var eligible = !incognitoActive && /^https?:\/\//i.test(url) && url.indexOf(API + '/') !== 0;
    bookmarkBtn.style.display = eligible ? 'flex' : 'none';
    bookmarkUrl = eligible ? url : '';
    bookmarkBtn.innerHTML = bookmarkSaved ? ICONS.bookmarkActive : ICONS.bookmark;
    var title = bookmarkSaved ? 'Удалить из закладок' : 'Добавить в закладки';
    bookmarkBtn.title = title;
    bookmarkBtn.setAttribute('aria-label', title);
  }
  function refreshBookmarkState() {
    if (!CHROME_UI || !bookmarkUrl || incognitoActive) return;
    var requestedUrl = bookmarkUrl;
    fetch(API + '/api/bookmarks').then(function (r) { return r.json(); }).then(function (items) {
      if (!Array.isArray(items) || requestedUrl !== bookmarkUrl) return;
      bookmarkSaved = items.some(function (b) { return b && b.url === requestedUrl; });
      updateBookmarkButton();
    }).catch(function () {});
  }
  function toggleBookmark() {
    if (!bookmarkUrl || incognitoActive) return;
    var action = bookmarkSaved ? 'remove' : 'add';
    post({ type: 'bookmark_action', action: action, url: bookmarkUrl, title: document.title || bookmarkUrl });
    bookmarkSaved = !bookmarkSaved;
    updateBookmarkButton();
    setTimeout(refreshBookmarkState, 100);
  }

  var input = document.createElement('input');
  input.type = 'text';
  input.value = pageUrl();
  input.placeholder = 'Поиск или адрес';
  input.setAttribute('aria-label', 'Поиск или адрес сайта');
  input.title = 'Ctrl+L — адресная строка';
  input.style.cssText = 'flex:1;min-width:50px;height:36px;box-sizing:border-box;' +
    'background:' + PAL.inputBg + ';color:' + PAL.inputFg + ';border:1px solid ' + PAL.inputBorder + ';' +
    'border-radius:10px;padding:0 12px;font-size:14px;outline:none;' +
    (ANIM ? 'transition:border-color .15s,box-shadow .15s;' : '');
  input.addEventListener('focus', function () {
    clearTimeout(suggestHideTimer);
    input.style.borderColor = ACCENT;
  });
  input.addEventListener('blur', function () { input.style.borderColor = PAL.inputBorder; });

  var suggestBox = document.createElement('div');
  suggestBox.id = 'ozvyx-chrome-suggestions';
  suggestBox.style.cssText = 'position:absolute;bottom:calc(100% + 6px);top:auto;left:8px;right:8px;display:none;background:' + PAL.suggestBg + ';border:1px solid ' + PAL.barBorder + ';border-radius:12px;overflow-y:auto;max-height:280px;box-shadow:0 12px 32px rgba(0,0,0,0.35);z-index:var(--ozvyx-z-top);';
  var suggestTimer = null;
  var suggestHideTimer = null;
  var suggestGeneration = 0;

  function openSuggestion(item) {
    if (!item) return;
    suggestBox.style.display = 'none';
    scheduleChromeLayout();
    if (item.type === 'query') {
      if (SEARCH_ENGINE === 'google') {
        navigateTo('https://www.google.com/search?q=' + encodeURIComponent(item.title));
      } else {
        navigateTo(SEARCH_URL + '?q=' + encodeURIComponent(item.title));
      }
    } else if (item.url && item.url.indexOf('ozvyx://article/') === 0) {
      navigateTo(API + '/article.html?id=' + encodeURIComponent(item.url.substring('ozvyx://article/'.length)));
    } else if (item.url) {
      navigateTo(item.url);
    }
  }

  input.addEventListener('input', function () {
    var q = input.value.trim();
    clearTimeout(suggestTimer);
    clearTimeout(suggestHideTimer);
    var generation = ++suggestGeneration;
    if (q.length < 2) { suggestBox.style.display = 'none'; scheduleChromeLayout(); return; }
    suggestTimer = setTimeout(function () {
      fetch(API + '/api/suggest?q=' + encodeURIComponent(q)).then(function (r) { return r.json(); }).then(function (items) {
        if (generation !== suggestGeneration || q !== input.value.trim()) return;
        if (!Array.isArray(items)) return;
        suggestBox.innerHTML = '';
        if (!items.length) { suggestBox.style.display = 'none'; scheduleChromeLayout(); return; }
        items.forEach(function (item) {
          if (!item || !item.title) return;
          var div = document.createElement('div');
          div.style.cssText = 'padding:8px 12px;cursor:pointer;color:' + PAL.inputFg + ';font-size:13px;';
          div.textContent = item.type === 'query' ? item.title : (item.title + ' — ' + item.url);
          div.addEventListener('mouseover', function () { div.style.background = PAL.iconHover; });
          div.addEventListener('mouseout', function () { div.style.background = 'transparent'; });
          div.addEventListener('click', function () { openSuggestion(item); });
          suggestBox.appendChild(div);
        });
        suggestBox.style.display = 'block';
        scheduleChromeLayout();
      }).catch(function () {});
    }, 200);
  });
  input.addEventListener('blur', function () {
    suggestGeneration++;
    clearTimeout(suggestHideTimer);
    suggestHideTimer = setTimeout(function () { suggestBox.style.display = 'none'; scheduleChromeLayout(); }, 150);
  });

  function navigate() {
    var q = input.value.trim();
    if (!q) return;
    var isUrl = /^https?:\/\//i.test(q) ||
      /^[^\s\/]+\.[a-z]{2,}([:\/#?]|$)/i.test(q) ||
      /^localhost([:\/#?]|$)/i.test(q);
    if (isUrl) {
      if (!/^[a-z][a-z0-9+.-]*:\/\//i.test(q)) q = 'https://' + q;
      navigateTo(q);
    } else if (SEARCH_ENGINE === 'google') {
      navigateTo('https://www.google.com/search?q=' + encodeURIComponent(q));
    } else {
      navigateTo(SEARCH_URL + '?q=' + encodeURIComponent(q));
    }
  }
  input.addEventListener('keydown', function (e) {
    if (e.key === 'Enter') { e.preventDefault(); navigate(); }
  });

  var goBtn = mkBtn(ICONS.go, navigate, 'Перейти', true);

  bar.appendChild(backBtn);
  bar.appendChild(forwardBtn);
  bar.appendChild(reloadBtn);
  bar.appendChild(homeBtn);
  bar.appendChild(originalBtn);
  bar.appendChild(input);
  bar.appendChild(goBtn);
  bar.appendChild(bookmarkBtn);
  bar.appendChild(settingsBtn);
  bar.appendChild(suggestBox);
  updateBookmarkButton();

  function applyToolbarPosition(position) {
    var p = ['top', 'bottom', 'left', 'right'].indexOf(position) !== -1 ? position : 'bottom';
    currentToolbarPosition = p;
    var side = p === 'left' || p === 'right';

    bar.style.top = 'auto';
    bar.style.bottom = 'auto';
    bar.style.left = 'auto';
    bar.style.right = 'auto';
    bar.style.width = 'auto';
    bar.style.height = '54px';
    bar.style.flexDirection = 'row';

    if (p === 'top') {
      bar.style.top = '46px';
      bar.style.left = '8px';
      bar.style.right = '8px';
    } else if (p === 'bottom') {
      bar.style.bottom = '8px';
      bar.style.left = '8px';
      bar.style.right = '8px';
    } else {
      bar.style.top = '46px';
      bar.style.bottom = '8px';
      if (p === 'left') bar.style.left = '8px';
      else bar.style.right = '8px';
      bar.style.width = '220px';
      bar.style.height = 'auto';
      bar.style.flexDirection = 'column';
    }

    input.style.flex = side ? '0 0 auto' : '1';
    input.style.width = side ? '100%' : 'auto';
    input.style.alignSelf = side ? 'stretch' : 'auto';
    var buttons = bar.querySelectorAll('button');
    for (var i = 0; i < buttons.length; i++) {
      buttons[i].style.alignSelf = side ? 'center' : 'auto';
    }

    suggestBox.style.top = 'auto';
    suggestBox.style.bottom = 'auto';
    suggestBox.style.left = 'auto';
    suggestBox.style.right = 'auto';
    suggestBox.style.width = 'auto';
    suggestBox.style.maxWidth = 'none';
    if (p === 'top' || p === 'bottom') {
      if (p === 'top') suggestBox.style.top = 'calc(100% + 6px)';
      else suggestBox.style.bottom = 'calc(100% + 6px)';
      suggestBox.style.left = '8px';
      suggestBox.style.right = '8px';
    } else {
      suggestBox.style.top = '8px';
      suggestBox.style.width = '280px';
      suggestBox.style.maxWidth = 'calc(100vw - 240px)';
      if (p === 'left') suggestBox.style.left = 'calc(100% + 6px)';
      else suggestBox.style.right = 'calc(100% + 6px)';
    }
    scheduleChromeLayout();
  }
  applyToolbarPosition(TOOLBAR_POSITION);
  window.__ozvyxSetToolbarPosition = function (position) {
    window.__ozvyxSettingsChanged({ toolbar_position: position });
  };

  function refreshToolbarPosition() {
    if (!CHROME_UI) return;
    fetch(API + '/api/settings').then(function (r) { return r.json(); }).then(function (s) {
      window.__ozvyxSettingsChanged(s);
    }).catch(function () {});
  }
  refreshToolbarPosition();

  function mountBar() {
    if (!toolbarEnabled || bar.parentNode) return;
    if (isInternalPage(pageUrl())) return;
    var root = mountChrome();
    if (!root) {
      window.addEventListener('load', mountBar);
      return;
    }
    ensureStyles();
    root.appendChild(bar);
    input.value = pageUrl();
    scheduleChromeLayout();
  }

  function focusAddress() {
    var localInput = null;
    if (!CHROME_UI && location.href.indexOf(API + '/') === 0) {
      localInput = document.getElementById('url') || document.getElementById('q');
    }
    if (localInput) {
      localInput.focus();
      localInput.select();
      return;
    }
    if (!CHROME_UI) {
      post({ type: 'content_action', action: 'focus_address' });
      return;
    }
    window.__ozvyxFocusAddress();
  }

  window.__ozvyxFocusAddress = function () {
    if (!bar.parentNode && toolbarEnabled) mountBar();
    if (bar.parentNode) {
      input.focus();
      input.select();
    }
  };

  document.addEventListener('keydown', function (e) {
    var key = String(e.key || '').toLowerCase();
    var command = e.ctrlKey || e.metaKey;
    if (e.key === 'F6') {
      e.preventDefault();
      focusAddress();
      return;
    }
    if (e.key === 'F5' || (command && key === 'r')) {
      e.preventDefault();
      contentAction('reload');
      return;
    }
    if (command && e.shiftKey && key === 'n') {
      e.preventDefault();
      post({ type: 'tab_action', action: 'new_incognito' });
      return;
    }
    if (command && !e.altKey) {
      if (key === 'tab') {
        e.preventDefault();
        if (tabIds.length < 2) return;
        var current = tabIds.indexOf(activeTabId);
        var next = e.shiftKey
          ? (current <= 0 ? tabIds.length - 1 : current - 1)
          : (current + 1) % tabIds.length;
        post({ type: 'tab_action', action: 'switch', id: tabIds[next] });
      } else if (key === 't') {
        e.preventDefault();
        post({ type: 'tab_action', action: 'new' });
      } else if (key === 'l') {
        e.preventDefault();
        focusAddress();
      } else if (key === 'w' && activeTabId) {
        e.preventDefault();
        post({ type: 'tab_action', action: 'close', id: activeTabId });
      }
      return;
    }
    if (e.altKey && e.key === 'ArrowLeft') {
      e.preventDefault();
      contentAction('back');
    } else if (e.altKey && e.key === 'ArrowRight') {
      e.preventDefault();
      contentAction('forward');
    }
  });

  strip.style.setProperty('pointer-events', 'auto', 'important');
  bar.style.setProperty('pointer-events', 'auto', 'important');

  function mountChromeUi() {
    mountStrip();
    mountBar();
    refreshChromeLayout();
    scheduleChromeLayout();
  }
  [strip, bar, suggestBox].forEach(function (element) {
    element.addEventListener('animationend', scheduleChromeLayout);
    element.addEventListener('animationcancel', scheduleChromeLayout);
    element.addEventListener('transitionend', scheduleChromeLayout);
  });
  window.addEventListener('resize', scheduleChromeLayout);
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', mountChromeUi);
  } else {
    mountChromeUi();
  }

  function indexPage() {
    if (CHROME_UI) return;
    if (isInternalPage(pageUrl())) {
      post({ type: 'page_info', url: pageUrl(), title: document.title || '' });
      return;
    }
    var text = document.body ? document.body.innerText : '';
    if (text.length > 2000) text = text.slice(0, 2000);
    post({
      type: 'page_info',
      url: pageUrl(),
      title: document.title || pageUrl(),
      text: text
    });
  }
  if (document.readyState === 'complete') {
    indexPage();
  } else {
    window.addEventListener('load', indexPage);
  }
})();
"#;
