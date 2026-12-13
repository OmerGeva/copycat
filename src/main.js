// Copycat menu: filter, pick, paste.
//
// Views: Recent (newest first) or By app (⌘G, newest app first, 2 each).
// Typing "@" lists apps; picking one puts it in the field as a tag and
// limits everything to that app.
//
// Speed: the history is pushed here whenever it changes, and the menu resets
// itself while hidden, so opening it is only "show the window". Moving the
// selection touches two class names and asks for the full-text panel at
// most once per frame.

const { invoke } = window.__TAURI__.core;
const { listen, emitTo } = window.__TAURI__.event;
const { el } = Kinds;

const QUICK = 9; // Recent: rows shown before "older"; also the ⌘1–9 range
const PER_APP = 2; // By app: rows per app before "N more"
const PAGE = QUICK;

const menu = document.getElementById("menu");
const q = document.getElementById("q");
const chip = document.getElementById("chip");
const rowsEl = document.getElementById("rows");
const countEl = document.getElementById("count");
const notice = document.getElementById("notice");
const foot = document.getElementById("foot");
const footMain = document.getElementById("foot-main");
const sheet = document.getElementById("sheet");
const sheetGroup = document.getElementById("sheet-group");

let entries = [];
let menuOpen = false;
let lastHeight = 0;

// View state; reset whenever the menu closes (except the grouping choice).
let grouped = load("grouped") === "on";
let appFilter = null; // { key, id, name }
let olderOpen = false; // Recent: the "N older" tail is shown
let openApps = new Set(); // By app: apps whose "N more" was opened
let sel = 0;

// Selectable rows in display order: { kind: "entry" | "more" | "app", ... }
let items = [];
let rowEls = [];

/** False for the first moments after launch, while the saved history is read. */
let loaded = false;

function load(key) {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}
function save(key, value) {
  try {
    localStorage.setItem(key, value);
  } catch {}
}

const appKey = (e) => e.app_id || e.app || "";

/** Apps that have copies, newest first, with counts. */
function apps() {
  const byKey = new Map();
  for (const e of entries) {
    const key = appKey(e);
    if (!key) continue;
    const a = byKey.get(key);
    if (a) a.count += 1;
    else byKey.set(key, { key, id: e.app_id, name: e.app || e.app_id, count: 1 });
  }
  return [...byKey.values()];
}

// ---------- building the list ----------

/** Returns header and row descriptions in display order. */
function build() {
  const raw = q.value;
  const out = [];

  // "@…" with no app chosen yet: pick an app.
  if (!appFilter && raw.startsWith("@")) {
    const term = raw.slice(1).trim().toLowerCase();
    const list = apps()
      .filter((a) => a.name.toLowerCase().includes(term))
      .sort((a, b) => a.name.toLowerCase().startsWith(term) === b.name.toLowerCase().startsWith(term)
        ? 0
        : a.name.toLowerCase().startsWith(term) ? -1 : 1);
    list.forEach((app) => out.push({ kind: "app", app, term }));
    return { rows: out, choosingApp: true, matched: list.length };
  }

  const text = raw.trim().toLowerCase();
  let list = entries;
  if (appFilter) list = list.filter((e) => appKey(e) === appFilter.key);
  const total = list.length;
  if (text) list = list.filter((e) => e.text.toLowerCase().includes(text));
  const pinned = list.filter((e) => e.pinned);
  const rest = list.filter((e) => !e.pinned);

  if (pinned.length) {
    out.push({ kind: "header", label: "Pinned" });
    pinned.forEach((entry) => out.push({ kind: "entry", entry }));
  }

  if (grouped && !appFilter) {
    const groups = new Map();
    for (const e of rest) {
      const key = appKey(e) || "?";
      if (!groups.has(key)) groups.set(key, { key, id: e.app_id, name: e.app || "Unknown app", list: [] });
      groups.get(key).list.push(e);
    }
    for (const g of groups.values()) {
      out.push({ kind: "header", label: g.name, appId: g.id, count: g.list.length });
      const all = text || openApps.has(g.key);
      const show = all ? g.list : g.list.slice(0, PER_APP);
      show.forEach((entry) => out.push({ kind: "entry", entry }));
      if (show.length < g.list.length) out.push({ kind: "more", key: g.key, count: g.list.length - show.length });
    }
  } else {
    if (rest.length && pinned.length && !text && !appFilter) out.push({ kind: "header", label: "Recent" });
    const limit = text || appFilter || olderOpen ? rest.length : Math.max(0, QUICK - pinned.length);
    rest.slice(0, limit).forEach((entry) => out.push({ kind: "entry", entry }));
    if (limit < rest.length) out.push({ kind: "older", count: rest.length - limit });
  }
  return { rows: out, choosingApp: false, matched: list.length, total };
}

function render() {
  const { rows, choosingApp, matched, total } = build();
  const text = q.value.trim();

  countEl.textContent = choosingApp ? "" : text || appFilter ? `${matched} of ${total}` : "";
  footMain.replaceChildren(el("b", "", choosingApp ? "Choose app" : "Paste"), el("kbd", "", choosingApp ? "⇥" : "↵"));
  sheetGroup.textContent = grouped ? "Recent" : "By app";

  const frag = document.createDocumentFragment();
  items = [];
  rowEls = [];
  let n = 0; // ⌘N numbering, entries only

  for (const r of rows) {
    if (r.kind === "header") {
      const h = el("div", "group");
      if (r.appId !== undefined) h.append(Kinds.appIcon(r.appId, "appicon"));
      h.append(el("span", "", r.label));
      if (r.count) h.append(el("span", "n", String(r.count)));
      frag.append(h);
      continue;
    }
    if (r.kind === "older") {
      const more = el("div", "row more");
      more.append(el("span", "ic"), el("span", "label dim", `${r.count} older`), el("span", "key", "↓"));
      frag.append(more);
      continue;
    }
    const i = items.length;
    const row = el("div", "row");
    row.dataset.i = i;
    row.setAttribute("role", "option");
    if (r.kind === "entry") {
      n += 1;
      row.append(Kinds.icon(r.entry), Kinds.label(r.entry));
      if (r.entry.pinned && text) {
        const pin = el("span", "pin");
        pin.innerHTML = Kinds.ICONS.pin;
        row.append(pin);
      }
      row.append(el("span", "key", n <= 9 ? `⌘${n}` : ""));
      r.n = n;
    } else if (r.kind === "more") {
      row.classList.add("more");
      row.append(el("span", "ic"), el("span", "label dim", `${r.count} more`), el("span", "key", "↵"));
    } else if (r.kind === "app") {
      row.classList.add("app");
      const label = el("span", "label");
      highlight(label, r.app.name, r.term);
      row.append(Kinds.appIcon(r.app.id, "appicon"), label, el("span", "key", String(r.app.count)));
    }
    items.push(r);
    rowEls.push(row);
    frag.append(row);
  }

  if (!items.length) {
    const nothing = loaded ? "Copy something and it shows up here." : "Opening your history…";
    frag.append(el("div", "empty", choosingApp ? "No app by that name." : text || appFilter ? "Nothing matches." : nothing));
  }
  sel = Math.min(sel, Math.max(0, items.length - 1));
  rowEls[sel]?.classList.add("on");
  rowsEl.replaceChildren(frag);
  fitWindow();
  queuePreview();
}

function highlight(target, name, term) {
  const at = term ? name.toLowerCase().indexOf(term) : -1;
  if (at < 0) {
    target.textContent = name;
    return;
  }
  target.append(name.slice(0, at), el("b", "", name.slice(at, at + term.length)), name.slice(at + term.length));
}

function renderChip() {
  chip.hidden = !appFilter;
  chip.replaceChildren();
  if (appFilter) chip.append(Kinds.appIcon(appFilter.id, "appicon"), el("span", "", appFilter.name));
  q.placeholder = appFilter ? `Search in ${appFilter.name}` : "Type to filter, @ for an app";
}

/** Tells Rust the content height, only when it changed. */
function fitWindow() {
  const h = menu.offsetHeight;
  if (h !== lastHeight) {
    lastHeight = h;
    invoke("resize_menu", { height: h });
  }
}

// ---------- selection and actions ----------

/** Moves the selection, clamped. Going past the end of Recent's short list
 *  opens the older items first, so ↓ simply keeps going. */
function select(i) {
  if (i >= items.length && !grouped && !olderOpen && !q.value && !appFilter) {
    olderOpen = true;
    render();
  }
  i = Math.max(0, Math.min(i, items.length - 1));
  if (i === sel || !rowEls[i]) return;
  rowEls[sel]?.classList.remove("on");
  sel = i;
  rowEls[sel].classList.add("on");
  rowEls[sel].scrollIntoView({ block: "nearest" });
  queuePreview();
}

function act(i) {
  const it = items[i];
  if (!it) return;
  if (it.kind === "entry") paste(it.entry);
  else if (it.kind === "more") {
    openApps.add(it.key);
    render();
  } else if (it.kind === "app") chooseApp(it.app);
}

function chooseApp(app) {
  appFilter = app;
  q.value = "";
  sel = 0;
  renderChip();
  render();
}

function clearApp() {
  appFilter = null;
  sel = 0;
  renderChip();
  render();
}

async function paste(entry) {
  try {
    await invoke("paste_entry", { id: entry.id });
  } catch (err) {
    showNotice(String(err));
  }
}

function pasteNth(n) {
  const it = items.find((r) => r.kind === "entry" && r.n === n);
  if (it) paste(it.entry);
}

function selectedEntry() {
  const it = items[sel];
  return it && it.kind === "entry" ? it.entry : null;
}

function showNotice(message) {
  notice.textContent = message;
  notice.hidden = !message;
  fitWindow();
}

function showSheet(on) {
  if (sheet.hidden === !on) return;
  sheet.hidden = !on;
  foot.hidden = on;
  fitWindow();
}

// At most one full-text request per frame, and none for the same row twice.
let previewQueued = false;
let previewKey = "";
function queuePreview() {
  if (previewQueued) return;
  previewQueued = true;
  requestAnimationFrame(() => {
    previewQueued = false;
    if (!menuOpen) return;
    const entry = selectedEntry();
    const row = rowEls[sel];
    if (!entry || !row) {
      if (previewKey) invoke("hide_preview");
      previewKey = "";
      return;
    }
    const rowTop = Math.round(row.getBoundingClientRect().top);
    const key = `${entry.id}:${entry.times_copied}:${entry.pinned}:${rowTop}`;
    if (key === previewKey) return;
    previewKey = key;
    invoke("show_preview", { id: entry.id, rowTop });
  });
}

function reset() {
  q.value = "";
  appFilter = null;
  olderOpen = false;
  openApps = new Set();
  sel = 0;
  notice.hidden = true;
  showSheet(false);
  previewKey = "";
  rowsEl.scrollTop = 0;
  renderChip();
  render();
}

// ---------- input ----------

// One listener for all rows instead of two per row.
rowsEl.addEventListener("mousemove", (e) => {
  const row = e.target.closest(".row[data-i]");
  if (row) select(Number(row.dataset.i));
});
rowsEl.addEventListener("click", (e) => {
  const row = e.target.closest(".row[data-i]");
  if (row) act(Number(row.dataset.i));
});

q.addEventListener("input", () => {
  sel = 0;
  render();
});

// Double-tap ⌘ opens or closes the shortcut sheet. A tap counts only when
// no other key went down while ⌘ was held, so ⌘G, ⌘1 and the rest never
// trigger it.
const DOUBLE_TAP_MS = 350;
let metaAlone = false;
let lastMetaTap = -Infinity;

document.addEventListener("keydown", (e) => {
  if (e.key === "Meta") {
    metaAlone = !e.repeat;
    return;
  }
  metaAlone = false;
  if (e.key === "Escape" && !sheet.hidden) {
    e.preventDefault();
    showSheet(false);
    return;
  }
  const down = e.key === "ArrowDown" || e.key === "PageDown";
  const up = e.key === "ArrowUp" || e.key === "PageUp";
  if (down || up) {
    e.preventDefault();
    const dir = down ? 1 : -1;
    if (e.metaKey) select(down ? Number.MAX_SAFE_INTEGER : 0); // newest / oldest
    else if (e.altKey || e.key.startsWith("Page")) select(sel + dir * PAGE);
    else select(sel + dir);
  } else if (e.key === "Enter") {
    e.preventDefault();
    act(sel);
  } else if (e.key === "Tab") {
    e.preventDefault();
    if (items[sel]?.kind === "app") act(sel);
  } else if (e.key === "ArrowRight" && items[sel]?.kind === "more") {
    e.preventDefault();
    act(sel);
  } else if (e.key === "Backspace" && !e.metaKey && !q.value && appFilter) {
    e.preventDefault();
    clearApp();
  } else if (e.key === "Escape") {
    e.preventDefault();
    if (q.value || appFilter) {
      q.value = "";
      appFilter = null;
      sel = 0;
      renderChip();
      render();
    } else {
      invoke("hide_panel");
    }
  } else if (e.metaKey && /^[1-9]$/.test(e.key)) {
    e.preventDefault();
    pasteNth(Number(e.key));
  } else if (e.metaKey && e.key.toLowerCase() === "g") {
    e.preventDefault();
    grouped = !grouped;
    save("grouped", grouped ? "on" : "off");
    sel = 0;
    render();
  } else if (e.metaKey && e.key.toLowerCase() === "p") {
    e.preventDefault();
    const entry = selectedEntry();
    if (entry) invoke("toggle_pin", { id: entry.id });
  } else if (e.metaKey && e.key.toLowerCase() === "l") {
    e.preventDefault();
    invoke("open_library");
  } else if (e.metaKey && e.key.toLowerCase() === "i") {
    e.preventDefault();
    emitTo("preview", "toggle-details");
  } else if (e.metaKey && e.key === "Backspace") {
    e.preventDefault();
    const entry = selectedEntry();
    if (entry) invoke("remove_entry", { id: entry.id });
  }
});

document.addEventListener("keyup", (e) => {
  if (e.key !== "Meta" || !metaAlone) return;
  metaAlone = false;
  const now = performance.now();
  if (now - lastMetaTap < DOUBLE_TAP_MS) {
    showSheet(sheet.hidden);
    lastMetaTap = -Infinity;
  } else {
    lastMetaTap = now;
  }
});

listen("history", (e) => {
  entries = e.payload;
  render();
});
// The saved history is read in the background after launch.
listen("history-ready", () => {
  loaded = true;
  render();
});
invoke("history_loaded").then((yes) => {
  loaded = loaded || yes;
  render();
});
listen("panel-shown", (e) => {
  menuOpen = true;
  q.focus();
  if (!e.payload.can_paste) {
    showNotice(
      "Copycat can't paste for you yet. In System Settings → Privacy & Security → Accessibility, " +
        "remove Copycat with −, add it again, and turn it on.",
    );
  }
  previewKey = "";
  queuePreview();
});
listen("panel-hidden", () => {
  menuOpen = false;
  reset();
});

invoke("get_history").then((list) => {
  entries = list;
  renderChip();
  render();
});
