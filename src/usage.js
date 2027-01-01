// Local per-site time: how long each site has been on screen in Perch, by day.
// Stored only in the toolbar's own localStorage; only site names are kept.
const KEY = "perch-usage-v1";
const KEEP_DAYS = 30;
// Snapshots arrive every few seconds. A longer gap means the Mac slept or the
// toolbar was suspended, so do not count all of it.
const MAX_GAP_MS = 60_000;

export function siteOf(url) {
  try {
    const { protocol, hostname } = new URL(url);
    return protocol === "http:" || protocol === "https:" ? hostname.replace(/^www\./, "") : null;
  } catch { return null; }
}

/** Sites in the visible panes. The same site in both panes counts once. */
export function visibleSites(state) {
  const urls = [state.left, state.right].map(id => id && state.tabs.find(tab => tab.id === id)?.url);
  return [...new Set(urls.map(siteOf).filter(Boolean))];
}

export function formatDuration(ms) {
  const minutes = Math.floor(ms / 60_000);
  if (minutes < 1) return ms > 0 ? "<1m" : "0m";
  return minutes < 60 ? `${minutes}m` : `${Math.floor(minutes / 60)}h ${minutes % 60}m`;
}

function dayKey(date) {
  return [date.getFullYear(), date.getMonth() + 1, date.getDate()].map(n => String(n).padStart(2, "0")).join("-");
}

function load(storage) {
  const days = new Map();
  try {
    for (const [day, entry] of Object.entries(JSON.parse(storage.getItem(KEY)) ?? {})) {
      const sites = Object.entries(entry.sites).filter(([, ms]) => Number.isFinite(ms) && ms > 0);
      if (/^\d{4}-\d\d-\d\d$/.test(day) && Number.isFinite(entry.total)) days.set(day, { total: entry.total, sites: new Map(sites) });
    }
  } catch { days.clear(); /* unreadable or unavailable: start empty */ }
  return days;
}

export function createUsage({ storage, now = Date.now }) {
  const days = load(storage);
  let current = [];
  let since = now();

  function save() {
    for (const day of [...days.keys()].sort().slice(0, -KEEP_DAYS)) days.delete(day);
    const data = Object.fromEntries([...days].map(([day, { total, sites }]) => [day, { total, sites: Object.fromEntries(sites) }]));
    try { storage.setItem(KEY, JSON.stringify(data)); } catch { /* keep counting in memory */ }
  }

  return {
    /** Credit the time since the last call to the sites shown then, and start timing these. */
    track(sites) {
      const at = now();
      const elapsed = Math.min(at - since, MAX_GAP_MS);
      if (current.length && elapsed > 0) {
        const key = dayKey(new Date(at));
        const day = days.get(key) ?? { total: 0, sites: new Map() };
        day.total += elapsed;
        for (const site of current) day.sites.set(site, (day.sites.get(site) ?? 0) + elapsed);
        days.set(key, day);
        save();
      }
      current = sites;
      since = at;
    },
    /** Totals for the last `count` calendar days including today, busiest site first. */
    summary(count) {
      const first = new Date(now());
      first.setDate(first.getDate() - count + 1);
      let total = 0;
      const sites = new Map();
      for (const [key, day] of days) {
        if (key < dayKey(first)) continue;
        total += day.total;
        for (const [site, ms] of day.sites) sites.set(site, (sites.get(site) ?? 0) + ms);
      }
      return { total, sites: [...sites].sort((a, b) => b[1] - a[1]) };
    },
    clear() { days.clear(); since = now(); save(); },
  };
}
