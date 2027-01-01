//! Perch — a macOS menu-bar browser with one native window, a trusted local
//! toolbar and independent top-level webviews for tabs. No iframes.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{
    image::Image,
    menu::{Menu, MenuItem, Submenu, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, Runtime, WebviewUrl, Webview, Window, WindowEvent, LogicalPosition, LogicalSize, Url,
    webview::{WebviewBuilder, NewWindowResponse}, window::WindowBuilder,
};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

const WINDOW_LABEL: &str = "main";
const CHROME_LABEL: &str = "chrome";
const CHROME_HEIGHT: f64 = 82.0;
const MAX_TABS: usize = 20;
const TRAY_ID: &str = "perch-tray";

/// Initial size only. The popover is grown to fill the screen work area before it
/// is ever shown, so these values are never actually painted.
const WINDOW_WIDTH: f64 = 420.0;
const WINDOW_HEIGHT: f64 = 560.0;

/// User agent sent by the webview.
///
/// WKWebView's stock user agent stops after the `AppleWebKit/605.1.15 (KHTML, like
/// Gecko)` token — it carries no `Version/` and no `Safari/`. Google, and plenty of
/// other sites, read that as an unidentifiable old browser and serve a stripped-down
/// legacy page. Spelling out the full Safari form is what makes them serve the
/// current one.
///
/// The version deliberately tracks the Safari that ships with this machine's macOS
/// (15.6 -> Safari 18.6), because WKWebView *is* that same WebKit: claiming a newer
/// Safari would invite sites to send engine features this build cannot actually run.
/// `10_15_7` and `Intel` are not mistakes — real Safari has frozen both for years and
/// reports them even on Apple Silicon.
const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) \
AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.6 Safari/605.1.15";

/// Clicking the tray icon moves focus to the menu bar, so the popover has already
/// hidden itself (via `Focused(false)`) by the time the tray click handler runs.
/// A show request arriving this soon after that auto-hide is treated as the tail of
/// the same click and ignored — otherwise the popover could never be dismissed by
/// clicking the tray icon, it would just flicker and reopen.
const REOPEN_GUARD: Duration = Duration::from_millis(250);

/// ⌘1-9 destinations. Defined once here and injected into the init script, which
/// also exposes them to the launcher page as `window.__SLOTS` so the visible row and
/// the hotkeys can never drift apart. Trailing slots may be omitted; up to 9 are used.
const SLOTS: &[(&str, &str)] = &[
    ("Google", "https://www.google.com"),
    ("Gmail", "https://mail.google.com"),
    ("GitHub", "https://github.com"),
    ("Claude", "https://claude.ai"),
    ("Hacker News", "https://news.ycombinator.com"),
    ("Linear", "https://linear.app"),
    ("Vercel", "https://vercel.com/dashboard"),
    ("Supabase", "https://supabase.com/dashboard"),
    ("Calendar", "https://calendar.google.com"),
];

/// The global summon hotkey. Change this pair to rebind it — `Modifiers::SUPER` is
/// Cmd on macOS. Key codes are physical: `Code::KeyB` is the B key.
fn summon_shortcut() -> Shortcut {
    Shortcut::new(Some(Modifiers::SUPER | Modifiers::SHIFT), Code::KeyB)
}

#[derive(Default)]
struct Popover {
    /// When the popover last hid itself because it lost focus.
    last_auto_hide: Mutex<Option<Instant>>,
    // Avoid resizing every child on an unchanged summon or duplicate resize event.
    last_layout: Mutex<Option<(f64, f64, f64, Option<String>, Option<String>, u8)>>,
    timings: Mutex<Timings>,
}

/// Absolute URL of the launcher page.
///
/// Resolve the local launcher origin for native navigation and capability checks.
fn launcher_url<R: Runtime>(app: &AppHandle<R>) -> String {
    if cfg!(debug_assertions) {
        if let Some(dev_url) = app.config().build.dev_url.as_ref() {
            return dev_url.to_string();
        }
    }

    if cfg!(windows) {
        "http://tauri.localhost".to_string()
    } else {
        "tauri://localhost".to_string()
    }
}

/// Script injected into every top-level navigation, including remote pages.
///
/// Existing bookmark and history shortcuts stay within each content tab.
/// This script has no privileged IPC dependency.
fn init_script(home: &str) -> String {
    let home = serde_json::to_string(home).unwrap_or_else(|_| "\"\"".to_string());
    let slots = serde_json::to_string(
        &SLOTS
            .iter()
            .take(9)
            .map(|(name, url)| serde_json::json!({ "name": name, "url": url }))
            .collect::<Vec<_>>(),
    )
    .unwrap_or_else(|_| "[]".to_string());

    format!(
        r#"(function () {{
  if (window.__PERCH__) return;
  window.__PERCH__ = true;
  window.__HOME = {home};

  // ⌘1–9 retain their original bookmark behavior within the active tab.
  window.__SLOTS = {slots};

  // Capture phase (third arg `true`) plus preventDefault on every match. A
  // bubble-phase listener is eaten by any site that calls stopPropagation on
  // keydown — which is exactly the kind of page these keys need to work on.
  window.addEventListener("keydown", function (e) {{
    if (!e.isTrusted || !e.metaKey || e.ctrlKey || e.altKey) return;

    var key = e.key;
    var letter = key.length === 1 ? key.toLowerCase() : key;

    // ⌘R — ordinary reload. ⌘⇧R is deliberately left alone: injected JS has no
    // cache-bypassing hard reload, so binding it would silently lie.
    if (letter === "r" && !e.shiftKey) {{
      e.preventDefault();
      e.stopPropagation();
      location.reload();
      return;
    }}

    if (key === "[" && !e.shiftKey) {{
      e.preventDefault();
      e.stopPropagation();
      history.back();
      return;
    }}

    if (key === "]" && !e.shiftKey) {{
      e.preventDefault();
      e.stopPropagation();
      history.forward();
      return;
    }}

    // ⌘1-9 — quick switch. An empty or missing slot falls through untouched so the
    // page keeps whatever it binds that key to.
    if (!e.shiftKey && key >= "1" && key <= "9") {{
      var slot = window.__SLOTS[Number(key) - 1];
      if (!slot || !slot.url) return;
      e.preventDefault();
      e.stopPropagation();
      window.location.href = slot.url;
    }}
  }}, true);
}})();"#
    )
}

/// Turn on HTML5 element fullscreen (the YouTube fullscreen button) on the macOS
/// webview.
///
/// WKWebView ships with `WKPreferences.elementFullscreenEnabled` defaulting to NO, so
/// `Element.requestFullscreen()` rejects and sites either hide the control or leave a
/// button that does nothing. wry has a `fullscreen` cargo feature for this, but it
/// flips a *private* KVC key (`fullScreenEnabled`) and neither tauri nor
/// tauri-runtime-wry re-export the feature, so it cannot be switched on from here
/// anyway. `elementFullscreenEnabled` is the public property (macOS 12.3+) and is
/// reachable through the native handle.
///
/// `-[WKWebView configuration]` is documented as returning a *copy*, which looks like
/// it should make this a no-op. It does not: `WKWebViewConfiguration` holds its
/// `preferences` with a strong reference rather than copying them, so the copy hands
/// back the very same `WKPreferences` object the live page is using, and WKPreferences
/// pushes changes to the web process as they are set. Setting it after the webview
/// exists is therefore equivalent to setting it before.
#[cfg(target_os = "macos")]
fn enable_element_fullscreen<R: Runtime>(window: &Webview<R>) {
    let result = window.with_webview(|webview| unsafe {
        let view: &objc2_web_kit::WKWebView = &*webview.inner().cast();
        let preferences = view.configuration().preferences();
        preferences.setElementFullscreenEnabled(true);

        #[cfg(debug_assertions)]
        eprintln!(
            "perch: elementFullscreenEnabled = {}, customUserAgent = {:?}",
            preferences.isElementFullscreenEnabled(),
            view.customUserAgent().map(|ua| ua.to_string()),
        );
    });

    if let Err(err) = result {
        eprintln!("perch: could not enable element fullscreen ({err}). The YouTube fullscreen button will not work.");
    }
}

/// Debug-only: print what the loaded page reports about the two webview tweaks.
///
/// `setCustomUserAgent` drives both the `User-Agent` request header and
/// `navigator.userAgent`, so reading the latter back out of the loaded page is the
/// end-to-end check that [`USER_AGENT`] actually took — including on remote origins,
/// which is where it matters.
///
/// `document.fullscreenEnabled` is the mirror of the preference set by
/// [`enable_element_fullscreen`]: WebKit reports it false while
/// `elementFullscreenEnabled` is off, which is the state that makes sites hide or
/// break their fullscreen button.
#[cfg(all(target_os = "macos", debug_assertions))]
fn log_effective_user_agent<R: Runtime>(window: &Webview<R>, url: String) {
    let _ = window.with_webview(move |webview| unsafe {
        let view: &objc2_web_kit::WKWebView = &*webview.inner().cast();
        let handler = block2::RcBlock::new(
            move |value: *mut objc2::runtime::AnyObject,
                  error: *mut objc2_foundation::NSError| {
                if !error.is_null() {
                    eprintln!("perch: UA probe failed on {url}: {:?}", &*error);
                } else if value.is_null() {
                    eprintln!("perch: UA probe returned nothing on {url}");
                } else {
                    let probe: &objc2_foundation::NSString = &*value.cast();
                    eprintln!("perch: {url} -> {probe}");
                }
            },
        );
        view.evaluateJavaScript_completionHandler(
            &objc2_foundation::NSString::from_str(
                "JSON.stringify({ ua: navigator.userAgent, \
                 fullscreenEnabled: document.fullscreenEnabled })",
            ),
            Some(&handler),
        );
    });
}

#[derive(Clone, Default, serde::Serialize)]
struct Timings {
    summon_ms: Option<f64>,
    switch_ms: Option<f64>,
}

#[derive(Clone, serde::Serialize)]
struct Tab {
    id: String,
    title: String,
    url: String,
    unloaded: bool,
    #[serde(skip)]
    view_label: Option<String>,
}

struct Tabs {
    next_id: u64,
    active: Option<String>,
    items: Vec<Tab>,
    right: Option<String>,
    focus_right: bool,
    ratio: u8,
}

impl Default for Tabs {
    fn default() -> Self { Self { next_id: 0, active: None, items: Vec::new(), right: None, focus_right: false, ratio: 50 } }
}
impl Tabs {
    fn focused(&self) -> Option<&String> { if self.focus_right { self.right.as_ref() } else { self.active.as_ref() } }
    fn visible(&self, id: &str) -> bool { self.active.as_deref() == Some(id) || self.right.as_deref() == Some(id) }
}

#[derive(serde::Serialize)]
struct BrowserState {
    active: Option<String>,
    left: Option<String>,
    right: Option<String>,
    ratio: u8,
    workspace_saved: bool,
    tabs: Vec<Tab>,
    limit: usize,
    visible: bool,
    timings: Timings,
}

fn err(e: impl std::fmt::Display) -> String { e.to_string() }

fn home_url(app: &AppHandle) -> Url {
    let base = launcher_url(app);
    Url::parse(&base).expect("launcher origin").join("index.html").expect("launcher path")
}

fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme() && a.host_str() == b.host_str()
        && a.port_or_known_default() == b.port_or_known_default()
}

fn is_web(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https") && url.has_host()
        && url.username().is_empty() && url.password().is_none()
}

/// What a content tab may load. WebKit consults this for iframes as well as the page
/// itself, without saying which, so the inert schemes that ordinary sites use for
/// embedded frames have to be let through. Tabs have no command permissions whatever
/// they show.
fn may_load(url: &Url, home: &Url) -> bool {
    if same_origin(url, home) { return matches!(url.path(), "" | "/" | "/index.html"); }
    match url.scheme() {
        "about" => matches!(url.path(), "blank" | "srcdoc"),
        "blob" => Url::parse(url.path()).is_ok_and(|inner| is_web(&inner)),
        _ => is_web(url),
    }
}

fn geometry(window: &Window) -> Result<(f64, f64, f64), String> {
    let scale = window.scale_factor().map_err(err)?;
    let size = window.inner_size().map_err(err)?.to_logical::<f64>(scale);
    Ok((size.width.max(1.0), size.height.max(CHROME_HEIGHT + 1.0), scale))
}

fn dimensions(window: &Window) -> Result<(f64, f64), String> {
    let (width, height, _) = geometry(window)?;
    Ok((width, height))
}

fn layout(window: &Window) -> Result<(), String> {
    let (width, height, scale) = geometry(window)?;
    let app = window.app_handle();
    let (left, right, ratio) = {
        let state = app.state::<Mutex<Tabs>>();
        let state = state.lock().map_err(err)?;
        (state.active.clone(), state.right.clone(), state.ratio)
    };
    let key = (width, height, scale, left.clone(), right.clone(), ratio);
    let cache = window.state::<Popover>();
    if cache.last_layout.lock().map_err(err)?.as_ref() == Some(&key) { return Ok(()); }
    if let Some(chrome) = app.get_webview(CHROME_LABEL) {
        chrome.set_position(LogicalPosition::new(0.0, 0.0)).map_err(err)?;
        chrome.set_size(LogicalSize::new(width, CHROME_HEIGHT)).map_err(err)?;
    }
    let gap = if right.is_some() { 6.0_f64.min(width / 4.0) } else { 0.0 };
    let left_width = if right.is_some() { ((width-gap)*f64::from(ratio)/100.0).round().max(1.0) } else { width };
    for (id, x, w) in [(left, 0.0, left_width), (right, left_width+gap, (width-left_width-gap).max(1.0))] {
        if let Some(view) = id.as_ref().and_then(|id| tab_view(app, id)) {
            view.set_position(LogicalPosition::new(x, CHROME_HEIGHT)).map_err(err)?;
            view.set_size(LogicalSize::new(w, height-CHROME_HEIGHT)).map_err(err)?;
        }
    }
    *cache.last_layout.lock().map_err(err)? = Some(key);
    Ok(())
}

fn tab_view(app: &AppHandle, id: &str) -> Option<Webview> {
    let label = app.state::<Mutex<Tabs>>().lock().ok()?
        .items.iter().find(|t| t.id == id)?.view_label.clone()?;
    app.get_webview(&label)
}

fn active_view(app: &AppHandle) -> Option<Webview> {
    let id = app.state::<Mutex<Tabs>>().lock().ok()?.focused().cloned()?;
    tab_view(app, &id)
}

// Only the visible panes need synchronous URL checks (for SPA navigation).
// Background tabs get cached URLs from the native page-load callback.
fn snapshot(app: &AppHandle) -> Result<BrowserState, String> {
    let (active, left, right, ratio) = {
        let state = app.state::<Mutex<Tabs>>();
        let state = state.lock().map_err(err)?;
        (state.focused().cloned(), state.active.clone(), state.right.clone(), state.ratio)
    };
    for id in [left.as_ref(), right.as_ref()].into_iter().flatten() {
        if let Some(view) = tab_view(app, id) {
            if let Ok(url) = view.url() { cache_url(app, view.label(), &url, false); }
        }
    }
    let tabs = app.state::<Mutex<Tabs>>().lock().map_err(err)?.items.clone();
    let visible = app.get_window(WINDOW_LABEL).is_some_and(|w| w.is_visible().unwrap_or(false));
    let timings = app.state::<Popover>().timings.lock().map_err(err)?.clone();
    let workspace_saved = *app.state::<WorkspaceFlag>().0.lock().map_err(err)?;
    Ok(BrowserState { active, left, right, ratio, workspace_saved, tabs, limit: MAX_TABS, visible, timings })
}

fn cache_url(app: &AppHandle, label: &str, url: &Url, started: bool) {
    // WebKit reports about:blank for a tab whose first load failed; keep the address being opened.
    if url.scheme() == "about" { return; }
    let home = home_url(app);
    let state = app.state::<Mutex<Tabs>>();
    if let Ok(mut state) = state.lock() {
        if let Some(tab) = state.items.iter_mut().find(|t| t.view_label.as_deref() == Some(label)) {
            if same_origin(url, &home) {
                tab.url.clear();
                tab.title = "New tab".into();
            } else {
                tab.url = url.to_string();
                if started || tab.title.is_empty() || tab.title == "New tab" {
                    tab.title = url.host_str().unwrap_or("Page").to_string();
                }
            }
        }
    };
}

// Fixed, data-free calls to the bundled toolbar; no privileged IPC in content tabs.
fn notify_toolbar(app: &AppHandle) {
    if app.get_window(WINDOW_LABEL).is_some_and(|w| w.is_visible().unwrap_or(false)) {
        if let Some(chrome) = app.get_webview(CHROME_LABEL) {
            let _ = chrome.eval("window.perchRefresh?.()");
        }
    }
}

fn notify_visibility(app: &AppHandle, visible: bool) {
    if let Some(chrome) = app.get_webview(CHROME_LABEL) {
        let _ = chrome.eval(if visible { "window.perchSetVisible?.(true)" } else { "window.perchSetVisible?.(false)" });
    }
}

fn hide_popover(window: &Window) -> Result<(), String> {
    window.hide().map_err(err)?;
    notify_visibility(window.app_handle(), false);
    Ok(())
}

fn select_tab(app: &AppHandle, id: &str) -> Result<(), String> {
    let (old, was_visible, right_target) = {
        let state = app.state::<Mutex<Tabs>>();
        let state = state.lock().map_err(err)?;
        if !state.items.iter().any(|t| t.id == id) { return Err("Tab not found".into()); }
        (state.focused().cloned(), state.visible(id), state.focus_right)
    };
    let started = Instant::now();
    let next = match tab_view(app, id) { Some(view) => view, None => restore_tab(app, id)? };
    if was_visible {
        let state = app.state::<Mutex<Tabs>>();
        let mut state = state.lock().map_err(err)?;
        state.focus_right = state.right.as_deref() == Some(id);
    } else {
        if let Some(previous) = old.as_ref().and_then(|id| tab_view(app, id)) { previous.hide().map_err(err)?; }
        {
            let state = app.state::<Mutex<Tabs>>();
            let mut state = state.lock().map_err(err)?;
            if right_target { state.right = Some(id.into()); } else { state.active = Some(id.into()); }
        }
        if let Err(e) = layout(&next.window()).and_then(|_| next.show().map_err(err)) {
            {
                let state = app.state::<Mutex<Tabs>>();
                let mut state = state.lock().map_err(err)?;
                if right_target { state.right = old.clone(); state.focus_right = state.right.is_some(); }
                else { state.active = old.clone(); }
            }
            let _ = next.hide();
            let _ = layout(&next.window());
            if let Some(previous) = old.as_ref().and_then(|id| tab_view(app, id)) { let _ = previous.show(); }
            return Err(e);
        }
    }
    if next.window().is_visible().unwrap_or(false) { let _ = next.set_focus(); }
    if old.as_deref() != Some(id) {
        if let Ok(mut timings) = app.state::<Popover>().timings.lock() {
            timings.switch_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
        }
    }
    Ok(())
}

fn set_split(app: &AppHandle, enabled: bool) -> Result<(), String> {
    set_split_to(app, enabled, None)
}

fn set_split_to(app: &AppHandle, enabled: bool, preferred: Option<String>) -> Result<(), String> {
    let (left, right, candidate) = {
        let state = app.state::<Mutex<Tabs>>();
        let state = state.lock().map_err(err)?;
        (state.active.clone(), state.right.clone(), state.items.iter().find(|t| !state.visible(&t.id)).map(|t| t.id.clone()))
    };
    let window = app.get_window(WINDOW_LABEL).ok_or("Missing window")?;
    if !enabled {
        if let Some(id) = right {
            if let Some(view) = tab_view(app, &id) { view.hide().map_err(err)?; }
            let state = app.state::<Mutex<Tabs>>();
            let mut state = state.lock().map_err(err)?;
            state.right = None; state.focus_right = false;
            drop(state);
            layout(&window)?;
            if let Some(view) = active_view(app) { let _ = view.set_focus(); }
        }
        return Ok(());
    }
    if right.is_some() { return Ok(()); }
    let left = left.ok_or("No primary tab")?;
    let id = match preferred.or(candidate) { Some(id) if id != left => id, Some(_) => return Err("Choose a different tab".into()), None => insert_unloaded(app, String::new(), "New tab".into())? };
    let next = match tab_view(app, &id) { Some(v) => v, None => restore_tab(app, &id)? };
    {
        let state = app.state::<Mutex<Tabs>>();
        let mut state = state.lock().map_err(err)?;
        state.right = Some(id.clone()); state.focus_right = true;
    }
    if let Err(e) = layout(&window).and_then(|_| next.show().map_err(err)) {
        let state = app.state::<Mutex<Tabs>>();
        let mut state = state.lock().map_err(err)?;
        state.right = None; state.focus_right = false;
        drop(state);
        let _ = next.hide(); let _ = layout(&window);
        if let Some(view) = tab_view(app, &left) { let _ = view.show(); }
        return Err(e);
    }
    let _ = next.set_focus();
    Ok(())
}

fn insert_unloaded(app: &AppHandle, url: String, title: String) -> Result<String, String> {
    let state = app.state::<Mutex<Tabs>>();
    let mut state = state.lock().map_err(err)?;
    if state.items.len() >= MAX_TABS { return Err(format!("Tab limit ({MAX_TABS}) reached")); }
    state.next_id += 1;
    let id = format!("tab-{}", state.next_id);
    state.items.push(Tab { id: id.clone(), url, title, unloaded: true, view_label: None });
    Ok(id)
}

fn create_tab_view(app: &AppHandle, label: &str, destination: Option<Url>) -> Result<Webview, String> {
    let window = app.get_window(WINDOW_LABEL).ok_or("Missing window")?;
    let home = home_url(app);
    let (width, height) = dimensions(&window)?;
    let id = label.to_string();
    let url = destination.map(WebviewUrl::External).unwrap_or_else(|| WebviewUrl::App("index.html".into()));
    let home_for_nav = home.clone();
    let popup_app = app.clone();
    let popup_id = id.clone();
    let builder = WebviewBuilder::new(id.clone(), url)
        .user_agent(USER_AGENT)
        .initialization_script(init_script(home.as_str()))
        .on_navigation(move |url| may_load(url, &home_for_nav))
        .on_document_title_changed(|view, title| {
            let state = view.app_handle().state::<Mutex<Tabs>>();
            if let Ok(mut state) = state.lock() {
                if let Some(tab) = state.items.iter_mut().find(|t| t.view_label.as_deref() == Some(view.label())) {
                    tab.title = title.chars().take(160).collect();
                }
            };
            notify_toolbar(view.app_handle());
        })
        .on_new_window(move |url, _features| {
            // Open ordinary links in tabs; do not expose native window creation to pages.
            if is_web(&url) && !same_origin(&url, &home_url(&popup_app)) && visible_label(&popup_app, &popup_id)
                && popup_app.get_window(WINDOW_LABEL).is_some_and(|w| w.is_visible().unwrap_or(false)) {
                let handle = popup_app.clone();
                let source = popup_id.clone();
                let _ = popup_app.run_on_main_thread(move || {
                    if !handle.get_window(WINDOW_LABEL).is_some_and(|w| w.is_visible().unwrap_or(false)) || !focus_source(&handle, &source) { return; }
                    if let Err(e) = add_tab(&handle, Some(url)) { eprintln!("perch: popup: {e}"); }
                    notify_toolbar(&handle);
                });
            }
            NewWindowResponse::Deny
        })
        .on_page_load(|view, payload| {
            let started = matches!(payload.event(), tauri::webview::PageLoadEvent::Started);
            if started {
                if let Ok(mut commits) = view.app_handle().state::<Commits>().0.lock() {
                    commits.insert(view.label().to_string(), Instant::now());
                }
            }
            cache_url(view.app_handle(), view.label(), &payload.url(), started);
            notify_toolbar(view.app_handle());
            #[cfg(all(target_os = "macos", debug_assertions))]
            if matches!(payload.event(), tauri::webview::PageLoadEvent::Finished) {
                log_effective_user_agent(&view, payload.url().to_string());
            }
        });
    let view = window.add_child(builder, LogicalPosition::new(0.0, CHROME_HEIGHT), LogicalSize::new(width, height - CHROME_HEIGHT)).map_err(err)?;
    #[cfg(target_os = "macos")]
    enable_element_fullscreen(&view);
    if let Err(e) = view.hide() { let _ = view.close(); return Err(err(e)); }
    Ok(view)
}

fn add_tab(app: &AppHandle, destination: Option<Url>) -> Result<(), String> {
    let (url, title) = destination.map(|u| (u.to_string(), u.host_str().unwrap_or("Page").to_string())).unwrap_or((String::new(), "New tab".into()));
    let id = insert_unloaded(app, url, title)?;
    if let Err(e) = select_tab(app, &id) {
        if let Some(view) = tab_view(app, &id) { let _ = view.close(); }
        app.state::<Mutex<Tabs>>().lock().map_err(err)?.items.retain(|t| t.id != id);
        return Err(e);
    }
    Ok(())
}

fn visible_label(app: &AppHandle, label: &str) -> bool {
    app.state::<Mutex<Tabs>>().lock().ok().is_some_and(|s| s.items.iter().any(|t| s.visible(&t.id) && t.view_label.as_deref() == Some(label)))
}
fn focus_source(app: &AppHandle, label: &str) -> bool {
    let state = app.state::<Mutex<Tabs>>();
    let Ok(mut state) = state.lock() else { return false; };
    let Some(id) = state.items.iter().find(|t| state.visible(&t.id) && t.view_label.as_deref() == Some(label)).map(|t| t.id.clone()) else { return false; };
    state.focus_right = state.right.as_deref() == Some(id.as_str());
    true
}

fn restore_tab(app: &AppHandle, id: &str) -> Result<Webview, String> {
    let (label, destination) = {
        let state = app.state::<Mutex<Tabs>>();
        let mut state = state.lock().map_err(err)?;
        let index = state.items.iter().position(|t| t.id == id).ok_or("Tab not found")?;
        if !state.items[index].unloaded { return Err("Tab webview missing".into()); }
        let url = &state.items[index].url;
        let destination = if url.is_empty() { None } else {
            let url = Url::parse(url).map_err(err)?;
            if !is_web(&url) { return Err("Cannot restore this URL".into()); }
            Some(url)
        };
        state.next_id += 1;
        let label = format!("restored-{}", state.next_id);
        state.items[index].view_label = Some(label.clone());
        state.items[index].unloaded = false;
        (label, destination)
    };
    match create_tab_view(app, &label, destination) {
        Ok(view) => Ok(view),
        Err(e) => {
            let state = app.state::<Mutex<Tabs>>();
            if let Some(tab) = state.lock().map_err(err)?.items.iter_mut().find(|t| t.id == id) {
                tab.view_label = None;
                tab.unloaded = true;
            }
            Err(e)
        }
    }
}

/// How long a page must have been up before its web view is freed.
///
/// On macOS 26, WebKit asks Screen Time for its settings when a page commits and gets
/// the answer on another thread. Freeing the view before the answer lands can abort
/// the app (see https://bugs.webkit.org/show_bug.cgi?id=303024).
const FREE_GRACE: Duration = Duration::from_secs(3);

/// When each live content view last committed a page, by label.
#[derive(Default)]
struct Commits(Mutex<HashMap<String, Instant>>);

/// Time left before a view that committed `age` ago may be freed.
fn free_delay(age: Option<Duration>) -> Option<Duration> {
    FREE_GRACE.checked_sub(age?).filter(|left| !left.is_zero())
}

/// Hide a content view now and free it once its last page is past [`FREE_GRACE`].
/// Callers detach it from the tab registry, so nothing can show it again: reopening
/// a tab always makes a new view under a new label.
fn retire_view(app: &AppHandle, view: &Webview) -> Result<(), String> {
    let label = view.label().to_string();
    let age = app.state::<Commits>().0.lock().map_err(err)?.get(&label).map(Instant::elapsed);
    let Some(wait) = free_delay(age) else {
        view.close().map_err(err)?;
        app.state::<Commits>().0.lock().map_err(err)?.remove(&label);
        return Ok(());
    };
    view.hide().map_err(err)?;
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(wait);
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            // Checks the age again, in case a redirect committed in the meantime.
            if let Some(view) = handle.get_webview(&label) {
                if let Err(e) = retire_view(&handle, &view) { eprintln!("perch: free {label}: {e}"); }
            }
        });
    });
    Ok(())
}

// Explicit opt-in only. Keep URLs/titles, not page session state or history.
// Unique webview labels on restore prevent late callbacks from stale views.
fn unload_background(app: &AppHandle) -> Result<(), String> {
    let candidates = {
        let state = app.state::<Mutex<Tabs>>();
        let state = state.lock().map_err(err)?;
        state.items.iter().filter(|t| !t.unloaded && !state.visible(&t.id))
            .map(|t| t.id.clone()).collect::<Vec<_>>()
    };
    for id in candidates {
        let Some(view) = tab_view(app, &id) else { continue; };
        // Skip pages whose current URL cannot be reliably restored.
        let Ok(url) = view.url() else { continue; };
        if !is_web(&url) && !same_origin(&url, &home_url(app)) { continue; }
        cache_url(app, view.label(), &url, false);
        // Do not detach registry state until the close request succeeds.
        retire_view(app, &view)?;
        let state = app.state::<Mutex<Tabs>>();
        if let Some(tab) = state.lock().map_err(err)?.items.iter_mut().find(|t| t.id == id) {
            tab.view_label = None;
            tab.unloaded = true;
        };
    }
    Ok(())
}

fn close_tab(app: &AppHandle, id: &str) -> Result<(), String> {
    let (left, right, candidate, count) = {
        let state = app.state::<Mutex<Tabs>>();
        let state = state.lock().map_err(err)?;
        if !state.items.iter().any(|t| t.id == id) { return Err("Tab not found".into()); }
        (state.active.clone(), state.right.clone(), state.items.iter().find(|t| t.id != id && !state.visible(&t.id)).map(|t| t.id.clone()), state.items.len())
    };
    if right.as_deref() == Some(id) { set_split(app, false)?; }
    else if left.as_deref() == Some(id) {
        if let Some(other) = right {
            set_split(app, false)?;
            select_tab(app, &other)?;
        } else if count == 1 { add_tab(app, None)?; }
        else if let Some(other) = candidate { select_tab(app, &other)?; }
    }
    if let Some(view) = tab_view(app, id) { retire_view(app, &view)?; }
    app.state::<Mutex<Tabs>>().lock().map_err(err)?.items.retain(|t| t.id != id);
    Ok(())
}

fn cycle(app: &AppHandle, backwards: bool) -> Result<(), String> {
    let id = {
        let state = app.state::<Mutex<Tabs>>();
        let state = state.lock().map_err(err)?;
        let len = state.items.len();
        if len == 0 { return Ok(()); }
        let i = state.items.iter().position(|t| Some(&t.id) == state.focused()).unwrap_or(0);
        let next = if backwards { (i + len - 1) % len } else { (i + 1) % len };
        state.items[next].id.clone()
    };
    select_tab(app, &id)
}

#[derive(Default)]
struct WorkspaceFlag(Mutex<bool>);

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedWorkspace {
    version: u8,
    urls: Vec<String>,
    left: usize,
    right: Option<usize>,
    ratio: u8,
}

const WORKSPACE_MAX_BYTES: u64 = 256 * 1024;

fn workspace_path(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    Ok(app.path().app_data_dir().map_err(err)?.join("workspace-v1.json"))
}

// Keep only origin and path. Query strings and fragments may contain secrets.
// This is intentionally a layout bookmark, not a snapshot of authenticated sessions.
fn saved_url(raw: &str, home: &Url) -> String {
    if raw.len() > 8192 { return String::new(); }
    let Ok(mut url) = Url::parse(raw) else { return String::new(); };
    if !is_web(&url) || same_origin(&url, home) { return String::new(); }
    url.set_query(None);
    url.set_fragment(None);
    url.to_string()
}

fn validate_workspace(saved: &SavedWorkspace) -> Result<(), String> {
    if saved.version != 1 || saved.urls.is_empty() || saved.urls.len() > MAX_TABS || saved.left >= saved.urls.len()
        || saved.right.is_some_and(|i| i >= saved.urls.len() || i == saved.left) || !(25..=75).contains(&saved.ratio) {
        return Err("Invalid saved workspace layout".into());
    }
    if saved.urls.iter().any(|u| u.len() > 8192 || (!u.is_empty() && !Url::parse(u).is_ok_and(|u| is_web(&u)))) {
        return Err("Invalid saved workspace address".into());
    }
    Ok(())
}

fn save_workspace(app: &AppHandle) -> Result<(), String> {
    // Capture all current page locations on explicit save, not on ordinary polling.
    let ids = app.state::<Mutex<Tabs>>().lock().map_err(err)?.items.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
    for id in ids {
        if let Some(view) = tab_view(app, &id) {
            if let Ok(url) = view.url() { cache_url(app, view.label(), &url, false); }
        }
    }
    let saved = {
        let state = app.state::<Mutex<Tabs>>();
        let state = state.lock().map_err(err)?;
        let home = home_url(app);
        SavedWorkspace { version: 1, urls: state.items.iter().map(|t| saved_url(&t.url, &home)).collect(),
            left: state.items.iter().position(|t| Some(&t.id) == state.active.as_ref()).ok_or("No primary tab")?,
            right: state.right.as_ref().and_then(|r| state.items.iter().position(|t| &t.id == r)), ratio: state.ratio }
    };
    validate_workspace(&saved)?;
    let path = workspace_path(app)?;
    std::fs::create_dir_all(path.parent().ok_or("Missing workspace directory")?).map_err(err)?;
    let bytes = serde_json::to_vec(&saved).map_err(err)?;
    if bytes.len() as u64 > WORKSPACE_MAX_BYTES { return Err("Workspace too large".into()); }
    // Named temporary sibling, replaced atomically on macOS; restrict permissions.
    let temp = path.with_extension("tmp");
    {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)] { use std::os::unix::fs::OpenOptionsExt; options.mode(0o600); }
        // A stale temporary file from an interrupted save may be safely removed.
        if temp.exists() { std::fs::remove_file(&temp).map_err(err)?; }
        let mut file = options.open(&temp).map_err(err)?;
        file.write_all(&bytes).map_err(err)?;
        file.sync_all().map_err(err)?;
    }
    std::fs::rename(&temp, &path).map_err(err)?;
    *app.state::<WorkspaceFlag>().0.lock().map_err(err)? = true;
    Ok(())
}

fn forget_workspace(app: &AppHandle) -> Result<(), String> {
    match std::fs::remove_file(workspace_path(app)?) {
        Ok(()) => (),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => return Err(err(e)),
    }
    *app.state::<WorkspaceFlag>().0.lock().map_err(err)? = false;
    Ok(())
}

fn load_workspace(app: &AppHandle) -> Result<(), String> {
    use std::io::Read;
    let file = match std::fs::File::open(workspace_path(app)?) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(err(e)),
    };
    *app.state::<WorkspaceFlag>().0.lock().map_err(err)? = true;
    let mut bytes = Vec::new();
    file.take(WORKSPACE_MAX_BYTES+1).read_to_end(&mut bytes).map_err(err)?;
    if bytes.len() as u64 > WORKSPACE_MAX_BYTES { return Err("Workspace too large".into()); }
    let saved: SavedWorkspace = serde_json::from_slice(&bytes).map_err(err)?;
    validate_workspace(&saved)?;
    let home = home_url(app);
    let mut ids = Vec::new();
    for raw in &saved.urls {
        let url = saved_url(raw, &home);
        let title = Url::parse(&url).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_else(|| "New tab".into());
        ids.push(insert_unloaded(app, url, title)?);
    }
    app.state::<Mutex<Tabs>>().lock().map_err(err)?.ratio = saved.ratio;
    select_tab(app, &ids[saved.left])?;
    if let Some(right) = saved.right { set_split_to(app, true, Some(ids[right].clone()))?; }
    Ok(())
}

#[cfg(test)]
mod workspace_tests {
    use super::*;
    #[test] fn defaults_are_valid() {
        let s = SavedWorkspace { version: 1, urls: vec![String::new(), "https://example.com/a".into()], left: 0, right: Some(1), ratio: 50 };
        assert!(validate_workspace(&s).is_ok());
    }
    #[test] fn rejects_invalid_layout() {
        let mut s = SavedWorkspace { version: 1, urls: vec![String::new()], left: 0, right: Some(0), ratio: 50 };
        assert!(validate_workspace(&s).is_err()); s.right = None; s.ratio = 99; assert!(validate_workspace(&s).is_err());
    }
    #[test] fn strips_query_and_fragment() {
        let home = Url::parse("tauri://localhost/index.html").unwrap();
        assert_eq!(saved_url("https://example.com/path?secret=1#hash", &home), "https://example.com/path");
        assert_eq!(saved_url("https://user:password@example.com", &home), "");
        assert_eq!(saved_url("file:///etc/passwd", &home), "");
    }
    #[test] fn content_tabs_load_web_pages_and_embedded_frames_only() {
        let home = Url::parse("tauri://localhost/index.html").unwrap();
        for ok in ["https://example.com/", "http://localhost:3000/", "tauri://localhost/index.html",
            "about:blank", "about:srcdoc", "blob:https://example.com/1234"] {
            assert!(may_load(&Url::parse(ok).unwrap(), &home), "{ok}");
        }
        for no in ["tauri://localhost/chrome.html", "file:///etc/passwd", "javascript:alert(1)",
            "data:text/html,hi", "about:config", "blob:null/1234", "blob:tauri://localhost/1234", "https://a:b@example.com/"] {
            assert!(!may_load(&Url::parse(no).unwrap(), &home), "{no}");
        }
    }
    #[test] fn views_are_freed_only_after_their_page_settles() {
        assert_eq!(free_delay(None), None);
        assert_eq!(free_delay(Some(Duration::ZERO)), Some(FREE_GRACE));
        assert_eq!(free_delay(Some(Duration::from_secs(1))), Some(FREE_GRACE - Duration::from_secs(1)));
        assert_eq!(free_delay(Some(FREE_GRACE)), None);
        assert_eq!(free_delay(Some(FREE_GRACE * 2)), None);
    }
    #[test] fn both_panes_visible_and_focus_is_explicit() {
        let mut tabs = Tabs::default(); tabs.active = Some("left".into()); tabs.right = Some("right".into());
        assert!(tabs.visible("left") && tabs.visible("right")); assert!(!tabs.visible("background"));
        tabs.focus_right = true; assert_eq!(tabs.focused().map(String::as_str), Some("right"));
    }
}

fn focus_address(app: &AppHandle) -> Result<(), String> {
    let chrome = app.get_webview(CHROME_LABEL).ok_or("Missing toolbar")?;
    chrome.set_focus().map_err(err)?;
    chrome.eval("window.perchFocusAddress?.()").map_err(err)
}

fn perform(app: &AppHandle, action: &str, value: Option<String>) -> Result<(), String> {
    match action {
        "state" => Ok(()),
        "new" => { add_tab(app, None)?; focus_address(app) },
        "new-url" => {
            let url = Url::parse(&value.ok_or("Missing URL")?).map_err(err)?;
            if !is_web(&url) || same_origin(&url, &home_url(app)) { return Err("Only external HTTP and HTTPS addresses are supported".into()); }
            add_tab(app, Some(url))
        },
        "select" => select_tab(app, &value.ok_or("Missing tab")?),
        "close" => close_tab(app, &value.ok_or("Missing tab")?),
        "close-active" => {
            let active = app.state::<Mutex<Tabs>>().lock().map_err(err)?.focused().cloned();
            match active { Some(id) => close_tab(app, &id), None => Ok(()) }
        },
        "unload-background" => unload_background(app),
        "split" => { let enabled = app.state::<Mutex<Tabs>>().lock().map_err(err)?.right.is_none(); set_split(app, enabled) },
        "ratio" => {
            let ratio = value.ok_or("Missing ratio")?.parse::<u8>().map_err(err)?.clamp(25, 75);
            app.state::<Mutex<Tabs>>().lock().map_err(err)?.ratio = ratio;
            layout(&app.get_window(WINDOW_LABEL).ok_or("Missing window")?)
        },
        "save-workspace" => save_workspace(app),
        "forget-workspace" => forget_workspace(app),
        "next" => cycle(app, false),
        "previous" => cycle(app, true),
        "address" => focus_address(app),
        "hide" => hide_popover(&app.get_window(WINDOW_LABEL).ok_or("Missing window")?),
        "navigate" | "home" | "back" | "forward" | "reload" => {
            let view = active_view(app).ok_or("No active tab")?;
            match action {
                "navigate" => {
                    let url = Url::parse(&value.ok_or("Missing URL")?).map_err(err)?;
                    if !is_web(&url) { return Err("Only HTTP and HTTPS addresses are supported".into()); }
                    view.navigate(url).map_err(err)?;
                }
                "home" => view.navigate(home_url(app)).map_err(err)?,
                "back" => view.eval("history.back()").map_err(err)?,
                "forward" => view.eval("history.forward()").map_err(err)?,
                "reload" => view.eval("location.reload()").map_err(err)?,
                _ => unreachable!(),
            }
            let _ = view.set_focus();
            Ok(())
        }
        _ => Err("Unknown browser action".into()),
    }
}

// Defense in depth: ACL grants this command only to the local chrome webview.
// Never trust a remote page or a caller-supplied window label.
#[tauri::command]
fn browser_action(webview: Webview, action: String, value: Option<String>) -> Result<BrowserState, String> {
    let app = webview.app_handle();
    let actual = webview.url().map_err(err)?;
    if webview.label() != CHROME_LABEL || !same_origin(&actual, &home_url(app)) || actual.path() != "/chrome.html" {
        return Err("Untrusted browser command".into());
    }
    perform(app, &action, value)?;
    snapshot(app)
}

fn ensure_maximized(window: &Window) {
    if !window.is_maximized().unwrap_or(false) { let _ = window.maximize(); }
}

fn toggle_popover(app: &AppHandle) {
    let Some(window) = app.get_window(WINDOW_LABEL) else { return; };
    if window.is_visible().unwrap_or(false) { let _ = hide_popover(&window); return; }
    if let Some(state) = app.try_state::<Popover>() {
        if let Ok(mut last) = state.last_auto_hide.lock() {
            let swallowed = last.is_some_and(|at| at.elapsed() < REOPEN_GUARD);
            *last = None;
            if swallowed { return; }
        }
    }
    let started = Instant::now();
    ensure_maximized(&window);
    let _ = layout(&window);
    if window.show().is_err() { return; }
    let _ = window.set_focus();
    if let Some(view) = active_view(app) { let _ = view.set_focus(); }
    if let Ok(mut timings) = app.state::<Popover>().timings.lock() {
        timings.summon_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
    }
    notify_visibility(app, true);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_global_shortcut::Builder::new().with_handler(|app, shortcut, event| {
            if event.state == ShortcutState::Pressed && shortcut == &summon_shortcut() { toggle_popover(app); }
        }).build())
        .manage(Popover::default())
        .manage(Mutex::new(Tabs::default()))
        .manage(WorkspaceFlag::default())
        .manage(Commits::default())
        .invoke_handler(tauri::generate_handler![browser_action])
        .on_menu_event(|app, event| {
            let action = match event.id.as_ref() {
                "new-tab" => "new", "close-tab" => "close-active", "next-tab" => "next",
                "previous-tab" => "previous", "focus-address" => "address", "split-view" => "split", _ => return,
            };
            if app.get_window(WINDOW_LABEL).is_some_and(|w| w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false)) {
                if let Err(e) = perform(app, action, None) { eprintln!("perch: {e}"); }
                notify_toolbar(app);
            }
        })
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let window = WindowBuilder::new(app, WINDOW_LABEL)
                .title("Perch").inner_size(WINDOW_WIDTH, WINDOW_HEIGHT).resizable(false)
                .decorations(false).always_on_top(true).visible(false).skip_taskbar(true).shadow(true).build()?;
            ensure_maximized(&window);
            let (width, _) = dimensions(&window).map_err(std::io::Error::other)?;
            let home = home_url(app.handle());
            let chrome_url = home.join("chrome.html")?;
            window.add_child(WebviewBuilder::new(CHROME_LABEL, WebviewUrl::App("chrome.html".into()))
                .on_navigation(move |url| same_origin(url, &chrome_url) && url.path() == "/chrome.html")
                .on_new_window(|_, _| NewWindowResponse::Deny),
                LogicalPosition::new(0.0, 0.0), LogicalSize::new(width, CHROME_HEIGHT))?;
            if let Err(e) = load_workspace(app.handle()) { eprintln!("perch: workspace restore: {e}"); }
            if active_view(app.handle()).is_none() {
                for view in window.webviews() { if view.label() != CHROME_LABEL { let _ = view.close(); } }
                *app.state::<Mutex<Tabs>>().lock().map_err(|e| std::io::Error::other(e.to_string()))? = Tabs::default();
                *app.state::<Popover>().last_layout.lock().map_err(|e| std::io::Error::other(e.to_string()))? = None;
                add_tab(app.handle(), None).map_err(std::io::Error::other)?;
            }
            layout(&window).map_err(std::io::Error::other)?;
            let handle = app.handle().clone();
            let popover = window.clone();
            window.on_window_event(move |event| match event {
                WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => { let _ = layout(&popover); }
                WindowEvent::Focused(false) => {
                    #[cfg(debug_assertions)]
                    if popover.webviews().iter().any(|w| w.is_devtools_open()) { return; }
                    if !popover.is_visible().unwrap_or(false) { return; }
                    if let Some(state) = handle.try_state::<Popover>() {
                        if let Ok(mut last) = state.last_auto_hide.lock() { *last = Some(Instant::now()); }
                    }
                    let _ = hide_popover(&popover);
                }
                _ => {}
            });
            // Native menu accelerators keep privileged operations out of remote page scripts.
            let new = MenuItem::with_id(app, "new-tab", "New Tab", true, Some("CmdOrCtrl+T"))?;
            let close = MenuItem::with_id(app, "close-tab", "Close Tab", true, Some("CmdOrCtrl+W"))?;
            let next = MenuItem::with_id(app, "next-tab", "Next Tab", true, Some("Ctrl+Tab"))?;
            let previous = MenuItem::with_id(app, "previous-tab", "Previous Tab", true, Some("Ctrl+Shift+Tab"))?;
            let address = MenuItem::with_id(app, "focus-address", "Focus Address", true, Some("CmdOrCtrl+L"))?;
            let split = MenuItem::with_id(app, "split-view", "Toggle Split View", true, Some("CmdOrCtrl+Shift+D"))?;
            let tabs = Submenu::with_items(app, "Tabs", true, &[&new, &close, &next, &previous, &address, &split])?;
            // Preserve the standard editing shortcuts in WKWebView.
            let edit = Submenu::with_items(app, "Edit", true, &[
                &PredefinedMenuItem::undo(app, None)?, &PredefinedMenuItem::redo(app, None)?,
                &PredefinedMenuItem::cut(app, None)?, &PredefinedMenuItem::copy(app, None)?,
                &PredefinedMenuItem::paste(app, None)?, &PredefinedMenuItem::select_all(app, None)?,
            ])?;
            let app_menu = Submenu::with_items(app, "Perch", true, &[&PredefinedMenuItem::quit(app, None)?])?;
            app.set_menu(Menu::with_items(app, &[&app_menu, &edit, &tabs])?)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Perch", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&quit])?;
            let icon = Image::from_bytes(include_bytes!("../icons/tray.png"))?;
            TrayIconBuilder::with_id(TRAY_ID).icon(icon).icon_as_template(true).tooltip("Perch").menu(&menu)
                .show_menu_on_left_click(false).on_menu_event(|app, event| {
                    if event.id.as_ref() == "quit" { app.exit(0); }
                }).on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event { toggle_popover(tray.app_handle()); }
                }).build(app)?;
            if let Err(e) = app.global_shortcut().register(summon_shortcut()) { eprintln!("perch: could not register summon shortcut: {e}"); }
            Ok(())
        })
        .run(tauri::generate_context!()).expect("error while running tauri application");
}
