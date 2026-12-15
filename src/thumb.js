// The corner thumbnail after a capture: Copy, Edit, close. After ⇧⌘2 it
// shows the text that was copied instead. It closes by
// itself after a few seconds unless the pointer is over it.

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const AUTO_CLOSE_MS = 7000;

const thumb = document.getElementById("thumb");
const img = document.getElementById("img");
const copy = document.getElementById("copy");

let entry = null;
let timer = 0;
let hovering = false;

function close() {
  clearTimeout(timer);
  invoke("close_thumb");
}

function armTimer() {
  clearTimeout(timer);
  if (!hovering) timer = setTimeout(close, AUTO_CLOSE_MS);
}

const textcard = document.getElementById("textcard");

listen("thumb-show", (e) => {
  entry = e.payload;
  thumb.classList.remove("text");
  textcard.hidden = true;
  img.src = `copycat://localhost/thumb/shot/${entry.id}`;
  copy.textContent = "Copy";
  armTimer();
});

thumb.addEventListener("mouseenter", () => {
  hovering = true;
  clearTimeout(timer);
});
thumb.addEventListener("mouseleave", () => {
  hovering = false;
  armTimer();
});

document.getElementById("close").addEventListener("click", close);
document.getElementById("pinbtn").addEventListener("click", () => {
  if (!entry) return;
  invoke("pin_shot", { id: entry.id });
  close();
});

// Drag the picture into any app: past a few points of movement with the
// button down, macOS takes over the drag (Rust starts it as a file).
// The thumbnail is shown without focus, so its window takes the first
// click ("acceptFirstMouse" in tauri.conf.json); else that press is lost.
const DRAG_START = 4;
let press = null;
thumb.addEventListener("mousedown", (e) => {
  if (e.button !== 0 || !entry || e.target.closest("button")) return;
  press = { x: e.clientX, y: e.clientY };
});
thumb.addEventListener("mousemove", (e) => {
  if (!press || !(e.buttons & 1)) return (press = null);
  if (Math.hypot(e.clientX - press.x, e.clientY - press.y) < DRAG_START) return;
  press = null;
  invoke("drag_shot", { id: entry.id });
});
addEventListener("mouseup", () => (press = null));

copy.addEventListener("click", async () => {
  if (!entry) return;
  await invoke("thumb_copy", { id: entry.id });
  copy.textContent = "Copied";
  setTimeout(close, 600);
});

document.getElementById("edit").addEventListener("click", () => {
  if (!entry) return;
  clearTimeout(timer);
  invoke("open_editor", { id: entry.id });
});

// After ⇧⌘2: what was read and copied (or that nothing was found).
listen("thumb-text", (e) => {
  entry = null;
  thumb.classList.add("text");
  textcard.hidden = false;
  const { text, reading } = e.payload;
  document.getElementById("tlabel").textContent = reading ? "Reading text…" : text ? "Copied text" : "No text found";
  document.getElementById("ttext").textContent = reading ? "" : text || "Try a larger area, or text with more contrast.";
  armTimer();
});
