// Full-text panel: shows the selected entry whole, plus where it came from.

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const { el } = Kinds;

const panel = document.getElementById("panel");
const MAX_LINES = 12;
const IMAGE_BOX = { w: 288, h: 200 }; // panel width minus padding, max height

function report() {
  invoke("resize_preview", { height: panel.offsetHeight });
}

function body(entry) {
  const t = entry.text;
  const k = Kinds.kind(entry);
  const box = el("div", "fly-body");

  if (k === "image") {
    // Size the box from the known dimensions so the panel height is right
    // before the image has even decoded.
    const scale = Math.min(1, IMAGE_BOX.w / entry.width, IMAGE_BOX.h / entry.height);
    const img = el("img", "fly-image");
    img.width = Math.max(1, Math.round(entry.width * scale));
    img.height = Math.max(1, Math.round(entry.height * scale));
    img.decoding = "async";
    img.alt = "";
    img.src = Kinds.imageUrl(entry);
    box.classList.add("image");
    box.append(img);
    return box;
  }
  if (k === "color") {
    const c = el("div", "fly-color");
    const big = el("div", "big");
    big.style.background = t.trim();
    c.append(big, el("span", "", t.trim().toUpperCase()));
    box.append(c);
    return box;
  }
  if (k === "link") {
    const u = Kinds.url(t);
    box.append(el("div", "url-host", u.host));
    if (u.rest) box.append(el("div", "url-path", u.rest));
    return box;
  }

  const lines = t.split("\n");
  box.append(el(k === "shell" || k === "code" ? "pre" : "p", "", lines.slice(0, MAX_LINES).join("\n")));
  if (entry.lines > MAX_LINES) box.append(el("div", "more-text", `${entry.lines - MAX_LINES} more lines`));
  return box;
}

// Details start hidden; ⌘I in the menu toggles them and the choice is kept.
let details = false;
try {
  details = localStorage.getItem("details") === "on";
} catch {}
let current = null;

/** One quiet line: where it came from and when, plus the ⌘I hint. */
function summary(entry) {
  const line = el("div", "summary");
  const where = [entry.app, Kinds.timeAgo(entry.copied_at)].filter(Boolean).join(" · ");
  const left = el("span", "where");
  if (entry.app_id) left.append(Kinds.appIcon(entry.app_id, "appicon"));
  left.append(el("span", "", where));
  line.append(left, el("span", "hint", details ? "⌘I less" : "⌘I details"));
  return line;
}

function info(entry) {
  const k = Kinds.kind(entry);
  const box = el("div", "info");
  const rows = [["Type", Kinds.NAMES[k]]];
  if (k === "image") {
    rows.push(["Dimensions", `${entry.width} × ${entry.height}`], ["Size", Kinds.bytes(entry.size)]);
  } else {
    rows.push(["Size", `${entry.size.toLocaleString()} characters${entry.lines > 1 ? `, ${entry.lines} lines` : ""}`]);
  }
  rows.push(["Times copied", String(entry.times_copied)]);
  if (entry.pinned) rows.push(["Pinned", "Yes"]);
  for (const [a, b] of rows) {
    const kv = el("div", "kv");
    kv.append(el("span", "", a), el("span", "", b));
    box.append(kv);
  }
  return box;
}

function draw() {
  if (!current) return;
  const parts = [body(current), summary(current)];
  if (details) parts.push(info(current));
  panel.replaceChildren(...parts);
  report();
}

listen("preview", (e) => {
  current = e.payload;
  draw();
});

listen("toggle-details", () => {
  details = !details;
  try {
    localStorage.setItem("details", details ? "on" : "off");
  } catch {}
  draw();
});
