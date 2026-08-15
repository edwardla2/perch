// Perch launcher.
//
// Everything here is plain top-level navigation: setting location.href turns this
// same webview into a browser. That is deliberate — loading Google (or most sites)
// in an <iframe> renders blank because of X-Frame-Options, and top-level navigation
// is not subject to it. No Tauri IPC is involved.

// --- configuration ---------------------------------------------------------

/** Search engine. Swap the query URL to change engines (see README). */
const SEARCH = {
  name: "Google",
  url: "https://www.google.com/search?q=",
};

/** Bookmarks shown under the search field. Edit freely. */
const BOOKMARKS = [
  { name: "GitHub", url: "https://github.com" },
  { name: "Hacker News", url: "https://news.ycombinator.com" },
  { name: "Claude", url: "https://claude.ai" },
  { name: "Gmail", url: "https://mail.google.com" },
  { name: "Calendar", url: "https://calendar.google.com" },
  { name: "Vercel", url: "https://vercel.com/dashboard" },
  { name: "Supabase", url: "https://supabase.com/dashboard" },
  { name: "Linear", url: "https://linear.app" },
];

// --- rendering -------------------------------------------------------------

const form = document.getElementById("search-form");
const input = document.getElementById("search-input");
const grid = document.getElementById("bookmark-grid");

document.getElementById("engine-label").textContent = SEARCH.name;

function hostOf(url) {
  try {
    return new URL(url).host.replace(/^www\./, "");
  } catch (err) {
    return url;
  }
}

function navigate(url) {
  // Top-level navigation: this window becomes the page. ⌘L returns here.
  window.location.href = url;
}

for (const bookmark of BOOKMARKS) {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "bookmark";

  const name = document.createElement("span");
  name.className = "name";
  name.textContent = bookmark.name;

  const host = document.createElement("span");
  host.className = "host";
  host.textContent = hostOf(bookmark.url);

  button.append(name, host);
  button.addEventListener("click", () => navigate(bookmark.url));
  grid.append(button);
}

// --- quick switch (⌘1-9) ---------------------------------------------------

// The slot list comes from the injected init script as window.__SLOTS, so this row
// and the ⌘1-9 hotkeys are guaranteed to be the same list. Edit it in
// src-tauri/src/lib.rs (`SLOTS`), not here. Outside the app (plain browser, no
// injection) there are no slots and the row is simply absent.
const slots = Array.isArray(window.__SLOTS) ? window.__SLOTS : [];
const slotRow = document.getElementById("slot-row");

if (slots.length === 0) {
  document.getElementById("slots").hidden = true;
} else {
  slots.forEach((slot, index) => {
    if (!slot || !slot.url) return;

    const button = document.createElement("button");
    button.type = "button";
    button.className = "slot";

    const key = document.createElement("span");
    key.className = "slot-key";
    key.textContent = `⌘${index + 1}`;

    const name = document.createElement("span");
    name.className = "slot-name";
    name.textContent = slot.name || hostOf(slot.url);

    button.append(key, name);
    button.addEventListener("click", () => navigate(slot.url));
    slotRow.append(button);
  });
}

// --- search ----------------------------------------------------------------

form.addEventListener("submit", (event) => {
  event.preventDefault();
  const query = input.value.trim();
  if (!query) return;
  navigate(SEARCH.url + encodeURIComponent(query));
});

// --- focus -----------------------------------------------------------------

function focusSearch() {
  input.focus();
  input.select();
}

focusSearch();
window.addEventListener("pageshow", focusSearch);

// Fired by the injected init script when ⌘L is pressed and we are already on the
// launcher — reset the field instead of reloading the page.
window.addEventListener("perch:home", () => {
  input.value = "";
  focusSearch();
});
