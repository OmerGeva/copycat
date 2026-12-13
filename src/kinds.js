// What kind of copy something is, and how to show it. Shared by the menu and
// the full-text panel. Clipboard text only ever goes in via textContent.

const Kinds = (() => {
  const NAMES = { link: "Link", color: "Colour", shell: "Command", code: "Code", text: "Text", image: "Image" };

  // Static icon markup (never built from clipboard text).
  const ICONS = {
    link: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M6.8 9.2a2.6 2.6 0 0 0 3.7 0l2.2-2.2a2.6 2.6 0 0 0-3.7-3.7l-.9.9"/><path d="M9.2 6.8a2.6 2.6 0 0 0-3.7 0L3.3 9a2.6 2.6 0 0 0 3.7 3.7l.9-.9"/></svg>',
    text: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><rect x="3" y="2" width="10" height="12" rx="2"/><path d="M5.8 5.5h4.4M5.8 8h4.4M5.8 10.5h2.6"/></svg>',
    code: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M5.5 4.5 2 8l3.5 3.5M10.5 4.5 14 8l-3.5 3.5"/></svg>',
    shell: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="1.8" y="2.8" width="12.4" height="10.4" rx="2"/><path d="m4.8 6.3 2 1.7-2 1.7M8.6 10h2.6"/></svg>',
    image: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"><rect x="2" y="2.8" width="12" height="10.4" rx="2"/><circle cx="5.8" cy="6.3" r="1.1"/><path d="m2.4 11.6 3.5-3.3 2.6 2.4 2-1.8 3.2 2.9"/></svg>',
    pin: '<svg viewBox="0 0 16 16" fill="currentColor"><path d="M10.1 1.6a.8.8 0 0 1 1.1 0l3.2 3.2a.8.8 0 0 1 0 1.1l-.6.6a.8.8 0 0 1-.9.2l-2.2 2.2.3 2.4a.8.8 0 0 1-.2.7l-.7.7a.8.8 0 0 1-1.1 0L6.6 10.3l-3.4 3.4a.6.6 0 0 1-.9-.9l3.4-3.4-2.4-2.4a.8.8 0 0 1 0-1.1l.7-.7a.8.8 0 0 1 .7-.2l2.4.3 2.2-2.2a.8.8 0 0 1 .2-.9z"/></svg>',
  };

  const SHELL = /^(git|npm|npx|pnpm|yarn|brew|ssh|scp|docker|kubectl|cd|ls|curl|wget|make|cargo|python3?|pip|sudo|export) /;
  const CODE = /^(SELECT|INSERT|UPDATE|DELETE|WITH|CREATE|const|let|var|function|import|export|def|class|fn|pub|use|package) /i;

  // Entries never change kind, so remember it per id.
  const cache = new Map();

  function detect(t) {
    const s = t.trim();
    if (/^https?:\/\/\S+$/.test(s)) return "link";
    if (/^#([0-9a-f]{3}|[0-9a-f]{6})$/i.test(s)) return "color";
    if (SHELL.test(s)) return "shell";
    if (/^[{[]/.test(s) || CODE.test(s) || /[;{}]\s*$/m.test(s)) return "code";
    return "text";
  }

  function kind(entry) {
    if (entry.kind === "image") return "image";
    let k = cache.get(entry.id);
    if (!k) {
      k = detect(entry.text);
      cache.set(entry.id, k);
    }
    return k;
  }

  function el(tag, cls, text) {
    const n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text != null) n.textContent = text;
    return n;
  }

  function oneLine(t) {
    return t.replace(/\s+/g, " ").trim();
  }

  function url(t) {
    try {
      const u = new URL(t.trim());
      return { host: u.host, rest: u.pathname === "/" && !u.search ? "" : u.pathname + u.search + u.hash };
    } catch {
      return { host: t, rest: "" };
    }
  }

  function imageUrl(entry) {
    return `copycat://localhost/image/${entry.id}`;
  }

  /** A small copy (at most 640 px), for lists and previews. */
  function thumbUrl(entry) {
    return `copycat://localhost/thumb/image/${entry.id}`;
  }

  /** The app's real icon from macOS, or an empty square of the same size. */
  function appIcon(bundleId, cls) {
    if (!bundleId || !/^[A-Za-z0-9._-]+$/.test(bundleId)) return el("span", cls + " blank");
    const img = el("img", cls);
    img.alt = "";
    img.decoding = "async";
    img.src = `copycat://localhost/icon/${bundleId}`;
    img.addEventListener("error", () => img.replaceWith(el("span", cls + " blank")), { once: true });
    return img;
  }

  function icon(entry) {
    const k = kind(entry);
    const ic = el("span", "ic");
    if (k === "color") {
      const s = el("span", "swatch");
      s.style.background = entry.text.trim();
      ic.append(s);
    } else {
      ic.innerHTML = ICONS[k];
    }
    return ic;
  }

  function label(entry) {
    const k = kind(entry);
    const lab = el("span", "label");
    if (k === "link") {
      const u = url(entry.text);
      lab.append(el("span", "", u.host), el("span", "dim", u.rest));
    } else {
      if (k === "shell" || k === "code") lab.classList.add("code");
      lab.textContent = oneLine(entry.text.slice(0, 300));
    }
    return lab;
  }

  function bytes(n) {
    if (n < 1024) return `${n} B`;
    if (n < 1024 * 1024) return `${(n / 1024).toFixed(0)} KB`;
    return `${(n / 1024 / 1024).toFixed(1)} MB`;
  }

  function timeAgo(seconds) {
    const d = new Date(seconds * 1000);
    const diff = Date.now() / 1000 - seconds;
    const hm = d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
    if (diff < 60) return "Just now";
    if (diff < 3600) return `${Math.floor(diff / 60)} min ago`;
    if (new Date().toDateString() === d.toDateString()) return `Today ${hm}`;
    return `${d.toLocaleDateString([], { weekday: "long" })} ${hm}`;
  }

  return { NAMES, ICONS, kind, el, oneLine, url, imageUrl, thumbUrl, appIcon, icon, label, bytes, timeAgo };
})();
