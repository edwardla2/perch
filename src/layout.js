// Pure toolbar state helpers. Native code remains the authority for pane bounds.
export function paneForTab(state, id) {
  if (!state?.right) return "";
  return id === state.left ? "left" : id === state.right ? "right" : "";
}
export function hasUnloadableTabs(state) {
  return Boolean(state?.tabs?.some(t => !t.unloaded && t.id !== state.left && t.id !== state.right));
}
export function clampRatio(value) {
  const n = Number(value ?? 50);
  return Number.isFinite(n) ? Math.max(25, Math.min(75, Math.round(n))) : 50;
}
export function stateChanged(previous, next) {
  return !previous || ["active", "left", "right", "ratio", "workspace_saved"].some(k => previous[k] !== next[k]) || JSON.stringify(previous.tabs) !== JSON.stringify(next.tabs);
}
