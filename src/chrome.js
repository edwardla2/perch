import { resolveInput } from "./navigation.js";
import { createRefreshController } from "./refresh.js";
import { createUsage, formatDuration, visibleSites } from "./usage.js";
import { paneForTab, hasUnloadableTabs, stateChanged, clampRatio } from "./layout.js";
const invoke = window.__TAURI__?.core?.invoke;
const tabs = document.querySelector("#tabs");
const address = document.querySelector("#address");
const status = document.querySelector("#status");
const newButton = document.querySelector("#new");
const memory = document.querySelector("#memory");
const perf = document.querySelector("#perf");
const addressForm = document.querySelector("#address-form");
const confirmation = document.querySelector("#confirm-unload");
const diagnostics = document.querySelector("#diagnostics");
const timings = document.querySelector("#timings");
const usageTotal = document.querySelector("#usage-total");
const usageSites = document.querySelector("#usage-sites");
const usageToday = document.querySelector("#usage-today");
const usageWeek = document.querySelector("#usage-week");
const splitButton = document.querySelector("#split");
const workspaceButton = document.querySelector("#workspace");
const workspacePanel = document.querySelector("#workspace-panel");
const workspaceNote = document.querySelector("#workspace-note");
const paneControls = document.querySelector("#pane-controls");
const leftButton = document.querySelector("#pane-left");
const rightButton = document.querySelector("#pane-right");
const ratioControl = document.querySelector("#split-ratio");
const forgetButton = document.querySelector("#forget-workspace");
const usage = createUsage({ storage: globalThis.localStorage });
let usageDays = 1;
let ratioDragging = false;
let panel = "address";
function showPanel(next) {
  panel = next;
  addressForm.hidden = next !== "address";
  confirmation.hidden = next !== "confirm";
  diagnostics.hidden = next !== "stats";
  perf.setAttribute("aria-pressed", String(next === "stats"));
  workspacePanel.hidden = next !== "workspace";
  workspaceButton.setAttribute("aria-pressed", String(next === "workspace"));
}
function displayMs(value) { return Number.isFinite(value) ? `${value.toFixed(2)} ms` : "—"; }
function renderDiagnostics(state) {
  const live = state.tabs.filter(tab => !tab.unloaded).length;
  const text = `Native dispatch only: summon ${displayMs(state.timings?.summon_ms)} · select ${displayMs(state.timings?.switch_ms)} · loaded ${live}/${state.tabs.length} (excludes toolbar)`;
  if (timings.textContent !== text) { timings.textContent = text; timings.title = text; }
  renderUsage();
}
function renderUsage() {
  const { total, sites } = usage.summary(usageDays);
  usageToday.setAttribute("aria-pressed", String(usageDays === 1));
  usageWeek.setAttribute("aria-pressed", String(usageDays === 7));
  usageTotal.textContent = formatDuration(total);
  usageSites.textContent = sites.map(([site, ms]) => `${site} ${formatDuration(ms)}`).join("  ·  ") || "No sites yet";
}

let current = null;
let editing = false;
let busy = false;
let queued = 0;
let pending = Promise.resolve();
const tabNodes = new Map();
let nativeVisible = false;
let visibilityRevision = 0;

function makeTab(tab) {
  const row = document.createElement("div");
  row.className = "tab";
  row.dataset.id = tab.id;
  const select = document.createElement("button");
  select.type = "button";
  select.className = "tab-title";
  select.addEventListener("click", () => act("select", tab.id));
  const close = document.createElement("button");
  close.type = "button";
  close.className = "close";
  close.textContent = "×";
  close.addEventListener("click", () => act("close", tab.id));
  row.append(select, close);
  return { row, select, close, title: null, url: null, active: null, unloaded: null };
}

function render(state) {
  const changedTab = current?.active !== state.active;
  current = state;
  const ids = new Set(state.tabs.map(tab => tab.id));
  for (const [id, node] of tabNodes) {
    if (!ids.has(id)) { node.row.remove(); tabNodes.delete(id); }
  }
  // Keep DOM identity, focus, and event handlers for unchanged tabs.
  state.tabs.forEach((tab, index) => {
    let node = tabNodes.get(tab.id);
    if (!node) { node = makeTab(tab); tabNodes.set(tab.id, node); }
    const active = tab.id === state.active;
    const pane = paneForTab(state, tab.id);
    if (node.row.dataset.pane !== pane) {
      node.row.dataset.pane = pane;
      node.row.classList.toggle("visible-pane", Boolean(pane));
    }
    const title = tab.title || "New tab";
    if (node.title !== title) {
      node.select.textContent = title;
      node.close.setAttribute("aria-label", `Close ${title}`);
      node.title = title;
    }
    if (node.unloaded !== Boolean(tab.unloaded)) {
      node.row.classList.toggle("unloaded", Boolean(tab.unloaded));
      node.unloaded = Boolean(tab.unloaded);
    }
    const tooltip = tab.unloaded ? `Unloaded; click to reload — ${tab.url || title}` : (tab.url || title);
    if (node.url !== tooltip) { node.select.title = tooltip; node.url = tooltip; }
    if (node.active !== active) {
      node.row.classList.toggle("active", active);
      if (active) node.select.setAttribute("aria-current", "page");
      else node.select.removeAttribute("aria-current");
      node.active = active;
    }
    if (tabs.children[index] !== node.row) tabs.insertBefore(node.row, tabs.children[index] || null);
  });
  if (changedTab) tabNodes.get(state.active)?.row.scrollIntoView({block: "nearest", inline: "nearest"});
  newButton.disabled = state.tabs.length >= state.limit;
  memory.disabled = !hasUnloadableTabs(state);
  splitButton.setAttribute("aria-pressed", String(Boolean(state.right)));
  paneControls.hidden = !state.right;
  leftButton.setAttribute("aria-pressed", String(state.active === state.left));
  rightButton.setAttribute("aria-pressed", String(state.active === state.right));
  if (!ratioDragging) ratioControl.value = clampRatio(state.ratio);
  forgetButton.disabled = !state.workspace_saved;
  if (memory.disabled && panel === "confirm") showPanel("address");
  if (panel === "stats") renderDiagnostics(state);
  const selected = state.tabs.find(tab => tab.id === state.active);
  if (changedTab) { editing = false; if (panel === "confirm") showPanel("address"); }
  const url = selected?.url || "";
  if (!editing && address.value !== url) address.value = url;
}

function act(action, value = null) {
  if (action === "state" && (busy || queued)) return Promise.resolve();
  queued++;
  pending = pending.then(async () => {
    queued--;
    return runAction(action, value);
  });
  return pending;
}

async function runAction(action, value) {
  if (!invoke) { status.textContent = "Open in Perch"; return; }
  busy = true;
  const revision = visibilityRevision;
  try {
    const state = await invoke("browser_action", { action, value });
    const changed = stateChanged(current, state);
    render(state);
    // A newer native show/hide notification beats an in-flight snapshot.
    if (revision === visibilityRevision) setVisible(state.visible);
    usage.track(onScreen() ? visibleSites(state) : []);
    if (panel === "stats") renderUsage();
    if (action !== "state") status.textContent = "";
    if (action === "save-workspace") workspaceNote.textContent = "Saved for next launch. Queries and fragments omitted; page state not saved.";
    if (action === "forget-workspace") workspaceNote.textContent = "Saved layout forgotten. Open tabs remain unchanged.";
    if (action === "new" || action === "address") window.perchFocusAddress();
    return changed;
  } catch (e) {
    if (action !== "state") showPanel("address");
    status.textContent = String(e);
    status.title = String(e);
    return true;
  } finally { busy = false; }
}

const refresh = createRefreshController({
  refresh: () => act("state"),
  canRefresh: () => !document.hidden && !busy && queued === 0,
  idleInterval: 6000,
});
function onScreen() { return nativeVisible && !document.hidden; }
function setVisible(visible) {
  nativeVisible = Boolean(visible);
  if (!onScreen()) usage.track([]);
  if (!nativeVisible && (panel === "confirm" || panel === "workspace")) showPanel("address");
  refresh.setVisible(onScreen());
}
window.perchSetVisible = visible => { visibilityRevision++; setVisible(visible); };
window.perchRefresh = () => refresh.request();
document.addEventListener("visibilitychange", () => setVisible(nativeVisible));

window.perchFocusAddress = () => { showPanel("address"); address.focus(); address.select(); };
splitButton.addEventListener("click", () => act("split"));
leftButton.addEventListener("click", () => current?.left && act("select", current.left));
rightButton.addEventListener("click", () => current?.right && act("select", current.right));
ratioControl.addEventListener("pointerdown", () => { ratioDragging = true; });
ratioControl.addEventListener("change", () => { ratioDragging = false; act("ratio", String(clampRatio(ratioControl.value))); });
ratioControl.addEventListener("pointercancel", () => { ratioDragging = false; ratioControl.value = clampRatio(current?.ratio); });
ratioControl.addEventListener("pointerup", () => { ratioDragging = false; });
workspaceButton.addEventListener("click", () => showPanel(panel === "workspace" ? "address" : "workspace"));
document.querySelector("#cancel-workspace").addEventListener("click", () => showPanel("address"));
document.querySelector("#save-workspace").addEventListener("click", () => act("save-workspace"));
forgetButton.addEventListener("click", () => act("forget-workspace"));
memory.addEventListener("click", () => showPanel(panel === "confirm" ? "address" : "confirm"));
document.querySelector("#cancel-memory").addEventListener("click", () => showPanel("address"));
document.querySelector("#confirm-memory").addEventListener("click", () => { showPanel("address"); act("unload-background"); });
perf.addEventListener("click", () => {
  showPanel(panel === "stats" ? "address" : "stats");
  if (panel === "stats" && current) renderDiagnostics(current);
  refresh.request();
});
usageToday.addEventListener("click", () => { usageDays = 1; renderUsage(); });
usageWeek.addEventListener("click", () => { usageDays = 7; renderUsage(); });
document.querySelector("#usage-clear").addEventListener("click", () => { usage.clear(); renderUsage(); });
address.addEventListener("input", () => { editing = true; });
address.addEventListener("blur", () => { editing = false; });
address.addEventListener("keydown", event => {
  if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
    event.preventDefault();
    const url = resolveInput(address.value);
    if (url) { editing = false; act("new-url", url); }
    return;
  }
  if (event.key === "Escape") {
    editing = false;
    address.value = current?.tabs.find(t => t.id === current.active)?.url || "";
    address.select();
    event.stopPropagation();
  }
});
document.querySelector("#address-form").addEventListener("submit", event => {
  event.preventDefault();
  const url = resolveInput(address.value);
  if (url) { editing = false; act("navigate", url); }
});
newButton.addEventListener("click", () => act("new"));
document.querySelector("#hide").addEventListener("click", () => act("hide"));
document.querySelectorAll("[data-action]").forEach(button => button.addEventListener("click", () => act(button.dataset.action)));
// Fallback when the local toolbar has keyboard focus. Native menu accelerators
// cover focused content tabs without granting external pages IPC permissions.
window.addEventListener("keydown", event => {
  if (event.defaultPrevented || event.repeat) return;
  let action;
  if (event.ctrlKey && !event.metaKey && event.key === "Tab") action = event.shiftKey ? "previous" : "next";
  if (event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey) {
    action = ({t:"new", w:"close-active", l:"address", r:"reload", "[":"back", "]":"forward"})[event.key.toLowerCase()] || action;
  }
  if (event.metaKey && event.shiftKey && !event.ctrlKey && !event.altKey && event.key.toLowerCase() === "d") action = "split";
  if (action) { event.preventDefault(); act(action); }
});
act("state");
// Native events update normal navigation and title changes; a slow visible-only
// fallback catches same-document/SPA URL changes.
window.addEventListener("focus", () => refresh.request());
