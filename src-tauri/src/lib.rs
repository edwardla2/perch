//! Perch — a macOS menu-bar web launcher.
//!
//! One window, one webview. The launcher is a local page; typing a query navigates
//! that *same* webview to Google via a top-level navigation, which turns it into a
//! browser. Nothing is loaded in an iframe on purpose: Google and most other sites
//! send `X-Frame-Options`/`frame-ancestors` and would render blank. Top-level
//! navigation is not subject to those headers.
//!
//! The window is created here in `setup()` rather than declared in tauri.conf.json
//! so that it can carry an initialization script and be positioned under the tray.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{
    image::Image,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, Runtime, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

const WINDOW_LABEL: &str = "main";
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
}

/// Absolute URL of the launcher page.
///
/// `tauri dev` serves the frontend from a dev server, a bundled app serves it from
/// the custom protocol. The injected script needs the absolute URL so that ⌘L can
/// navigate home from an external origin like google.com, where a relative path
/// would resolve against that origin instead.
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
/// This is the only way back to the launcher once the webview has navigated to an
/// external site, so it deliberately carries no Tauri IPC dependency — it works on
/// google.com exactly as it does on the local page.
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

  // ⌘1-9 are hotkey bookmarks, NOT tabs: switching navigates this single webview and
  // the destination reloads from scratch. There are no live background pages, and
  // nothing retains scroll position or form state across a switch.
  window.__SLOTS = {slots};

  function atHome() {{
    try {{
      var home = new URL(window.__HOME);
      return location.protocol === home.protocol && location.host === home.host;
    }} catch (err) {{
      return false;
    }}
  }}

  // Capture phase (third arg `true`) plus preventDefault on every match. A
  // bubble-phase listener is eaten by any site that calls stopPropagation on
  // keydown — which is exactly the kind of page these keys need to work on.
  window.addEventListener("keydown", function (e) {{
    if (!e.metaKey || e.ctrlKey || e.altKey) return;

    var key = e.key;
    var letter = key.length === 1 ? key.toLowerCase() : key;

    // ⌘L — back to the launcher.
    if (letter === "l" && !e.shiftKey) {{
      e.preventDefault();
      e.stopPropagation();
      if (atHome()) {{
        window.dispatchEvent(new Event("perch:home"));
      }} else {{
        window.location.href = window.__HOME;
      }}
      return;
    }}

    // ⌘R — ordinary reload. ⌘⇧R is deliberately left alone: injected JS has no
    // cache-bypassing hard reload, so binding it would silently lie.
    if (letter === "r" && !e.shiftKey) {{
      e.preventDefault();
      e.stopPropagation();
      location.reload();
      return;
    }}

    if (key === "[") {{
      e.preventDefault();
      e.stopPropagation();
      history.back();
      return;
    }}

    if (key === "]") {{
      e.preventDefault();
      e.stopPropagation();
      history.forward();
      return;
    }}

    // ⌘1-9 — quick switch. An empty or missing slot falls through untouched so the
    // page keeps whatever it binds that key to.
    if (key >= "1" && key <= "9") {{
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
fn enable_element_fullscreen<R: Runtime>(window: &WebviewWindow<R>) {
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
fn log_effective_user_agent<R: Runtime>(window: &WebviewWindow<R>, url: String) {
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

/// Grow the popover to fill the screen work area — everything below the menu bar
/// and clear of the Dock.
///
/// This is `maximize()`, not `set_fullscreen()`: fullscreen would animate the window
/// into its own Space, which breaks summon/hide-on-blur toggling.
///
/// Because the window is borderless and non-resizable, its style mask carries
/// neither `Titled` nor `Resizable`, so tao skips the native `zoom:` path and sets
/// the frame straight to `NSScreen::visibleFrame`. That is precisely the wanted
/// behaviour — but it does depend on those two window flags, so a later change to
/// `decorations` or `resizable` would silently switch this to native zoom.
///
/// Safe to repeat: tao no-ops when the window is already zoomed, and the
/// `is_maximized` check avoids the round trip entirely.
fn ensure_maximized<R: Runtime>(window: &WebviewWindow<R>) {
    if window.is_maximized().unwrap_or(false) {
        return;
    }
    let _ = window.maximize();
}

/// Resize while still hidden, then reveal, so the old size is never painted.
fn show_popover<R: Runtime>(window: &WebviewWindow<R>) {
    ensure_maximized(window);
    let _ = window.show();
    let _ = window.set_focus();
}

/// Show the popover if hidden, hide it if shown.
///
/// The page is never reloaded, so summoning the app again returns to whatever was
/// last on screen.
fn toggle_popover<R: Runtime>(app: &AppHandle<R>) {
    let Some(window) = app.get_webview_window(WINDOW_LABEL) else {
        return;
    };

    if window.is_visible().unwrap_or(false) {
        let _ = window.hide();
        return;
    }

    if let Some(state) = app.try_state::<Popover>() {
        if let Ok(mut last_auto_hide) = state.last_auto_hide.lock() {
            let swallowed = last_auto_hide.is_some_and(|at| at.elapsed() < REOPEN_GUARD);
            *last_auto_hide = None;
            if swallowed {
                return;
            }
        }
    }

    show_popover(&window);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state == ShortcutState::Pressed && shortcut == &summon_shortcut() {
                        toggle_popover(app);
                    }
                })
                .build(),
        )
        .manage(Popover::default())
        .setup(|app| {
            // Accessory: no Dock icon and no entry in the app switcher.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let home = launcher_url(app.handle());
            let window = WebviewWindowBuilder::new(
                app,
                WINDOW_LABEL,
                WebviewUrl::App("index.html".into()),
            )
            .title("Perch")
            .user_agent(USER_AGENT)
            .inner_size(WINDOW_WIDTH, WINDOW_HEIGHT)
            .resizable(false)
            .decorations(false)
            .always_on_top(true)
            .visible(false)
            .skip_taskbar(true)
            .shadow(true)
            .initialization_script(init_script(&home))
            .on_page_load(|_window, _payload| {
                #[cfg(all(target_os = "macos", debug_assertions))]
                if matches!(_payload.event(), tauri::webview::PageLoadEvent::Finished) {
                    log_effective_user_agent(&_window, _payload.url().to_string());
                }
            })
            .build()?;

            // HTML5 element fullscreen is off by default in WKWebView and there is no
            // builder flag for it, so it has to be set on the native handle once the
            // webview exists.
            #[cfg(target_os = "macos")]
            enable_element_fullscreen(&window);

            // Size to the work area now, at launch, while the window is still hidden
            // and long before any summon. `maximize()` defers the frame change onto
            // the main dispatch queue, so doing it only on the show path reveals the
            // window at its old size for a runloop turn before it grows. The call on
            // the show path stays as an idempotent safety net.
            ensure_maximized(&window);

            // The ⌘L target is derived from config, so assert it against the page the
            // webview actually loaded — a mismatch would send ⌘L somewhere that does
            // not exist, and only shows up when returning from an external site.
            #[cfg(debug_assertions)]
            {
                eprintln!("perch: launcher (⌘L) -> {home}");
                if let (Ok(loaded), Ok(expected)) = (window.url(), home.parse::<tauri::Url>()) {
                    if loaded.scheme() != expected.scheme()
                        || loaded.host_str() != expected.host_str()
                        || loaded.port() != expected.port()
                    {
                        eprintln!("perch: WARNING loaded {loaded}, but ⌘L points at {home}");
                    }
                }
            }

            // Behave like a real popover: dismiss as soon as focus goes elsewhere.
            {
                let handle = app.handle().clone();
                let popover = window.clone();
                window.on_window_event(move |event| {
                    let WindowEvent::Focused(false) = event else {
                        return;
                    };

                    // Opening devtools steals focus; auto-hiding then would make the
                    // popover impossible to inspect during development.
                    #[cfg(debug_assertions)]
                    if popover.is_devtools_open() {
                        return;
                    }

                    if let Some(state) = handle.try_state::<Popover>() {
                        if let Ok(mut last_auto_hide) = state.last_auto_hide.lock() {
                            *last_auto_hide = Some(Instant::now());
                        }
                    }
                    let _ = popover.hide();
                });
            }

            // Right-click menu, so there is a way to quit without a terminal.
            let quit = MenuItem::with_id(app, "quit", "Quit Perch", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&quit])?;

            // Monochrome template image: macOS recolours it for light/dark menu bars.
            let icon = Image::from_bytes(include_bytes!("../icons/tray.png"))?;
            TrayIconBuilder::with_id(TRAY_ID)
                .icon(icon)
                .icon_as_template(true)
                .tooltip("Perch")
                .menu(&menu)
                // Attaching a menu makes left click open it by default on macOS, which
                // would swallow the toggle. This routes the menu to right click only and
                // leaves left click firing `on_tray_icon_event` below, untouched.
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| {
                    if event.id.as_ref() == "quit" {
                        app.exit(0);
                    }
                })
                .on_tray_icon_event(|tray, event| {
                    // The click rect is no longer read: the popover fills the screen
                    // work area rather than being anchored under the icon.
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        toggle_popover(tray.app_handle());
                    }
                })
                .build(app)?;

            if let Err(err) = app.global_shortcut().register(summon_shortcut()) {
                // Another app owning the hotkey should not take Perch down with it —
                // the tray icon still works.
                eprintln!(
                    "perch: could not register the summon hotkey ({err}). \
                     It is probably taken by another app; rebind it in \
                     `summon_shortcut()` in src-tauri/src/lib.rs."
                );
            }

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
