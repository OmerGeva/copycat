// The Library: every clip and screenshot Copycat keeps, plus Preferences.
// Clipboard text only ever goes in via textContent.

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const { el } = Kinds;

const nav = document.getElementById("nav");
const prefsItem = document.getElementById("prefsItem");
const title = document.getElementById("title");
const tools = document.getElementById("tools");
const viewEl = document.getElementById("view");

const PLURAL = { link: "Links", image: "Images", code: "Code", shell: "Commands", color: "Colours", text: "Text" };

const SVG = {
  clips: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3"><rect x="3.5" y="2.5" width="9" height="11.5" rx="1.6"/><path d="M6 2.5h4v2H6z"/></svg>',
  shots: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"><path d="M2 5V3.5A1.5 1.5 0 0 1 3.5 2H5M11 2h1.5A1.5 1.5 0 0 1 14 3.5V5M14 11v1.5a1.5 1.5 0 0 1-1.5 1.5H11M5 14H3.5A1.5 1.5 0 0 1 2 12.5V11"/></svg>',
  pin: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round"><path d="M9.6 2.2 13.8 6.4 10.4 8l-2 4.2-4.6-4.6L8 5.6z"/><path d="M5.6 10.4 2.4 13.6" stroke-linecap="round"/></svg>',
  trash: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"><path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.6 8.5h5.8l.6-8.5"/></svg>',
  search: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><circle cx="7" cy="7" r="4.5"/><path d="m10.5 10.5 3 3" stroke-linecap="round"/></svg>',
  color: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3"><circle cx="8" cy="8" r="5"/></svg>',
  lock: '<svg class="lock" viewBox="0 0 16 16" fill="currentColor"><path d="M8 1.5A3.2 3.2 0 0 0 4.8 4.7V6.5h-.6A1.2 1.2 0 0 0 3 7.7v5.6a1.2 1.2 0 0 0 1.2 1.2h7.6a1.2 1.2 0 0 0 1.2-1.2V7.7a1.2 1.2 0 0 0-1.2-1.2h-.6V4.7A3.2 3.2 0 0 0 8 1.5zm-1.9 5V4.7a1.9 1.9 0 0 1 3.8 0v1.8z"/></svg>',
  pinFilled: '<svg class="pin" viewBox="0 0 16 16" fill="currentColor"><path d="M10.1 1.6a.8.8 0 0 1 1.1 0l3.2 3.2a.8.8 0 0 1 0 1.1l-.6.6a.8.8 0 0 1-.9.2l-2.2 2.2.3 2.4a.8.8 0 0 1-.2.7l-.7.7a.8.8 0 0 1-1.1 0L6.6 10.3l-3.4 3.4a.6.6 0 0 1-.9-.9l3.4-3.4-2.4-2.4a.8.8 0 0 1 0-1.1l.7-.7a.8.8 0 0 1 .7-.2l2.4.3 2.2-2.2a.8.8 0 0 1 .2-.9z"/></svg>',
};

let data = { clips: [], shots: [], prefs: { theme: "system", keep_screenshots_days: 30 }, shots_disk: null };
// view: { kind: "clips" | "shots" | "pinned" | "type" | "prefs", value? }
let view = { kind: location.hash === "#shots" ? "shots" : "clips" };
let selected = null; // id in the current view
let query = "";

// ---------- helpers ----------

function svg(markup) {
  const s = el("span");
  s.innerHTML = markup; // static markup only
  return s.firstElementChild;
}

function day(seconds) {
  const d = new Date(seconds * 1000);
  if (d.toDateString() === new Date().toDateString()) return "Today";
  if (d.toDateString() === new Date(Date.now() - 86400000).toDateString()) return "Yesterday";
  return d.toLocaleDateString([], { weekday: "long", month: "short", day: "numeric" });
}

function clock(seconds) {
  return new Date(seconds * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
}

function byDay(list) {
  const groups = [];
  for (const e of list) {
    const d = day(e.copied_at);
    if (!groups.length || groups[groups.length - 1].day !== d) groups.push({ day: d, items: [] });
    groups[groups.length - 1].items.push(e);
  }
  return groups;
}

function matches(e) {
  if (!query) return true;
  const hay = `${e.text} ${e.app || ""}`.toLowerCase();
  return query.split(/\s+/).every((w) => hay.includes(w));
}

function button(content, cls, tip, onClick) {
  const b = el("button", cls);
  b.type = "button";
  if (tip) b.title = tip;
  if (content.startsWith("<svg")) b.append(svg(content));
  else b.textContent = content;
  b.addEventListener("click", (ev) => {
    ev.stopPropagation();
    onClick(b);
  });
  return b;
}

let flashTimer;
function flash(msg) {
  let f = tools.querySelector(".flash");
  if (!f) {
    f = el("span", "flash");
    tools.prepend(f);
  }
  f.textContent = msg;
  clearTimeout(flashTimer);
  flashTimer = setTimeout(() => f.remove(), 1800);
}

// ---------- sidebar ----------

function item(v, name, count, icon) {
  const r = el("div", "item");
  r.classList.toggle("on", view.kind === v.kind && view.value === v.value);
  r.append(icon, el("span", "name", name));
  if (count != null) r.append(el("span", "count", String(count)));
  r.addEventListener("click", () => go(v));
  return r;
}

function renderNav() {
  nav.replaceChildren();
  const clips = data.clips;
  nav.append(
    item({ kind: "clips" }, "Clipboard", clips.length, svg(SVG.clips)),
    item({ kind: "shots" }, "Screenshots", data.shots.length, svg(SVG.shots)),
    item({ kind: "pinned" }, "Pinned", clips.filter((e) => e.pinned).length, svg(SVG.pin)),
  );
  const kinds = new Map();
  for (const e of clips) kinds.set(Kinds.kind(e), (kinds.get(Kinds.kind(e)) || 0) + 1);
  if (kinds.size) {
    nav.append(el("h6", "", "Kinds"));
    for (const k of ["link", "image", "code", "shell", "color", "text"]) {
      if (kinds.get(k)) nav.append(item({ kind: "type", value: k }, PLURAL[k], kinds.get(k), svg(k === "color" ? SVG.color : Kinds.ICONS[k])));
    }
  }
  prefsItem.classList.toggle("on", view.kind === "prefs");
}

prefsItem.addEventListener("click", () => go({ kind: "prefs" }));

function go(v) {
  view = v;
  selected = null;
  query = "";
  render(true);
}

// ---------- clipboard ----------

function currentClips() {
  let list = data.clips;
  if (view.kind === "pinned") list = list.filter((e) => e.pinned);
  if (view.kind === "type") list = list.filter((e) => Kinds.kind(e) === view.value);
  return list.filter(matches);
}

function selectedClip() {
  return currentClips().find((e) => e.id === selected);
}

function clipTools() {
  const e = selectedClip();
  const pin = button(SVG.pin, "tb" + (e?.pinned ? " on" : ""), e?.pinned ? "Unpin (P)" : "Pin (P)", () => e && invoke("toggle_pin", { id: e.id }));
  const del = button(SVG.trash, "tb", "Delete (⌫)", () => e && invoke("remove_entry", { id: e.id }));
  const copyBtn = button(justCopied(e?.id) ? "Copied" : "Copy", "btn default", "Copy (↵)", () => e && copy(e));
  pin.disabled = del.disabled = copyBtn.disabled = !e;
  tools.replaceChildren(pin, del, copyBtn);
}

function kindIcon(e) {
  const k = Kinds.kind(e);
  const s = el("span", "appicon blank");
  s.append(svg(k === "color" ? SVG.color : Kinds.ICONS[k]));
  return s;
}

function rowIcon(e) {
  if (!e.app_id || !/^[A-Za-z0-9._-]+$/.test(e.app_id)) return kindIcon(e);
  const img = el("img", "appicon");
  img.alt = "";
  img.decoding = "async";
  img.src = `copycat://localhost/icon/${e.app_id}`;
  img.addEventListener("error", () => img.replaceWith(kindIcon(e)), { once: true });
  return img;
}

function rowLabel(e) {
  if (e.kind !== "image") return Kinds.label(e);
  const lab = el("span", "label", "Image ");
  lab.append(el("span", "dim", `${e.width} × ${e.height}`));
  return lab;
}

let listEl = null;
let detailEl = null;

/** The selected item, or when it has just gone, the one that took its place:
    the next in the list as last drawn, else the one before. */
function keepSelection(list) {
  const here = new Set(list.map((e) => String(e.id)));
  if (selected != null && here.has(String(selected))) return selected;
  const drawn = [...listEl.querySelectorAll(".row")].map((r) => r.dataset.id);
  const at = selected == null ? -1 : drawn.indexOf(String(selected));
  if (at >= 0) {
    const near = drawn.slice(at + 1).find((id) => here.has(id)) ?? drawn.slice(0, at).reverse().find((id) => here.has(id));
    if (near != null) return list.find((e) => String(e.id) === near).id;
  }
  return list[0]?.id ?? null;
}

function renderClipList() {
  const list = currentClips();
  selected = keepSelection(list);
  const top = listEl.scrollTop;
  listEl.replaceChildren();
  if (!list.length) listEl.append(el("p", "empty", query ? "Nothing matches." : "Nothing here yet."));
  for (const g of byDay(list)) {
    listEl.append(el("div", "day", g.day));
    for (const e of g.items) {
      const row = el("div", "row");
      row.dataset.id = e.id;
      row.classList.toggle("on", e.id === selected);
      const t = el("div", "t");
      const sub = el("div", "sub");
      if (Kinds.kind(e) === "color") {
        const sw = el("span", "sw");
        sw.style.background = e.text.trim(); // CSSOM, allowed by the content policy
        sub.append(sw);
      }
      sub.append(el("span", "", [e.app, clock(e.copied_at)].filter(Boolean).join(" · ")));
      t.append(rowLabel(e), sub);
      row.append(rowIcon(e), t);
      if (e.kind === "image") {
        const th = el("img", "rthumb");
        th.alt = "";
        th.decoding = "async";
        th.src = Kinds.thumbUrl(e);
        row.append(th);
      }
      if (e.pinned) row.append(svg(SVG.pinFilled));
      row.addEventListener("click", () => selectClip(e.id));
      row.addEventListener("dblclick", () => copy(e));
      listEl.append(row);
    }
  }
  listEl.scrollTop = top;
  listEl.querySelector(".row.on")?.scrollIntoView({ block: "nearest" });
}

function renderDetail() {
  detailEl.replaceChildren();
  const e = selectedClip();
  if (!e) return;
  const body = el("div", "body");
  const k = Kinds.kind(e);
  if (e.kind === "image") {
    const img = el("img", "dimg");
    img.alt = "";
    img.src = Kinds.imageUrl(e);
    body.append(img);
  } else {
    if (k === "color") {
      const big = el("div", "bigswatch");
      big.style.background = e.text.trim();
      body.append(big);
    }
    body.append(el("div", k === "code" || k === "shell" ? "code" : "text", e.text));
  }
  const foot = el("div", "foot");
  const from = el("span", "", "From ");
  from.append(el("b", "", e.app || "an unknown app"));
  const size = e.kind === "image" ? `${e.width} × ${e.height} · ${Kinds.bytes(e.size)}` : `${e.size} characters${e.lines > 1 ? ` · ${e.lines} lines` : ""}`;
  foot.append(from, el("span", "", `${day(e.copied_at)} at ${clock(e.copied_at)}`), el("span", "", `${Kinds.NAMES[k]} · ${size}`));
  if (e.times_copied > 1) foot.append(el("span", "", `Copied ${e.times_copied} times`));
  detailEl.append(body, foot);
}

/** Moves the selection without rebuilding the list: only the highlight,
    the detail pane and the toolbar change. */
function selectClip(id) {
  selected = id;
  for (const r of listEl.querySelectorAll(".row.on")) r.classList.remove("on");
  const row = listEl.querySelector(`.row[data-id="${id}"]`);
  row?.classList.add("on");
  row?.scrollIntoView({ block: "nearest" });
  renderDetail();
  clipTools();
}

function renderClipsBody() {
  renderClipList();
  renderDetail();
  clipTools();
}

function buildClips() {
  const col = el("div", "listcol");
  const box = el("label", "search");
  const input = el("input");
  input.id = "search";
  input.placeholder = "Search";
  input.spellcheck = false;
  input.autocomplete = "off";
  input.addEventListener("input", () => {
    query = input.value.trim().toLowerCase();
    selected = null;
    renderClipsBody();
  });
  box.append(svg(SVG.search), input);
  listEl = el("div", "list");
  col.append(box, listEl);
  detailEl = el("div", "detail");
  viewEl.append(col, detailEl);
  renderClipsBody();
}

// Which item was just copied: its Copy button says "Copied" for a moment.
// Kept as state, since copying moves the item to the top and the toolbar
// is rebuilt by the update that follows.
let copiedId = null;
let copiedTimer;

function justCopied(id) {
  return id != null && id === copiedId;
}

function markCopied(id, refresh) {
  copiedId = id;
  refresh();
  clearTimeout(copiedTimer);
  copiedTimer = setTimeout(() => {
    copiedId = null;
    refresh();
  }, 1400);
}

async function copy(e) {
  try {
    await invoke("copy_entry", { id: e.id });
    markCopied(e.id, () => view.kind !== "shots" && view.kind !== "prefs" && clipTools());
  } catch (err) {
    flash(String(err));
  }
}

// ---------- screenshots ----------

function buildShots() {
  tools.replaceChildren(button("Take Screenshot", "btn", "⇧⌘4", () => invoke("take_screenshot")));
  const grid = el("div", "grid");
  if (!data.shots.length) grid.append(el("p", "empty", "No screenshots yet. Press ⇧⌘4 to take one."));
  for (const g of byDay(data.shots)) {
    grid.append(el("div", "day", g.day));
    const cards = el("div", "cards");
    for (const s of g.items) {
      const card = el("div", "card");
      card.classList.toggle("on", s.id === selected);
      const pic = el("div", "pic");
      const img = el("img");
      img.alt = "";
      img.decoding = "async";
      img.src = `copycat://localhost/thumb/shot/${s.id}`;
      const hov = el("div", "hov");
      hov.append(
        button(justCopied(s.id) ? "Copied" : "Copy", "", "", (b) => copyShot(s.id, b)),
        button("Edit", "", "", () => invoke("open_editor", { id: s.id })),
        button("Pin", "", "Pin on top of every window", () => invoke("pin_shot", { id: s.id })),
        // Locked screenshots are never deleted by "Keep screenshots".
        button(s.pinned ? "Unlock" : "Lock", "", s.pinned ? "Delete it with the others when it gets old" : "Never delete it automatically", () =>
          invoke("toggle_lock_shot", { id: s.id }),
        ),
        button(SVG.trash, "del", "Delete (⌫)", () => invoke("remove_shot", { id: s.id })),
      );
      pic.append(img, hov);
      dragOut(pic, s.id);
      const cap = el("div", "cap");
      const when = el("span", "", clock(s.copied_at));
      if (s.pinned) when.prepend(svg(SVG.lock));
      when.title = s.pinned ? "Locked: never deleted automatically" : "";
      cap.append(el("b", "", `${s.width} × ${s.height}`), when);
      card.append(pic, cap);
      card.addEventListener("click", () => {
        selected = s.id;
        grid.querySelectorAll(".card").forEach((c) => c.classList.toggle("on", c === card));
      });
      card.addEventListener("dblclick", () => invoke("open_editor", { id: s.id }));
      cards.append(card);
    }
    grid.append(cards);
  }
  viewEl.append(grid);
}

/** Dragging a card's picture drops it into any app as a PNG file. */
function dragOut(node, id) {
  let press = null;
  node.addEventListener("mousedown", (e) => {
    if (e.button === 0 && !e.target.closest("button")) press = { x: e.clientX, y: e.clientY };
  });
  node.addEventListener("mousemove", (e) => {
    if (!press || !(e.buttons & 1)) return (press = null);
    if (Math.hypot(e.clientX - press.x, e.clientY - press.y) < 4) return;
    press = null;
    invoke("drag_shot", { id });
  });
  node.addEventListener("mouseup", () => (press = null));
}

async function copyShot(id, btn) {
  await invoke("thumb_copy", { id });
  markCopied(id, () => {
    if (btn?.isConnected) btn.textContent = justCopied(id) ? "Copied" : "Copy";
  });
}

// ---------- preferences ----------

function buildPrefs() {
  tools.replaceChildren();
  const page = el("div", "prefs");
  const form = el("div", "form");
  const group = el("div", "group");
  const field = el("div", "field");
  const label = el("div", "", "Theme");
  label.append(el("div", "hint", "System follows macOS. Applies to every Copycat window."));
  const seg = el("div", "seg");
  for (const [value, name] of [["system", "System"], ["light", "Light"], ["dark", "Dark"]]) {
    seg.append(
      button(name, data.prefs.theme === value ? "on" : "", "", async () => {
        try {
          await invoke("set_theme", { theme: value });
          data.prefs.theme = value;
          seg.querySelectorAll("button").forEach((b) => b.classList.toggle("on", b.textContent === name));
        } catch (err) {
          flash(String(err));
        }
      }),
    );
  }
  field.append(label, seg);
  group.append(field);
  form.append(el("h2", "", "Appearance"), group);
  form.append(el("h2", "", "Screenshots"), screenshotPrefs());

  // About: the version in use, and a way to the newest one. Copycat makes no network
  // requests, so this opens the latest release on GitHub in the browser.
  const about = el("div", "group");
  const version = el("div", "field");
  const name = el("div", "", data.version ? `Copycat ${data.version}` : "Copycat");
  name.append(el("div", "hint", "New versions are published on GitHub."));
  const download = button("Download Latest Version", "btn", "Opens the latest release in your browser", async () => {
    try {
      await invoke("open_releases");
    } catch (err) {
      flash(String(err));
    }
  });
  version.append(name, download);
  about.append(version);
  form.append(el("h2", "", "About"), about);
  page.append(form);
  viewEl.append(page);
}

/** How long screenshots are kept, and the space the saved ones take. */
const KEEP_CHOICES = [[1, "1 Day"], [7, "1 Week"], [30, "30 Days"], [365, "1 Year"], [null, "Forever"]];

function screenshotPrefs() {
  const group = el("div", "group");
  const keep = el("div", "field");
  const label = el("div", "", "Keep screenshots");
  label.append(el("div", "hint", "Locked ones are always kept."));
  const seg = el("div", "seg");
  const mark = () => seg.querySelectorAll("button").forEach((b, i) => b.classList.toggle("on", KEEP_CHOICES[i][0] === (data.prefs.keep_screenshots_days ?? null)));
  for (const [days, name] of KEEP_CHOICES) {
    seg.append(
      button(name, "", "", async () => {
        try {
          const gone = await invoke("set_keep_screenshots", { days });
          data.prefs.keep_screenshots_days = days;
          mark();
          if (gone) flash(`Deleted ${gone} older screenshot${gone === 1 ? "" : "s"}`);
        } catch (err) {
          flash(String(err));
        }
      }),
    );
  }
  mark();
  keep.append(label, seg);

  const space = el("div", "field");
  space.append(el("div", "", "Space used"), el("div", "value", ""));
  space.firstChild.append(el("div", "hint", ""));
  space.id = "space";
  group.append(keep, space);
  queueMicrotask(updateSpace);
  return group;
}

/** Bytes as macOS shows them in Finder: 1 KB is 1,000 bytes. */
function diskSize(bytes) {
  if (bytes < 1e6) return `${Math.max(1, Math.round(bytes / 1e3))} KB`;
  if (bytes < 1e9) return `${(bytes / 1e6).toFixed(1)} MB`;
  return `${(bytes / 1e9).toFixed(2)} GB`;
}

function updateSpace() {
  const space = document.getElementById("space");
  if (!space) return;
  const n = data.shots.length;
  const saved = data.shots_disk != null;
  space.querySelector(".value").textContent = saved ? (n ? diskSize(data.shots_disk) : "None") : "";
  space.querySelector(".hint").textContent = !saved
    ? "Nothing is saved: macOS has not given Copycat its Keychain key."
    : `${n} screenshot${n === 1 ? "" : "s"}, saved encrypted on this Mac.`;
}

// ---------- render ----------

function viewTitle() {
  if (view.kind === "prefs") return "Preferences";
  if (view.kind === "shots") return "Screenshots";
  if (view.kind === "pinned") return "Pinned";
  if (view.kind === "type") return PLURAL[view.value];
  return "Clipboard";
}

/** Rebuilds the view on navigation; on a data update the clip list keeps
    its search box, and both lists keep their scroll position. */
function render(rebuild) {
  renderNav();
  title.textContent = viewTitle();
  const clipsView = view.kind !== "shots" && view.kind !== "prefs";
  if (!rebuild && clipsView && listEl?.isConnected) {
    renderClipsBody();
    return;
  }
  if (!rebuild && view.kind === "prefs") return updateSpace();
  const top = rebuild ? 0 : (viewEl.querySelector(".grid")?.scrollTop ?? 0);
  viewEl.replaceChildren();
  listEl = detailEl = null;
  if (view.kind === "shots") {
    buildShots();
    viewEl.querySelector(".grid").scrollTop = top;
  } else if (view.kind === "prefs") buildPrefs();
  else buildClips();
}

// ---------- keys ----------

document.addEventListener("keydown", (e) => {
  const search = document.getElementById("search");
  const inSearch = e.target === search;
  if (e.metaKey && e.key === "f" && search) {
    e.preventDefault();
    search.focus();
    return;
  }
  if (inSearch && e.key === "Escape") {
    search.value = "";
    query = "";
    renderClipsBody();
    search.blur();
    return;
  }
  if (inSearch && !["ArrowDown", "ArrowUp", "Enter"].includes(e.key)) return;

  if (view.kind === "shots") {
    if (selected == null) return;
    if (e.key === "Backspace" || e.key === "Delete") invoke("remove_shot", { id: selected });
    else if (e.key === "Enter") invoke("open_editor", { id: selected });
    else if (e.metaKey && e.key === "c") copyShot(selected);
    return;
  }
  if (view.kind === "prefs") return;
  const list = currentClips();
  const i = list.findIndex((x) => x.id === selected);
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    e.preventDefault();
    const next = list[Math.max(0, Math.min(list.length - 1, i + (e.key === "ArrowDown" ? 1 : -1)))];
    if (next) selectClip(next.id);
  } else if (i >= 0 && (e.key === "Enter" || (e.metaKey && e.key === "c" && !window.getSelection()?.toString()))) {
    e.preventDefault();
    copy(list[i]);
  } else if (i >= 0 && !inSearch && (e.key === "Backspace" || e.key === "Delete")) {
    invoke("remove_entry", { id: list[i].id });
  } else if (i >= 0 && !inSearch && e.key === "p") {
    invoke("toggle_pin", { id: list[i].id });
  }
});

listen("library", (e) => {
  data = e.payload;
  render(false);
});

invoke("library_data").then((d) => {
  data = d;
  render(true);
});
