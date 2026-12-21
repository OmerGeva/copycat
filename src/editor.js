// Copycat markup editor.
//
// Every mark is data in the screenshot's own pixel coordinates; the canvas
// is redrawn from that data, so marks stay editable and the export is
// exact at full resolution. It opens as a page of the Library window.

const { invoke } = window.__TAURI__.core;

const COLORS = ["#FF3B30", "#FF9500", "#FFCC00", "#34C759", "#0A84FF", "#AF52DE", "#1D1D1F", "#FFFFFF"];
const BOX_TYPES = new Set(["rect", "fill", "ellipse", "pixelate", "spotlight"]);
const LINE_TYPES = new Set(["arrow", "line"]);
const KEYS = { v: "select", c: "crop", a: "arrow", r: "rect", f: "fill", o: "ellipse", l: "line", t: "text", p: "pencil", h: "highlight", n: "counter", x: "pixelate", s: "spotlight" };

const canvas = document.getElementById("canvas");
const ctx = canvas.getContext("2d");
const stage = document.getElementById("stage");
const typing = document.getElementById("typing");
const status = document.getElementById("status");
const toolButtons = [...document.querySelectorAll("#tools button")];
const sizeButtons = [...document.querySelectorAll("#sizes button")];
const undoButton = document.getElementById("undo");
const redoButton = document.getElementById("redo");

let image = null; // the screenshot
let unit = 2; // image pixels per point (2 on Retina)
let view = 0.5; // CSS pixels per image pixel on screen
let objects = [];
let crop = null; // { x, y, w, h } in image pixels, or null
let selected = -1;
let tool = "arrow";
let color = COLORS[0];
let size = 4;
let gesture = null;
let editingText = -1;
let past = [];
let future = [];

// ---------- setup ----------

const colorBox = document.getElementById("colors");
COLORS.forEach((c) => {
  const b = document.createElement("button");
  b.type = "button";
  b.title = c;
  const dot = document.createElement("i");
  dot.style.background = c; // CSSOM, allowed by the content policy
  b.append(dot);
  b.addEventListener("click", () => setColor(c));
  colorBox.append(b);
});

function setTool(t) {
  commitText();
  tool = t;
  toolButtons.forEach((b) => b.classList.toggle("on", b.dataset.tool === t));
  canvas.style.cursor = t === "select" ? "default" : t === "text" ? "text" : "crosshair";
  if (t !== "select") selected = -1;
  render();
}

const styleBtn = document.getElementById("styleBtn");
const styleDot = document.getElementById("styleDot");
const pop = document.getElementById("pop");
const DOT = { 2: 10, 4: 13, 7: 16 };

function showStyle() {
  styleDot.style.background = color;
  styleDot.style.width = styleDot.style.height = `${DOT[size] || 13}px`;
}

function togglePop(open = pop.hidden) {
  pop.hidden = !open;
  styleBtn.classList.toggle("on", open);
}

styleBtn.addEventListener("click", () => togglePop());
document.addEventListener("mousedown", (e) => {
  if (!pop.hidden && !e.target.closest?.(".style")) togglePop(false);
});

function setColor(c) {
  color = c;
  showStyle();
  [...colorBox.children].forEach((b) => b.classList.toggle("on", b.title === c));
  const o = objects[selected];
  if (o && "color" in o) {
    record();
    o.color = c;
    render();
  }
}

function setSize(s) {
  size = s;
  showStyle();
  sizeButtons.forEach((b) => b.classList.toggle("on", Number(b.dataset.size) === s));
  const o = objects[selected];
  if (o && "size" in o) {
    record();
    o.size = s;
    render();
  }
}

toolButtons.forEach((b) => b.addEventListener("click", () => setTool(b.dataset.tool)));
sizeButtons.forEach((b) => b.addEventListener("click", () => setSize(Number(b.dataset.size))));
setColor(color);

// ---------- history ----------

function snapshot() {
  return JSON.stringify({ objects, crop });
}

function record() {
  past.push(snapshot());
  if (past.length > 200) past.shift();
  future = [];
  updateUndo();
}

function restore(state) {
  const s = JSON.parse(state);
  objects = s.objects;
  crop = s.crop;
  selected = -1;
  render();
}

function undo() {
  commitText();
  if (!past.length) return;
  future.push(snapshot());
  restore(past.pop());
  updateUndo();
}

function redo() {
  if (!future.length) return;
  past.push(snapshot());
  restore(future.pop());
  updateUndo();
}

function updateUndo() {
  undoButton.disabled = !past.length;
  redoButton.disabled = !future.length;
}

undoButton.addEventListener("click", undo);
redoButton.addEventListener("click", redo);

// ---------- geometry ----------

const px = (points) => points * unit; // sizes are in points, drawn in pixels

function strokeWidth(o) {
  return px(o.size * (o.type === "highlight" ? 4 : 1));
}

function box(o) {
  return { x: Math.min(o.x, o.x + o.w), y: Math.min(o.y, o.y + o.h), w: Math.abs(o.w), h: Math.abs(o.h) };
}

function control(o) {
  return o.cx != null ? { x: o.cx, y: o.cy } : { x: (o.x1 + o.x2) / 2, y: (o.y1 + o.y2) / 2 };
}

function textFont(o) {
  return `700 ${px(o.size * 3 + 10)}px -apple-system, BlinkMacSystemFont, "SF Pro Text", sans-serif`;
}

function textBox(o) {
  ctx.font = textFont(o);
  const lines = o.text.split("\n");
  const lh = px(o.size * 3 + 10) * 1.2;
  const w = Math.max(...lines.map((l) => ctx.measureText(l).width), px(10));
  const pad = px(6);
  return { x: o.x - pad, y: o.y - pad, w: w + pad * 2, h: lines.length * lh + pad * 2 };
}

function counterRadius(o) {
  return px(o.size * 2 + 9);
}

function bounds(o) {
  if (BOX_TYPES.has(o.type)) return box(o);
  if (LINE_TYPES.has(o.type)) {
    const c = control(o);
    const xs = [o.x1, o.x2, c.x], ys = [o.y1, o.y2, c.y];
    return { x: Math.min(...xs), y: Math.min(...ys), w: Math.max(...xs) - Math.min(...xs), h: Math.max(...ys) - Math.min(...ys) };
  }
  if (o.type === "text") return textBox(o);
  if (o.type === "counter") {
    const r = counterRadius(o);
    return { x: o.x - r, y: o.y - r, w: r * 2, h: r * 2 };
  }
  const xs = o.points.map((p) => p[0]), ys = o.points.map((p) => p[1]);
  return { x: Math.min(...xs), y: Math.min(...ys), w: Math.max(...xs) - Math.min(...xs), h: Math.max(...ys) - Math.min(...ys) };
}

function distToSegment(p, a, b) {
  const dx = b.x - a.x, dy = b.y - a.y;
  const t = Math.max(0, Math.min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / (dx * dx + dy * dy || 1)));
  return Math.hypot(p.x - (a.x + t * dx), p.y - (a.y + t * dy));
}

function curvePoints(o, n = 24) {
  const c = control(o), out = [];
  for (let i = 0; i <= n; i++) {
    const t = i / n, u = 1 - t;
    out.push({ x: u * u * o.x1 + 2 * u * t * c.x + t * t * o.x2, y: u * u * o.y1 + 2 * u * t * c.y + t * t * o.y2 });
  }
  return out;
}

function hits(o, p) {
  const slack = px(6) + strokeWidth(o) / 2;
  if (LINE_TYPES.has(o.type)) {
    const pts = curvePoints(o);
    return pts.some((a, i) => i && distToSegment(p, pts[i - 1], a) <= slack);
  }
  if (o.type === "pencil" || o.type === "highlight") {
    return o.points.some((a, i) => i && distToSegment(p, { x: o.points[i - 1][0], y: o.points[i - 1][1] }, { x: a[0], y: a[1] }) <= slack);
  }
  const b = bounds(o);
  if (o.type === "rect" || o.type === "ellipse") {
    // Outlines are picked on the line, so marks inside stay reachable.
    const inside = p.x >= b.x - slack && p.x <= b.x + b.w + slack && p.y >= b.y - slack && p.y <= b.y + b.h + slack;
    const deep = p.x > b.x + slack && p.x < b.x + b.w - slack && p.y > b.y + slack && p.y < b.y + b.h - slack;
    return inside && !deep;
  }
  return p.x >= b.x && p.x <= b.x + b.w && p.y >= b.y && p.y <= b.y + b.h;
}

function handles(o) {
  if (BOX_TYPES.has(o.type)) {
    const b = box(o);
    return [
      { id: "nw", x: b.x, y: b.y }, { id: "ne", x: b.x + b.w, y: b.y },
      { id: "sw", x: b.x, y: b.y + b.h }, { id: "se", x: b.x + b.w, y: b.y + b.h },
    ];
  }
  if (LINE_TYPES.has(o.type)) {
    const c = control(o);
    const list = [{ id: "p1", x: o.x1, y: o.y1 }, { id: "p2", x: o.x2, y: o.y2 }];
    if (o.type === "arrow") list.push({ id: "c", x: c.x, y: c.y });
    return list;
  }
  return [];
}

function handleAt(p) {
  const o = objects[selected];
  if (!o) return null;
  const r = 7 / view;
  return handles(o).find((h) => Math.hypot(h.x - p.x, h.y - p.y) <= r) || null;
}

// ---------- drawing ----------

function drawArrowHead(c, tip, from, w, col) {
  const ang = Math.atan2(tip.y - from.y, tip.x - from.x);
  const len = w * 3.2 + px(6);
  c.fillStyle = col;
  c.beginPath();
  c.moveTo(tip.x, tip.y);
  c.lineTo(tip.x - len * Math.cos(ang - 0.45), tip.y - len * Math.sin(ang - 0.45));
  c.lineTo(tip.x - len * Math.cos(ang + 0.45), tip.y - len * Math.sin(ang + 0.45));
  c.closePath();
  c.fill();
}

function roundRect(c, b, r) {
  c.beginPath();
  c.roundRect(b.x, b.y, b.w, b.h, Math.min(r, b.w / 2, b.h / 2));
}

function drawObject(c, o) {
  c.save();
  c.lineCap = "round";
  c.lineJoin = "round";
  const w = strokeWidth(o);
  switch (o.type) {
    case "rect": {
      c.strokeStyle = o.color; c.lineWidth = w;
      roundRect(c, box(o), px(4)); c.stroke(); break;
    }
    case "fill": {
      c.fillStyle = o.color;
      roundRect(c, box(o), px(4)); c.fill(); break;
    }
    case "ellipse": {
      const b = box(o);
      c.strokeStyle = o.color; c.lineWidth = w;
      c.beginPath(); c.ellipse(b.x + b.w / 2, b.y + b.h / 2, b.w / 2, b.h / 2, 0, 0, Math.PI * 2); c.stroke(); break;
    }
    case "line": {
      c.strokeStyle = o.color; c.lineWidth = w;
      c.beginPath(); c.moveTo(o.x1, o.y1); c.lineTo(o.x2, o.y2); c.stroke(); break;
    }
    case "arrow": {
      const k = control(o);
      const tip = { x: o.x2, y: o.y2 };
      const headLen = w * 3.2 + px(6);
      // Stop the shaft inside the head so the tip stays sharp.
      const ang = Math.atan2(tip.y - k.y, tip.x - k.x);
      const end = { x: tip.x - Math.cos(ang) * headLen * 0.6, y: tip.y - Math.sin(ang) * headLen * 0.6 };
      c.strokeStyle = o.color; c.lineWidth = w;
      c.beginPath(); c.moveTo(o.x1, o.y1); c.quadraticCurveTo(k.x, k.y, end.x, end.y); c.stroke();
      drawArrowHead(c, tip, k, w, o.color); break;
    }
    case "pencil":
    case "highlight": {
      c.strokeStyle = o.color; c.lineWidth = w;
      if (o.type === "highlight") { c.globalAlpha = 0.35; c.lineCap = "butt"; c.globalCompositeOperation = "multiply"; }
      c.beginPath();
      o.points.forEach(([x, y], i) => (i ? c.lineTo(x, y) : c.moveTo(x, y)));
      c.stroke(); break;
    }
    case "counter": {
      const r = counterRadius(o);
      c.fillStyle = o.color;
      c.shadowColor = "rgba(0,0,0,0.25)"; c.shadowBlur = px(3); c.shadowOffsetY = px(1);
      c.beginPath(); c.arc(o.x, o.y, r, 0, Math.PI * 2); c.fill();
      c.shadowColor = "transparent";
      c.lineWidth = px(1.5); c.strokeStyle = "#fff"; c.stroke();
      c.fillStyle = o.color === "#FFFFFF" || o.color === "#FFCC00" ? "#1D1D1F" : "#fff";
      c.font = `700 ${r * 1.1}px -apple-system, BlinkMacSystemFont, sans-serif`;
      c.textAlign = "center"; c.textBaseline = "middle";
      c.fillText(String(o.n), o.x, o.y + r * 0.04); break;
    }
    case "text": {
      if (o.text === "") break;
      const lh = px(o.size * 3 + 10) * 1.2;
      c.font = textFont(o);
      c.textBaseline = "top";
      c.lineWidth = px(3);
      c.strokeStyle = o.color === "#FFFFFF" ? "rgba(0,0,0,0.6)" : "#fff";
      o.text.split("\n").forEach((line, i) => {
        c.strokeText(line, o.x, o.y + i * lh);
        c.fillStyle = o.color;
        c.fillText(line, o.x, o.y + i * lh);
      });
      break;
    }
  }
  c.restore();
}

/** Pixelate works on the screenshot itself, under every mark. */
// Each pixelated area's tiny copy, rebuilt only when its box changes, so
// dragging another mark does not re-sample every area each frame.
const pixelCache = new WeakMap();

function drawRedaction(c, o) {
  const b = box(o);
  if (b.w < 1 || b.h < 1) return;
  c.save();
  c.beginPath(); c.rect(b.x, b.y, b.w, b.h); c.clip();
  const cell = px(7);
  const tw = Math.max(1, Math.round(b.w / cell)), th = Math.max(1, Math.round(b.h / cell));
  const key = `${b.x},${b.y},${b.w},${b.h},${tw},${th}`;
  let cached = pixelCache.get(o);
  if (!cached || cached.key !== key) {
    const tiny = document.createElement("canvas");
    tiny.width = tw; tiny.height = th;
    tiny.getContext("2d").drawImage(image, b.x, b.y, b.w, b.h, 0, 0, tw, th);
    cached = { key, tiny };
    pixelCache.set(o, cached);
  }
  const tiny = cached.tiny;
  c.imageSmoothingEnabled = false;
  c.drawImage(tiny, 0, 0, tw, th, b.x, b.y, b.w, b.h);
  c.restore();
}

function drawSpotlights(c, list) {
  if (!list.length) return;
  c.save();
  c.fillStyle = "rgba(0,0,0,0.5)";
  c.beginPath();
  c.rect(0, 0, image.naturalWidth, image.naturalHeight);
  list.forEach((o) => {
    const b = box(o);
    c.roundRect(b.x, b.y, b.w, b.h, px(6));
  });
  c.fill("evenodd");
  c.restore();
}

/** Draws the picture and every mark. `ui` adds crop shading and handles. */
function paint(c, ui) {
  c.drawImage(image, 0, 0);
  objects.filter((o) => o.type === "pixelate").forEach((o) => drawRedaction(c, o));
  drawSpotlights(c, objects.filter((o) => o.type === "spotlight"));
  objects.forEach((o, i) => {
    if (i === editingText) return;
    if (!["pixelate", "spotlight"].includes(o.type)) drawObject(c, o);
  });
  if (!ui) return;

  if (crop) {
    c.save();
    c.fillStyle = "rgba(0,0,0,0.55)";
    c.beginPath();
    c.rect(0, 0, image.naturalWidth, image.naturalHeight);
    c.rect(crop.x, crop.y, crop.w, crop.h);
    c.fill("evenodd");
    c.setLineDash([px(4), px(3)]);
    c.lineWidth = 1 / view;
    c.strokeStyle = "#fff";
    c.strokeRect(crop.x, crop.y, crop.w, crop.h);
    c.restore();
  }

  const o = objects[selected];
  if (o) {
    const b = bounds(o);
    c.save();
    c.strokeStyle = "#0A84FF";
    c.lineWidth = 1 / view;
    const pad = 5 / view;
    if (!LINE_TYPES.has(o.type)) c.strokeRect(b.x - pad, b.y - pad, b.w + pad * 2, b.h + pad * 2);
    handles(o).forEach((h) => {
      c.fillStyle = "#fff";
      c.beginPath(); c.arc(h.x, h.y, 5 / view, 0, Math.PI * 2); c.fill();
      c.lineWidth = 1.5 / view; c.stroke();
    });
    c.restore();
  }
}

// At most one paint per screen frame, however fast the mouse reports.
let frame = 0;
function render() {
  if (!image || frame) return;
  frame = requestAnimationFrame(() => {
    frame = 0;
    paint(ctx, true);
  });
}

// ---------- pointer ----------

function toImage(e) {
  const r = canvas.getBoundingClientRect();
  return { x: ((e.clientX - r.left) / r.width) * canvas.width, y: ((e.clientY - r.top) / r.height) * canvas.height };
}

function topObjectAt(p) {
  for (let i = objects.length - 1; i >= 0; i--) if (hits(objects[i], p)) return i;
  return -1;
}

canvas.addEventListener("mousedown", (e) => {
  if (!image) return;
  commitText();
  const p = toImage(e);
  const h = handleAt(p);
  if (h) {
    record();
    gesture = { kind: "handle", id: h.id, start: p, orig: structuredClone(objects[selected]) };
    return;
  }
  const freehand = tool === "pencil" || tool === "highlight";
  const hit = freehand || tool === "crop" ? -1 : topObjectAt(p);
  if (hit >= 0 || tool === "select") {
    selected = hit;
    if (hit >= 0) {
      record();
      gesture = { kind: "move", start: p, orig: structuredClone(objects[hit]) };
    }
    render();
    return;
  }

  if (tool === "crop") {
    record();
    gesture = { kind: "crop", start: p };
    crop = { x: p.x, y: p.y, w: 0, h: 0 };
    return;
  }
  if (tool === "text") {
    // Without this the click's own default action takes focus back from
    // the typing box straight after it opens, and the empty text is dropped.
    e.preventDefault();
    record();
    objects.push({ type: "text", x: p.x, y: p.y, text: "", color, size });
    selected = objects.length - 1;
    startTyping(selected);
    return;
  }
  if (tool === "counter") {
    record();
    const n = objects.filter((o) => o.type === "counter").reduce((m, o) => Math.max(m, o.n), 0) + 1;
    objects.push({ type: "counter", x: p.x, y: p.y, n, color, size });
    selected = objects.length - 1;
    render();
    return;
  }

  record();
  let o;
  if (LINE_TYPES.has(tool)) o = { type: tool, x1: p.x, y1: p.y, x2: p.x, y2: p.y, color, size };
  else if (freehand) o = { type: tool, points: [[p.x, p.y]], color: tool === "highlight" && color === COLORS[0] ? "#FFCC00" : color, size };
  else o = { type: tool, x: p.x, y: p.y, w: 0, h: 0, color, size };
  objects.push(o);
  selected = objects.length - 1;
  gesture = { kind: "create", start: p, curve: e.altKey };
});

window.addEventListener("mousemove", (e) => {
  if (!gesture || !image) return;
  const p = toImage(e);
  const o = objects[selected];
  const dx = p.x - gesture.start.x, dy = p.y - gesture.start.y;

  if (gesture.kind === "crop") {
    crop = box({ x: gesture.start.x, y: gesture.start.y, w: dx, h: dy });
  } else if (gesture.kind === "create") {
    if (LINE_TYPES.has(o.type)) {
      o.x2 = p.x; o.y2 = p.y;
      if (e.shiftKey) snap45(o);
      if (o.type === "arrow" && (gesture.curve || e.altKey)) {
        // ⌥: bend the arrow, bulging to the left of its direction.
        const mx = (o.x1 + o.x2) / 2, my = (o.y1 + o.y2) / 2;
        o.cx = mx - (o.y2 - o.y1) * 0.25; o.cy = my + (o.x2 - o.x1) * 0.25;
      } else { delete o.cx; delete o.cy; }
    } else if (o.points) {
      o.points.push([p.x, p.y]);
    } else {
      o.w = dx; o.h = dy;
      if (e.shiftKey) { const m = Math.max(Math.abs(dx), Math.abs(dy)); o.w = Math.sign(dx || 1) * m; o.h = Math.sign(dy || 1) * m; }
    }
  } else if (gesture.kind === "move") {
    const g = gesture.orig;
    if ("x1" in g) {
      Object.assign(o, { x1: g.x1 + dx, y1: g.y1 + dy, x2: g.x2 + dx, y2: g.y2 + dy });
      if (g.cx != null) { o.cx = g.cx + dx; o.cy = g.cy + dy; }
    } else if (g.points) {
      o.points = g.points.map(([x, y]) => [x + dx, y + dy]);
    } else {
      o.x = g.x + dx; o.y = g.y + dy;
    }
  } else if (gesture.kind === "handle") {
    const g = gesture.orig;
    if (gesture.id === "p1") { o.x1 = p.x; o.y1 = p.y; }
    else if (gesture.id === "p2") { o.x2 = p.x; o.y2 = p.y; }
    else if (gesture.id === "c") { o.cx = p.x; o.cy = p.y; }
    else {
      const b = box(g);
      const left = gesture.id.includes("w") ? p.x : b.x;
      const right = gesture.id.includes("e") ? p.x : b.x + b.w;
      const top = gesture.id.includes("n") ? p.y : b.y;
      const bottom = gesture.id.includes("s") ? p.y : b.y + b.h;
      Object.assign(o, { x: left, y: top, w: right - left, h: bottom - top });
    }
  }
  render();
});

window.addEventListener("mouseup", () => {
  if (!gesture) return;
  const o = objects[selected];
  if (gesture.kind === "create" && o) {
    const b = bounds(o);
    const tooSmall = o.points ? o.points.length < 2 : Math.max(b.w, b.h) < px(3);
    if (tooSmall) {
      objects.pop();
      selected = -1;
      past.pop();
      updateUndo();
    } else if (BOX_TYPES.has(o.type)) {
      Object.assign(o, box(o));
    }
  }
  if (gesture.kind === "crop") {
    if (!crop || crop.w < px(4) || crop.h < px(4)) crop = null;
    else crop = clampToImage(crop);
    setTool("select");
  }
  gesture = null;
  render();
});

canvas.addEventListener("dblclick", (e) => {
  const i = topObjectAt(toImage(e));
  if (i >= 0 && objects[i].type === "text") {
    record();
    selected = i;
    startTyping(i);
  }
});

function snap45(o) {
  const ang = Math.atan2(o.y2 - o.y1, o.x2 - o.x1);
  const step = Math.PI / 4;
  const a = Math.round(ang / step) * step;
  const len = Math.hypot(o.x2 - o.x1, o.y2 - o.y1);
  o.x2 = o.x1 + Math.cos(a) * len;
  o.y2 = o.y1 + Math.sin(a) * len;
}

function clampToImage(b) {
  const x = Math.max(0, b.x), y = Math.max(0, b.y);
  return { x, y, w: Math.min(image.naturalWidth, b.x + b.w) - x, h: Math.min(image.naturalHeight, b.y + b.h) - y };
}

// ---------- text ----------

function startTyping(i) {
  const o = objects[i];
  editingText = i;
  const r = canvas.getBoundingClientRect();
  const scale = r.width / canvas.width;
  typing.hidden = false;
  typing.value = o.text;
  Object.assign(typing.style, {
    left: `${o.x * scale}px`,
    top: `${o.y * scale}px`,
    fontSize: `${px(o.size * 3 + 10) * scale}px`,
    color: o.color === "#FFFFFF" ? "#1D1D1F" : o.color,
  });
  fitTyping();
  render();
  typing.focus();
}

function fitTyping() {
  typing.style.width = "0px";
  typing.style.height = "0px";
  typing.style.width = `${Math.max(typing.scrollWidth + 8, 40)}px`;
  typing.style.height = `${typing.scrollHeight}px`;
}

typing.addEventListener("input", fitTyping);
typing.addEventListener("keydown", (e) => {
  e.stopPropagation();
  if (e.key === "Escape" || (e.key === "Enter" && !e.shiftKey)) {
    e.preventDefault();
    commitText();
  }
});
typing.addEventListener("blur", () => commitText());

function commitText() {
  if (editingText < 0) return;
  const o = objects[editingText];
  o.text = typing.value.replace(/\s+$/, "");
  typing.hidden = true;
  if (!o.text) {
    objects.splice(editingText, 1);
    selected = -1;
  }
  editingText = -1;
  render();
}

// ---------- keys ----------

document.addEventListener("keydown", (e) => {
  if (editingText >= 0) return;
  const k = e.key.toLowerCase();
  if (e.metaKey && k === "z") {
    e.preventDefault();
    e.shiftKey ? redo() : undo();
  } else if (e.metaKey && k === "c") {
    e.preventDefault();
    exportAs("copy");
  } else if (e.metaKey && k === "s") {
    e.preventDefault();
    exportAs("save");
  } else if (e.metaKey && e.key === "Enter") {
    e.preventDefault();
    exportAs("done");
  } else if ((e.key === "Backspace" || e.key === "Delete") && selected >= 0) {
    e.preventDefault();
    record();
    objects.splice(selected, 1);
    selected = -1;
    render();
  } else if (e.key === "Escape") {
    togglePop(false);
    toggleBgPop(false);
    selected = -1;
    render();
  } else if (!e.metaKey && !e.ctrlKey && KEYS[k]) {
    setTool(KEYS[k]);
  }
});

// ---------- export ----------

/** The picture as it stands, marks and backdrop included, as PNG bytes. */
async function pngBytes() {
  commitText();
  const area = crop || { x: 0, y: 0, w: image.naturalWidth, h: image.naturalHeight };
  const blob = await new Promise((done) => finished(area).toBlob(done, "image/png"));
  return new Uint8Array(await blob.arrayBuffer());
}

/** Copy, Save to Desktop, or Done (keep the changes in the screenshot). */
async function exportAs(how) {
  if (!image) return;
  try {
    const bytes = await pngBytes();
    if (how === "copy") {
      await invoke("editor_copy", bytes);
      copied(copyBtn);
      status.textContent = "Copied. Paste it anywhere with ⌘V.";
    } else if (how === "done") {
      await invoke("editor_done", bytes, { headers: { "shot-id": String(shotId) } });
      back();
    } else {
      const path = await invoke("editor_save", bytes);
      status.textContent = `Saved to ${String(path).split("/").slice(-2).join("/")}`;
    }
  } catch (err) {
    status.textContent = `That did not work: ${err}`;
  }
}

const copyBtn = document.getElementById("copy");

/** The button says "Copied" for a moment: the feedback that it worked. */
function copied(btn) {
  clearTimeout(btn._t);
  btn.textContent = "Copied";
  btn._t = setTimeout(() => (btn.textContent = "Copy"), 1400);
}

copyBtn.addEventListener("click", () => exportAs("copy"));
document.getElementById("done").addEventListener("click", () => exportAs("done"));
document.getElementById("save").addEventListener("click", () => exportAs("save"));

// ---------- open ----------

function fit() {
  if (!image) return;
  const room = { w: stage.clientWidth - 56, h: stage.clientHeight - 56 };
  const look = backdropLook(image.naturalWidth, image.naturalHeight);
  const pad = look ? look.pad : 0;
  view = Math.min(1 / unit, room.w / (image.naturalWidth + pad * 2), room.h / (image.naturalHeight + pad * 2));
  canvas.style.width = `${image.naturalWidth * view}px`;
  canvas.style.height = `${image.naturalHeight * view}px`;
  // The background, previewed with CSS at the same proportions as export.
  paper.style.padding = look ? `${pad * view}px` : "";
  paper.style.background = look ? `linear-gradient(135deg, ${look.from}, ${look.to})` : "";
  canvas.style.borderRadius = look ? `${look.radius * view}px` : "";
  canvas.style.boxShadow = look ? `0 ${look.dy * view}px ${look.blur * view}px rgba(0, 0, 0, 0.28)` : "";
}

// ---------- background ----------

// A screenshot set on a backdrop, with padding, rounded corners and a soft
// shadow, for sharing. The choice is remembered for the next screenshot.
const BACKDROPS = [
  { name: "None" },
  { name: "Mist", from: "#EEF2F8", to: "#C8D3E4" },
  { name: "Sky", from: "#8EC5FF", to: "#3A6FE0" },
  { name: "Dusk", from: "#F7B2C0", to: "#8B7CF0" },
  { name: "Sunset", from: "#FFC97A", to: "#FF5F6D" },
  { name: "Mint", from: "#B5EBD4", to: "#2FA58F" },
  { name: "Graphite", from: "#62666F", to: "#23252A" },
  { name: "White", from: "#FFFFFF", to: "#EEEEF1" },
];
/** Padding, as a share of the picture's longer side. */
const PADS = { s: 0.04, m: 0.08, l: 0.13 };

// Every picture opens without a background; only the size is remembered.
let backdrop = 0;
localStorage.removeItem("backdrop"); // remembered by 0.3.0 and earlier
let padKey = localStorage.getItem("pad") || "m";

/** Sizes in image pixels for a picture of w × h; null with no backdrop. */
function backdropLook(w, h) {
  const b = BACKDROPS[backdrop];
  if (!b?.from) return null;
  const long = Math.max(w, h);
  return { from: b.from, to: b.to, pad: Math.round(long * PADS[padKey]), radius: long * 0.012, blur: long * 0.035, dy: long * 0.012 };
}

const paper = document.getElementById("paper");
const bgBtn = document.getElementById("bgBtn");
const bgPop = document.getElementById("bgPop");
const backdropsEl = document.getElementById("backdrops");
const padsEl = document.getElementById("pads");

BACKDROPS.forEach((b, i) => {
  const btn = document.createElement("button");
  btn.type = "button";
  btn.title = b.name;
  if (b.from) btn.style.background = `linear-gradient(135deg, ${b.from}, ${b.to})`;
  else btn.textContent = "None";
  btn.addEventListener("click", () => setBackdrop(i, padKey));
  backdropsEl.append(btn);
});
padsEl.querySelectorAll("button").forEach((btn) => btn.addEventListener("click", () => setBackdrop(backdrop, btn.dataset.pad)));

function setBackdrop(i, pad) {
  backdrop = i;
  padKey = pad;
  localStorage.setItem("pad", pad);
  showBackdrop();
  fit();
  render();
}

function showBackdrop() {
  [...backdropsEl.children].forEach((b, i) => b.classList.toggle("on", i === backdrop));
  padsEl.querySelectorAll("button").forEach((b) => b.classList.toggle("on", b.dataset.pad === padKey));
  padsEl.setAttribute("aria-disabled", String(!BACKDROPS[backdrop].from));
  bgBtn.classList.toggle("set", Boolean(BACKDROPS[backdrop].from));
}
showBackdrop();

function toggleBgPop(open = bgPop.hidden) {
  bgPop.hidden = !open;
  bgBtn.classList.toggle("on", open);
}
bgBtn.addEventListener("click", () => toggleBgPop());
document.addEventListener("mousedown", (e) => {
  if (!bgPop.hidden && !e.target.closest?.(".bgwrap")) toggleBgPop(false);
});

/** The finished picture: the marks, then the backdrop around them. */
function finished(area) {
  const out = document.createElement("canvas");
  const look = backdropLook(area.w, area.h);
  const p = look ? look.pad : 0;
  out.width = Math.round(area.w + p * 2);
  out.height = Math.round(area.h + p * 2);
  const c = out.getContext("2d");
  if (look) {
    const g = c.createLinearGradient(0, 0, out.width, out.height);
    g.addColorStop(0, look.from);
    g.addColorStop(1, look.to);
    c.fillStyle = g;
    c.fillRect(0, 0, out.width, out.height);
    c.save();
    c.shadowColor = "rgba(0, 0, 0, 0.28)";
    c.shadowBlur = look.blur;
    c.shadowOffsetY = look.dy;
    c.fillStyle = "#fff";
    c.beginPath();
    c.roundRect(p, p, area.w, area.h, look.radius);
    c.fill();
    c.restore();
    c.beginPath();
    c.roundRect(p, p, area.w, area.h, look.radius);
    c.clip();
  }
  c.translate(p - area.x, p - area.y);
  paint(c, false);
  return out;
}

window.addEventListener("resize", () => {
  fit();
  render();
});

// The editor is a page of the Library window: it opens on
// editor.html?id=<screenshot>&scale=<pixels per point>, and Back returns to
// the Library's Screenshots.
function back() {
  location.replace("library.html#shots");
}
document.getElementById("back").addEventListener("click", back);
document.addEventListener("keydown", (e) => {
  if (e.metaKey && (e.key === "[" || e.key === "ArrowLeft") && document.activeElement !== typing) {
    e.preventDefault();
    back();
  }
});

async function openShot(src, scale) {
  unit = scale || 2;
  const img = new Image();
  // Asked for as a shared resource, so the canvas it is drawn on can be
  // exported (the page and the picture are on different origins).
  img.crossOrigin = "anonymous";
  img.src = src;
  await img.decode();
  image = img;
  canvas.width = img.naturalWidth;
  canvas.height = img.naturalHeight;
  objects = [];
  crop = null;
  selected = -1;
  past = [];
  future = [];
  updateUndo();
  setTool("arrow");
  fit();
  render();
  status.textContent = "Every mark stays editable: select, drag, resize, recolour, delete";
}

const params = new URLSearchParams(location.search);
/** The screenshot being edited; Done saves back into it. */
const shotId = Number(params.get("id"));
if (/^\d+$/.test(params.get("id") || "")) {
  openShot(`copycat://localhost/shot/${params.get("id")}`, Number(params.get("scale")) || 2);
}

updateUndo();
