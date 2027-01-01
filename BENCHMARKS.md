# Perch performance test protocol — macOS, no terminal required

Use the same MacBook Air M4, macOS version, power mode, pages, and network for every comparison. Close other apps when practical; do not change security or parental-control settings. Record the app/browser version and number of tabs. Test installed release builds, not Tauri dev mode. Run the current Perch build now and repeat after installing the optimized version. The ZIP is source code, not a compiled application.

## Web-app responsiveness

1. Open https://browserbench.org/Speedometer3.1/ in Perch.
2. Close unrelated tabs. Run three times, with a short cool-down between runs. Record each result and take the median.
3. Repeat in Safari and Chrome on the same Mac (if available). Higher scores are better. The reported initial Perch score of 48.5 is one baseline, not a three-run median.

This benchmarks web-app responsiveness, not time to open Perch, memory, or page-load times. WebKit and OS versions can influence the results. Do not compare scores from different hardware or benchmark versions as if they were controlled results.

## Memory and CPU

1. Open Activity Monitor using Spotlight, select View > All Processes (or All Processes, Hierarchically if available), and use the Memory tab. Record Perch and its attributable WebKit WebContent, Networking, and GPU processes, when identifiable. Do not sum unrelated system WebKit processes; if they cannot be attributed, report Perch's main process separately and mark totals unavailable. Summed process memory is an approximation because shared resources can be counted more than once.
2. Record memory after a fresh launch with one page (e.g. example.com), then with three identical pages in each browser. Wait 60 seconds before recording. Repeat with Perch hidden versus visible, and use the same condition for other browsers where possible.
3. Select the CPU tab and note % CPU for the main app and identifiable helper processes every five seconds for 30 seconds. Record the median of those readings; one logical CPU core is 100% in Activity Monitor. Avoid scrolling, video playback or downloads during this test.
4. Repeat three times and keep the raw observations. Do not use the system-wide memory-pressure graph as an application-specific RAM reading.

## Warm summon, cold launch, and tab switching

Use a phone camera at 120 or 240 fps if available, framing the keyboard and screen together. Alternatively use macOS screen recording (Cmd+Shift+5) for visible tray-click or tab-click-to-paint timing. Screen recording alone does not show a keyboard shortcut's physical press, so it cannot establish exact shortcut-to-paint latency. Recording can also add overhead; use identical capture conditions for all tests.

- Warm summon: pre-load a lightweight page, hide Perch, wait two seconds, press Cmd+Shift+B or click the tray icon, and count frames from the visible input event to the first fully displayed window. Repeat ten times. Check that typing/scrolling responds after the window appears; first paint is only a proxy for interactive latency.
- Tab switching: pre-load three static pages, switch by clicking the tab, and count frames until the next page is visible. Repeat ten times. In the original single-tab version record N/A.
- Cold launch: quit Perch from its tray menu, then launch from Spotlight. Count frames from pressing Return to the tray icon becoming visible. Because Perch starts hidden, separately measure the first summon after launch. For Safari/Chrome, use Return to first visible window, and label the different endpoints rather than claiming a direct speed ratio.

Conversion: elapsed milliseconds = elapsed frames x 1000 / actual recording frame rate. At 120 fps each frame is 8.33 ms; at 240 fps it is 4.17 ms. At 60 fps it is 16.67 ms. Use the actual recording frame rate rather than assuming it. Measure the original and optimized version identically. Report median and optionally min/max. Never round the measurement to more precision than the recording allows.

| Metric | Current Perch | Optimized Perch | Safari | Chrome |
|---|---:|---:|---:|---:|
| Speedometer 3.1 median | | | | |
| Main-process memory, one page (MB) | | | | |
| Attributable total memory, one page (MB) | | | | |
| Attributable total memory, three tabs (MB) | | | | |
| Idle CPU, visible (%) | | | | |
| Idle CPU, hidden/minimized (%) | | | | |
| Warm reveal to paint (ms) | | | | |
| Cold launch to tray icon/window (ms) | | | | |
| Tab switch to paint (ms) | | | | |

## What changed in the optimized build

- Tab switching no longer sends hide commands to every inactive tab; it only touches the old and new views.
- Cached geometry skips redundant child resizing when window size/scale are unchanged.
- Native title and page-load callbacks notify the bundled toolbar. Only the active URL is queried for state refreshes. Background URL changes are caught on selection if they are same-document changes.
- Visible-only fallback refreshes run every 1.5 seconds after the previous refresh; events are coalesced, and hidden-window notifications cancel scheduled refreshes. WebKit may still run background pages according to its own policies.
- The tab strip updates individual changed nodes instead of recreating every tab, and fonts no longer block initial text rendering.
- Thin LTO, one codegen unit, and debug-information stripping are enabled for Rust release builds. They may increase compilation time. They do not optimize Apple's WebKit engine.
- No forced tab suspension, page-script suppression, security-policy changes, or WebKit engine modifications. Keeping live webviews preserves normal page state, but memory use still depends on the content.

Native build and runtime benchmarks are not verified in the Linux editing environment. Run the README manual checks on macOS before drawing conclusions.

## Native update: built-in Stats and Memory controls

Once the new version is compiled and installed, click **Stats** in the tab strip. Hide and summon Perch using its normal shortcut or menu-bar icon, then read `summon`. Select another already loaded tab and read `select`. These numbers are native command dispatch times measured with Rust's monotonic `Instant`, not time-to-paint or keyboard-to-interactive latency. A selection of an unloaded tab also includes creating a new webview, but not network load completion. For a useful comparison repeat each action ten times and record the median; use a camera for true visible latency.

To compare memory, open the same three pages, record attributable memory using Activity Monitor, then click **Memory > Unload** only after saving any work in the background tabs. Wait 60 seconds and record memory again. Stats should show one loaded content tab out of three. Selecting a discarded tab reloads the page. WebKit may retain shared processes or caches, so a reduction is not guaranteed. The update does not automatically discard tabs.

Web benchmarks: run Speedometer 3.1 and the full JetStream 3 suite using their default parameters on the same Mac. A single workload or run with non-standard parameters is not comparable with a complete suite. Current user-reported baseline: Speedometer 48.5; JetStream score 318.04 reported, full-suite status not independently verified. Record the overall benchmark score, not a subtest. Run three times per browser under the same conditions. Do not infer a rendering speedup from the native optimization.

## Split-view comparison

After installing the new macOS build, run the same synthetic dashboard benchmark in one pane, then open the same local test in each pane and run both. Record refresh rate, p95 frame gap, CPU and total resident memory (including WebKit helper processes), and keep the Mac's power state and window dimensions consistent. The previous dual-pane benchmark simulates two tables in one document; it is not a native two-webview measurement. The Stats control still measures command dispatch only. No native performance improvement is established by the JavaScript tests.
