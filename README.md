# Perch

A minimal macOS menu-bar browser built with Tauri 2 and vanilla HTML/CSS/JS. One native window, a persistent browser toolbar, and a top-level WKWebView for each tab. No iframe, no UI framework, no new npm dependencies.

Click the tray icon or press **⌘⇧B** to summon Perch. The panel fills the visible screen work area without entering a separate macOS Space. Perch stays out of the Dock and hides when you click away.

## Run

```bash
npm install
npm test
npm run tauri dev
```

To build the unsigned macOS bundle:

```bash
npm run tauri build
```

The app starts hidden. Quit the previous instance before launching a new build to avoid a global shortcut conflict.

## Browser controls

- Type a URL, bare domain, or search query in the persistent address field or the launcher.
- Click **+** to open a tab, a tab title to switch, and **×** to close. Closing the last tab opens a fresh launcher. Up to 20 tabs are supported.
- Back, forward, reload, home, and hide are available from the toolbar. Ordinary HTTP(S) new-window requests from either visible pane open in new tabs in the originating pane.
- Each tab owns an independent live webview. Switching hides the old webview rather than reloading it, subject to WebKit's normal memory and background policies. Hiding the window preserves the tabs during the current app session.

| Key | Action |
| --- | --- |
| ⌘⇧B | Summon / dismiss globally |
| ⌘L | Focus address bar |
| ⌘T | New tab |
| ⌘W | Close active tab |
| Control+Tab / Control+Shift+Tab | Next / previous tab |
| ⌘R | Reload |
| ⌘[ / ⌘] | Back / forward |
| ⌘1–9 | Navigate current tab to a quick-switch bookmark |

Tab and address shortcuts use native menu accelerators, with a local-toolbar keyboard fallback. As Perch is an accessory app, verify native accelerator behavior when a remote page owns focus. The visible toolbar is the fallback. ⌘⇧R is not bound to hard reload.

## Configuration

- `src/navigation.js`: search engine and shared address/search resolver.
- `src/main.js`: launcher bookmarks.
- `src-tauri/src/lib.rs`: `SLOTS` bookmark hotkeys, `MAX_TABS`, `CHROME_HEIGHT`, summon shortcut, Safari user agent and fullscreen settings.
- `src/chrome.css`, `src/styles.css`: toolbar and launcher styling. Existing bundled Space Grotesk fonts are retained.

## Architecture and trust boundary

The original single-webview model is replaced with Tauri's desktop multiwebview API (`unstable` feature). The native parent window hosts a fixed-height bundled toolbar and a content view for each tab. Resizing and monitor scaling update the webview bounds. The Rust tab registry tracks the active tab and titles; native URLs feed the local toolbar. No page history is written by the tab manager; the one automatic record is the local per-site time described below. The explicit Layout > Save feature stores a local layout bookmark as described below.

Only the local `chrome` webview has the generated `allow-browser-action` permission. The command also verifies its actual webview label and local URL. Remote capabilities are not declared. Content tabs receive no app command permissions, and the toolbar refuses remote navigation and popups. The toolbar uses textContent for page-provided titles, not HTML. The app accepts only HTTP(S) addresses in the address bar; non-web inputs become searches. Native browser operations are not exposed through page scripts. The existing Safari user agent and HTML5 fullscreen tweak remain on content views.

## Performance update

Tab switching touches only the old and new webview; unchanged geometry is cached. The toolbar uses native navigation/title notifications plus a coalesced 1.5-second visible-only fallback. Hidden tabs remain live under WebKit’s normal policies. The release profile enables Thin LTO and strips debug information. See [BENCHMARKS.md](BENCHMARKS.md) for a no-terminal comparison protocol and results table. These changes are intended to reduce Perch overhead; no native speedup is claimed until measured.

## Native responsiveness and memory update

This update builds on the previous performance version. All existing app permissions and the WebKit engine configuration remain unchanged.

- **Memory** in the tab strip opens an explicit confirmation. Choosing Unload releases inactive content webviews while retaining their tab titles and current URLs in memory. Both visible panes stay live. Clicking an unloaded tab creates a fresh webview and reloads its URL. Unsaved inputs, page-local JavaScript state and back/forward history may be lost; this is never automatic. Cookies and normal shared website data remain subject to WebKit's existing behavior. Actual reclaimed memory depends on WebKit process reuse.
- **Stats** lists how long each site has been on screen in Perch, for today or the last 7 days. Only visible panes count, and nothing counts while Perch is hidden. Two sites in split view each get the time, while the total counts it once. It keeps site names and daily totals for 30 days, on this Mac only, and **Clear** forgets them. It is Perch's own count: it does not read or change macOS Screen Time, and the two can differ.
- Stats also shows the last native summon and tab-selection command durations, plus loaded content-tab count. These are native dispatch measurements, not end-to-end paint latency; the selection measurement can include webview recreation for an unloaded tab. No page contents or URLs are added to telemetry, and no measurement is sent to a server.
- The visible toolbar backs off from 1.5-second refreshes to six seconds after three unchanged snapshots. Native events trigger immediate refresh and reset the backoff. Same-document URL changes without a native notification may take up to six seconds to appear in the address bar. Polling remains off when hidden.
- Layout reads the window scale factor once rather than twice per pass. All prior performance changes remain.

This archive is the complete merged source tree, including previous updates and assets. No overlay is required. It is not a compiled application; build it on macOS when you have normal development access.

## Split view and workspace update

- Click **Split** or press **⌘⇧D** to show a second independent native webview alongside the current page. A background tab is selected if available; otherwise a blank tab is created. Toggle Split again to hide the right pane without closing its tab.
- Select the **L** or **R** toolbar control (or the corresponding tab) to target that pane. The address bar, navigation buttons, new tabs and native tab commands use the explicit toolbar target, not the last clicked webpage. Choosing a background tab replaces the targeted pane; selecting the other visible tab changes the target without moving either pane.
- Drag the width slider in the toolbar to adjust the left pane between 25% and 75%; native bounds are applied on release. There is no direct in-page draggable divider in this version. Both panes are side by side, not stacked vertically.
- **Layout > Save** records the current ordered tab addresses, visible panes and width ratio locally. It restores that snapshot next launch, with only one or two visible webviews loaded initially. Other saved tabs are created lazily when selected. It does not automatically record future browsing. **Forget** removes the saved layout without closing current tabs. Save again to replace it.
- Workspace files contain plain-text website origins and paths (which can themselves be sensitive). Query strings, fragments, credentials, page titles and form state are not saved. Some URLs therefore reopen a different page or require sign-in. This is not a browser history or session backup. No network telemetry is added. Ordinary WebKit cookies remain governed by its existing data store.
- Ordinary HTTP(S) new-window requests from either visible pane are routed to a new tab in that pane. Background and hidden-window popup requests are denied. Opener-dependent authentication, blank popup workflows, custom schemes and downloads are not newly implemented. **⌘Enter** in the address field opens its address in a new tab.
- Only visible webviews are resized on layout changes; inactive tabs remain hidden and are sized when selected. The existing Memory control excludes both visible panes. The existing native permissions are unchanged.

## Verification and limitations

`npm test` covers URL handling, refresh scheduling, pane state and per-site time. `cargo test` in `src-tauri` covers workspace files and what a tab may load. CI runs both on macOS, builds `Perch.app`, then launches and summons it with two pages that cannot load to check it stays up. Each run attaches the app it built (Apple Silicon and Intel, ad-hoc signed, not notarized). CI does not exercise the rest of the UI, so work through the checks below before a release. Tauri's multiwebview feature is unstable, so keep the versions in `Cargo.lock` pinned.

Manual checks:

1. Launch hidden, summon with tray and shortcut, hide by clicking away, and summon again.
2. Navigate to `github.com/edwardla2/perch`, then search ordinary words.
3. Open three tabs, switch repeatedly and confirm scroll/form state stays intact. Close a background tab, the active tab, and finally the last tab.
4. Verify the address bar tracks normal and SPA navigation, and back/forward/reload work.
5. Test keyboard shortcuts with focus in both the toolbar and a remote page; check copy/paste and select-all.
6. Verify toolbar and content sizing after maximize, display-scale changes, and fullscreen video.
7. Check that visited pages cannot invoke `browser_action` and cannot navigate the trusted toolbar.
8. Test ordinary links opening in new tabs and downloads. Popup-based OAuth that needs `window.opener`, `about:blank` popups and custom schemes are not supported by the new-window routing; use ordinary same-tab sign-in where possible.

9. Open three ordinary tabs, save any work, and click Memory > Unload. The active page must remain unchanged and the other two tabs should be styled as unloaded. Stats should report one loaded content tab. Select an unloaded tab and verify the URL reloads. Close unloaded tabs and close the last tab. Repeat memory unloading and restoration, including after changing displays. Check that the active page and the existing native command permission boundary are unchanged.
10. Check Stats before and after summoning, selecting a live tab and selecting an unloaded tab. Do not interpret the dispatch durations as paint times. Use Activity Monitor for actual RAM and CPU comparisons.

No automatic session restore, tab pinning, drag-reordering, hard reload, code signing or notarization in this patch. Explicit saved-layout restoration is supported; see below. The patch is macOS-oriented; Windows multiwebview threading is not supported or tested.

### Additional macOS acceptance checks

1. Open two ordinary HTTPS pages. Toggle Split; verify the first remains on the left, the second appears on the right, and each pane scrolls independently. Select L/R and verify navigation affects only the selected pane.
2. Drag the toolbar width slider to 25%, 50%, and 75%. Verify the panes remain inside the window and do not overlap. Test display changes and hide/summon with split active.
3. Open a third tab in each target pane; switch to a background tab; close either visible pane, close a background tab, and close the last remaining tab. Verify no blank or stale view covers the toolbar.
4. Test a normal same-tab link and a normal target-blank link from both panes (e.g. documentation). Verify hidden/background pages cannot spawn new tabs. Test the tab limit, unsupported schemes and trusted toolbar permissions.
5. Save a workspace containing 4 tabs and a 65/35 split. Quit and relaunch; verify the layout and only two loaded views. Activate saved background tabs, then toggle split off. Forget the layout, quit and verify a fresh launcher next time. Test malformed saved JSON in a development profile and verify a fresh launcher fallback.
6. Run Memory with both panes visible and one background tab. Confirm only the background page unloads. Compare dispatch timings and actual memory with the previous build on the same Mac. Test ordinary keyboard shortcuts and document any toolbar-target limitations.

## License

MIT — see [LICENSE](LICENSE). Bundled Space Grotesk is licensed under the SIL Open Font License 1.1 (see `src/fonts/OFL.txt`).
