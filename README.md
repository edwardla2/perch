# Perch

A minimal macOS menu-bar web launcher, built with Tauri 2 and vanilla HTML/CSS/JS —
one window, one webview, no framework and no UI dependencies.

Click the tray icon (or hit ⌘⇧B) and a navy panel
fills the screen: a search field, ⌘1-9 quick-switch destinations, and bookmarks. Type
and press Enter and the same window becomes a browser on the Google results page.

The panel covers the screen work area — everything below the menu bar and clear of
the Dock. It is a maximized window, not macOS fullscreen, so it never animates into
its own Space and summon/dismiss stays instant.

No Dock icon, no app-switcher entry.

## Run it

```bash
npm install
npm run tauri dev
```

The window starts hidden — that is correct. Click the tray icon in the menu bar to
summon it, or press **⌘⇧B**.

To build a real app bundle (unsigned, fine for local use):

```bash
npm run tauri build
# → src-tauri/target/release/bundle/macos/Perch.app
```

Gatekeeper will complain the first time an unsigned build is opened: right-click the
`.app` → Open.

## Keys

| Key | Does |
| --- | --- |
| ⌘⇧B | Summon / dismiss, from anywhere in the system |
| ⌘L | Back to the launcher |
| ⌘R | Reload |
| ⌘[ / ⌘] | History back / forward |
| ⌘1–9 | Jump to a quick-switch destination |
| Enter | Search |

All of these work on google.com and everywhere else, because they are installed by an
initialization script that Tauri re-runs on every top-level navigation, not by the
launcher page. They are registered on a single capture-phase listener with
`preventDefault`, so a site that calls `stopPropagation` on keydown cannot eat them —
which matters precisely on the heavyweight pages where you need them most.

**⌘1–9 are hotkey bookmarks, not tabs.** Switching navigates the one webview and the
destination reloads; there are no live background pages, and nothing keeps scroll
position or form state across a switch.

**⌘⇧R is deliberately unbound.** Injected JavaScript has no cache-bypassing hard
reload — `location.reload()` is an ordinary reload — so binding it would silently
promise something it cannot do. A real hard reload would need IPC.

## Where to change things

**Bookmarks and search engine** — `src/main.js`, top of the file:

```js
const SEARCH = { name: "Google", url: "https://www.google.com/search?q=" };
const BOOKMARKS = [{ name: "GitHub", url: "https://github.com" }, ...];
```

The query is appended URL-encoded, so any `?q=`-style engine drops in:
DuckDuckGo `https://duckduckgo.com/?q=`, Kagi `https://kagi.com/search?q=`.
`name` shows in the top-right of the launcher.

**⌘1–9 destinations** — `src-tauri/src/lib.rs`, the `SLOTS` const:

```rust
const SLOTS: &[(&str, &str)] = &[
    ("Google", "https://www.google.com"),
    ("Gmail", "https://mail.google.com"),
    // ... up to 9
];
```

Defined once in Rust, injected into the init script as `window.__SLOTS`, and read
from there by the launcher page to draw the visible row — so the hotkeys and the row
can never disagree. Fewer than 9 entries is fine; unbound digits pass straight
through to the page. Do not add slots in `src/main.js`; it only renders what it is
given.

**The summon hotkey** — `src-tauri/src/lib.rs`, `summon_shortcut()`:

```rust
Shortcut::new(Some(Modifiers::SUPER | Modifiers::SHIFT), Code::KeyB)
```

`SUPER` is ⌘ on macOS. Combine with `Modifiers::ALT` / `CONTROL`, and pick any
[`Code`](https://docs.rs/global-hotkey/latest/global_hotkey/hotkey/enum.Code.html).
⌘⇧B is easy to collide with — if another app already owns it, Perch logs a warning
on startup and keeps working from the tray icon rather than failing to launch.

**Window size** — the panel is maximized to the screen work area, so
`WINDOW_WIDTH` / `WINDOW_HEIGHT` in `src-tauri/src/lib.rs` are only the pre-show size
and are never painted. To go back to a small popover under the tray icon, drop
`ensure_maximized` and position from the tray rect on the `TrayIconEvent::Click`
event. The content column is capped at `max-width: 760px` in `src/styles.css` so the
Swiss layout does not stretch across a wide display.

**Colours and type** — `src/styles.css`, the `:root` block. Space Grotesk is bundled
in `src/fonts/`, so it paints offline with no Google Fonts request at runtime.

## How it works, and why

Three constraints drove the design:

**Single webview.** The `unstable` multiwebview feature is not enabled. One window,
one webview, which is why the launcher and the pages you browse are the same surface.

**No iframes.** Google and most other sites send `X-Frame-Options`/`frame-ancestors`
and render blank in a frame. Every navigation here is top-level (`location.href`),
which those headers do not apply to.

**The window is built in Rust**, in `setup()` rather than declared in
`tauri.conf.json`, because it needs an initialization script attached at build time
and its size and visibility driven from the tray and hotkey handlers.

A few details that are less obvious:

- **Getting home.** The ⌘L target has to be an absolute URL, since a relative path on
  google.com resolves against google.com. Dev and production differ
  (`http://127.0.0.1:1430/` vs `tauri://localhost`), so Rust derives the right one and
  injects it into the script as `window.__HOME`. A debug-build assertion compares it
  against the URL the webview actually loaded and warns on mismatch.
- **Maximize happens at launch, not on show.** `maximize()` defers the frame change
  onto the main dispatch queue, so calling it on the show path reveals the window at
  its old size for a runloop turn before it grows. It runs once at startup while the
  window is still hidden; the show path keeps an idempotent `ensure_maximized` as a
  safety net. Hiding does not unmaximize, so repeat summons are no-ops.
- **Why maximize lands on the work area.** The window is borderless and
  non-resizable, so its style mask carries neither `Titled` nor `Resizable`, and tao
  skips the native `zoom:` path in favour of setting the frame to
  `NSScreen::visibleFrame`. Flipping `decorations` or `resizable` would silently
  switch it back to native zoom.
- **State is never reset.** Toggling hides and shows the window, it does not reload,
  so summoning Perch again returns you to whatever page you left.
- **The re-open guard.** Clicking the tray icon moves focus to the menu bar, so the
  popover has already auto-hidden by the time the click handler runs. Without a guard
  the click would immediately re-show it and it could never be dismissed from the
  tray. Show requests within 250ms of an auto-hide (`REOPEN_GUARD`) are swallowed.
- **Devtools.** In debug builds the popover will not auto-hide while devtools is open,
  otherwise it would vanish the moment you tried to inspect it.
- **Staying out of the Dock.** `LSUIElement` is not one of the keys tauri-bundler
  generates, and there is no `tauri.conf.json` setting for it — `bundle > macOS`
  rejects unknown fields. The supported route is a partial `Info.plist` merged into
  the generated one, which the bundler picks up automatically from beside
  `tauri.conf.json`; `src-tauri/Info.plist` holds that one key. It applies to bundled
  builds only, so `tauri dev` still shows a Dock icon — the runtime equivalent, if
  that ever matters, is `set_activation_policy(ActivationPolicy::Accessory)`.
- **No IPC.** Search and bookmarks are plain navigations, so the capability in
  `src-tauri/capabilities/default.json` grants nothing beyond `core:default` and the
  frontend never touches the Tauri API. Pages you browse cannot call into Rust.

## Not done

- Escape does not dismiss the popover. That needs IPC (`core:window` `allow-hide`)
  and a `window.__TAURI__` call from the launcher page, which is the one thing that
  would pull the frontend into the Tauri API. Easy to add if you want it.
- Typing a bare URL searches for it rather than navigating to it.
- No code signing or notarization.

## License

MIT — see [LICENSE](LICENSE).

Bundled Space Grotesk is licensed separately under the SIL Open Font License 1.1;
see [src/fonts/OFL.txt](src/fonts/OFL.txt).
