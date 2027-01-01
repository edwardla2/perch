// Coalesce refresh requests. Never build up a queue of polling operations.
// The native window supplies visibility; document.hidden is an extra guard.
export function createRefreshController({ refresh, canRefresh, setTimer = setTimeout, clearTimer = clearTimeout, interval = 1500, idleInterval = interval }) {
  let timer = null;
  let scheduledDelay = null;
  let running = false;
  let dirty = false;
  let visible = false;
  let quietChecks = 0;
  function cancel() { if (timer !== null) { clearTimer(timer); timer = null; scheduledDelay = null; } }
  function schedule(delay = interval) {
    if (timer !== null && scheduledDelay === delay) return;
    cancel();
    if (visible) { scheduledDelay = delay; timer = setTimer(tick, delay); }
  }
  async function tick() {
    timer = null;
    scheduledDelay = null;
    if (!visible || running) return;
    if (!canRefresh()) { schedule(); return; }
    running = true;
    dirty = false;
    try {
      const changed = await refresh();
      quietChecks = changed === false && !dirty ? quietChecks + 1 : 0;
    } finally {
      running = false;
      if (visible) schedule(dirty ? 0 : quietChecks >= 3 ? idleInterval : interval);
    }
  }
  return {
    setVisible(next) {
      next = Boolean(next);
      if (visible === next) return;
      visible = next;
      if (!visible) { dirty = false; quietChecks = 0; cancel(); }
      else { this.request(); }
    },
    request() {
      if (!visible) return;
      quietChecks = 0;
      if (running) { dirty = true; return; }
      schedule(0);
    },
  };
}
