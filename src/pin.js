// A pinned screenshot. Drag anywhere to move it (the page is a drag
// region); resize from the window's edges. See-through: the half-circle
// button steps through 100 / 70 / 40 %, or keys 1–9 and 0 set 10–100 %.
// ⌘C copies the screenshot; esc or × closes the pin.

const { invoke } = window.__TAURI__.core;

const pin = document.getElementById("pin");
const level = document.getElementById("level");
const id = Number(new URLSearchParams(location.search).get("id"));
const STEPS = [1, 0.7, 0.4];

document.getElementById("img").src = `copycat://localhost/shot/${id}`;

let opacity = 1;
let levelTimer;
function setOpacity(v) {
  opacity = Math.min(1, Math.max(0.1, v));
  pin.style.opacity = String(opacity);
  level.textContent = `${Math.round(opacity * 100)}%`;
  level.classList.add("on");
  clearTimeout(levelTimer);
  levelTimer = setTimeout(() => level.classList.remove("on"), 900);
}

function close() {
  invoke("close_pin");
}

document.getElementById("close").addEventListener("click", close);
document.getElementById("fade").addEventListener("click", () => {
  const next = STEPS.find((s) => s < opacity - 0.01) ?? STEPS[0];
  setOpacity(next);
});

document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") close();
  else if (e.metaKey && e.key === "c") invoke("thumb_copy", { id });
  else if (/^[0-9]$/.test(e.key) && !e.metaKey) setOpacity(e.key === "0" ? 1 : Number(e.key) / 10);
});
