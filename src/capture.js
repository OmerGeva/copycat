// Capture overlay. Rust shows it, see-through, over one display and
// sends "capture-start"; everything here is in that display's points.
//
// Area: drag, and letting go captures (as macOS's own ⇧⌘4 does).
// Window: hover a window, click to capture it. Screen: click.
// Text (⇧⌘2): drag over text; it is read on this Mac and copied.
// Space switches Area ↔ Window; esc cancels.

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const frozen = document.getElementById("frozen");
const sel = document.getElementById("sel");
const dims = document.getElementById("dims");
const loupe = document.getElementById("loupe");
const lctx = loupe.getContext("2d");
const hint = document.getElementById("hint");
const modeButtons = [...document.querySelectorAll(".modes button")];

const MIN = 4; // points; a smaller drag is a click
const ZOOM = 8;
// Fixed markup (no outside text), so innerHTML is safe here.
const HINTS = {
  area: "Drag to capture<span>·</span><kbd>space</kbd> windows<span>·</span><kbd>esc</kbd> cancel",
  window: "Click a window<span>·</span><kbd>space</kbd> area<span>·</span><kbd>esc</kbd> cancel",
  screen: "Click to capture the screen<span>·</span><kbd>esc</kbd> cancel",
  text: "Drag over text to copy it<span>·</span><kbd>esc</kbd> cancel",
};

let shot = null; // { scale, windows }
let mode = "area";
let rect = null; // chosen area { x, y, w, h }
let drag = null; // { kind: "new" | "move" | corner, x0, y0, start }
let hoverWin = null;
let pointer = { x: 0, y: 0 };

/** Area and Text are both chosen by dragging out a rectangle. */
function dragsArea() {
  return mode === "area" || mode === "text";
}

function setMode(m) {
  mode = m;
  modeButtons.forEach((b) => b.classList.toggle("on", b.dataset.mode === m));
  hint.innerHTML = HINTS[m];
  rect = null;
  hoverWin = null;
  draw();
}

function norm(r) {
  return {
    x: Math.min(r.x, r.x + r.w),
    y: Math.min(r.y, r.y + r.h),
    w: Math.abs(r.w),
    h: Math.abs(r.h),
  };
}

function draw() {
  const r = dragsArea() ? rect : mode === "window" ? hoverWin : { x: 0, y: 0, w: innerWidth, h: innerHeight };
  sel.hidden = !r || (mode === "screen");
  // The selection dims everything outside itself; with nothing chosen yet
  // the whole screen is dimmed. Screen mode captures everything: no dim.
  document.getElementById("shade").hidden = mode === "screen" || !sel.hidden;
  dims.hidden = !r;
  if (r && mode !== "screen") {
    Object.assign(sel.style, { left: `${r.x}px`, top: `${r.y}px`, width: `${r.w}px`, height: `${r.h}px` });
    sel.classList.toggle("window", mode === "window");
  }
  if (r) {
    dims.textContent = `${Math.round(r.w)} × ${Math.round(r.h)}${mode === "window" && r.owner ? `  ${r.owner}` : ""}`;
    const below = r.y + r.h + 8 + 22 < innerHeight;
    dims.style.left = `${Math.min(Math.max(r.x, 6), innerWidth - 160)}px`;
    dims.style.top = `${below ? r.y + r.h + 8 : Math.max(r.y - 30, 6)}px`;
  }
  drawLoupe();
}

/** A magnified view of the pixels around the pointer, in area mode. */
function drawLoupe() {
  const show = dragsArea() && shot && frozen.complete && frozen.naturalWidth;
  loupe.hidden = !show;
  if (!show) return;
  const s = shot.scale;
  const px = 12; // points across
  const sx = (pointer.x - px / 2) * s;
  const sy = (pointer.y - px / 2) * s;
  lctx.imageSmoothingEnabled = false;
  lctx.clearRect(0, 0, 192, 192);
  lctx.drawImage(frozen, sx, sy, px * s, px * s, 0, 0, 192, 192);
  lctx.strokeStyle = "rgba(0,0,0,0.08)";
  lctx.lineWidth = 1;
  const step = 192 / (px * s);
  lctx.beginPath();
  for (let i = 0; i <= px * s; i++) {
    lctx.moveTo(i * step, 0); lctx.lineTo(i * step, 192);
    lctx.moveTo(0, i * step); lctx.lineTo(192, i * step);
  }
  lctx.stroke();
  lctx.strokeStyle = "#0a84ff";
  lctx.lineWidth = 2;
  lctx.strokeRect(96 - step / 2, 96 - step / 2, step, step);
  // Keep it beside the pointer, on screen.
  const size = 120;
  const lx = pointer.x + 24 + size > innerWidth ? pointer.x - 24 - size : pointer.x + 24;
  const ly = pointer.y + 24 + size > innerHeight ? pointer.y - 24 - size : pointer.y + 24;
  loupe.style.left = `${lx}px`;
  loupe.style.top = `${ly}px`;
}

/** True when an event happened on the mode bar (not the screen). */
function onBar(e) {
  return e.target instanceof Element && e.target.closest(".modebar") !== null;
}

function windowAt(x, y) {
  return shot?.windows.find((w) => x >= w.x && x < w.x + w.w && y >= w.y && y < w.y + w.h) || null;
}

function capture() {
  if (dragsArea() && rect && rect.w >= MIN && rect.h >= MIN) {
    const r = rect;
    const command = mode === "text" ? "capture_text" : "capture_area";
    reset();
    invoke(command, { x: r.x, y: r.y, w: r.w, h: r.h });
  } else if (mode === "window" && hoverWin) {
    const id = hoverWin.id;
    reset();
    invoke("capture_window", { id });
  } else if (mode === "screen") {
    reset();
    invoke("capture_screen");
  }
}

document.addEventListener("mousedown", (e) => {
  if (onBar(e)) return;
  if (!dragsArea()) return;
  const corner = e.target instanceof Element ? e.target.closest(".h") : null;
  if (corner && rect) {
    drag = { kind: corner.classList[1], start: { ...rect } };
  } else if (rect && e.clientX >= rect.x && e.clientX <= rect.x + rect.w && e.clientY >= rect.y && e.clientY <= rect.y + rect.h) {
    drag = { kind: "move", x0: e.clientX, y0: e.clientY, start: { ...rect } };
  } else {
    drag = { kind: "new", x0: e.clientX, y0: e.clientY };
    rect = { x: e.clientX, y: e.clientY, w: 0, h: 0 };
  }
});

// Pointer moves are drawn at most once per screen frame.
let drawQueued = false;
function drawSoon() {
  if (drawQueued) return;
  drawQueued = true;
  requestAnimationFrame(() => {
    drawQueued = false;
    draw();
  });
}

document.addEventListener("mousemove", (e) => {
  pointer = { x: e.clientX, y: e.clientY };
  if (mode === "window") hoverWin = windowAt(e.clientX, e.clientY);
  if (drag) {
    const s = drag.start;
    if (drag.kind === "new") {
      rect = norm({ x: drag.x0, y: drag.y0, w: e.clientX - drag.x0, h: e.clientY - drag.y0 });
    } else if (drag.kind === "move") {
      rect = {
        ...s,
        x: Math.min(Math.max(s.x + e.clientX - drag.x0, 0), innerWidth - s.w),
        y: Math.min(Math.max(s.y + e.clientY - drag.y0, 0), innerHeight - s.h),
      };
    } else {
      const right = s.x + s.w;
      const bottom = s.y + s.h;
      const x1 = drag.kind.includes("w") ? e.clientX : s.x;
      const x2 = drag.kind.includes("e") ? e.clientX : right;
      const y1 = drag.kind.includes("n") ? e.clientY : s.y;
      const y2 = drag.kind.includes("s") ? e.clientY : bottom;
      rect = norm({ x: x1, y: y1, w: x2 - x1, h: y2 - y1 });
    }
  }
  drawSoon();
});

document.addEventListener("mouseup", () => {
  const released = drag;
  drag = null;
  if (released?.kind === "new" && rect && (rect.w < MIN || rect.h < MIN)) rect = null;
  draw();
  // Letting go of a new area captures it straight away.
  if (released?.kind === "new" && rect) capture();
});

document.addEventListener("click", (e) => {
  if (onBar(e)) return;
  if (mode === "window" || mode === "screen") capture();
});

document.addEventListener("dblclick", () => {
  if (dragsArea()) capture();
});

document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    e.preventDefault();
    invoke("cancel_capture");
  } else if (e.key === "Enter") {
    e.preventDefault();
    capture();
  } else if (e.key === " ") {
    e.preventDefault();
    setMode(mode === "window" ? "area" : "window");
  }
});

modeButtons.forEach((b) =>
  b.addEventListener("click", (e) => {
    e.stopPropagation();
    setMode(b.dataset.mode);
  }),
);

/** Back to a blank start, so the next opening never shows this one. */
function reset() {
  rect = null;
  drag = null;
  hoverWin = null;
  frozen.removeAttribute("src");
  setMode(shot?.mode || "area");
}

listen("capture-reset", reset);

// Rust shows the window straight after this event: no waiting on a
// picture. The overlay is see-through, so the live screen shows beneath.
listen("capture-start", (e) => {
  shot = { ...e.payload, scale: 2 };
  reset();
  pointer = { x: shot.px, y: shot.py };
  draw();
});

// The magnifier's picture of the display, a moment later.
listen("capture-frozen", async (e) => {
  if (!shot || e.payload.n !== shot.n) return;
  shot.scale = e.payload.scale;
  frozen.src = `copycat://localhost/capture/${shot.n}`;
  try {
    await frozen.decode();
  } catch {}
  draw();
});
