export const SEARCH = { name: "Google", url: "https://www.google.com/search?q=" };

// Treat only explicit HTTP(S) URLs and recognisable hostnames as navigation.
// Everything else is a search; never execute javascript:, file:, or data: URLs.
export function resolveInput(raw, search = SEARCH) {
  const text = String(raw).trim();
  if (!text) return null;
  const explicit = /^https?:\/\//i.test(text);
  const hostLike = /^(?:localhost|(?:[\p{L}\p{N}-]+\.)+[\p{L}\p{N}-]+|\[[0-9a-f:]+\])(?::\d+)?(?:[/?#].*)?$/iu.test(text);
  if (!/\s/.test(text) && (explicit || hostLike)) {
    try {
      const url = new URL(explicit ? text : `${/^(?:localhost|127\.0\.0\.1|\[::1\])(?:[:/?#]|$)/i.test(text) ? "http" : "https"}://${text}`);
      if (["http:", "https:"].includes(url.protocol) && url.hostname && !url.username && !url.password) return url.href;
    } catch { /* malformed address is handled as a search */ }
  }
  return search.url + encodeURIComponent(text);
}
