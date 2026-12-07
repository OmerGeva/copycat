"""Renders the README screenshots from Copycat's real menu and preview code.

The two panels run as they do in the app, with a stand-in for the Tauri bridge
and made-up entries, so no real clipboard is ever involved. macOS draws the
frosted material in the app; here CSS approximates it.

Usage: python3 scripts/screenshots/make.py <work dir>
"""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SRC = ROOT / "src"
OUT = ROOT / "docs" / "screenshots"
CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"

CHROME_ID, TERM, NOTES, SAFARI, MAIL = (
    "com.google.Chrome",
    "com.apple.Terminal",
    "com.apple.Notes",
    "com.apple.Safari",
    "com.apple.mail",
)

# (text, app, bundle id, minutes ago, times copied, pinned)
ROWS = [
    ("ssh deploy@staging.example.com", "Terminal", TERM, 2900, 14, True),
    ("https://developer.apple.com/design/human-interface-guidelines", "Safari", SAFARI, 2, 1, False),
    (
        "SELECT id, email\nFROM users\nWHERE created_at > now() - interval '7 days'\nORDER BY created_at DESC;",
        "Notes", NOTES, 6, 2, False,
    ),
    ("IMAGE", "Safari", SAFARI, 9, 1, False),
    ("#FF8A3D", "Google Chrome", CHROME_ID, 14, 3, False),
    ("git rebase -i origin/main", "Terminal", TERM, 21, 4, False),
    ("Thanks, Tuesday works for me. I'll bring the numbers.", "Mail", MAIL, 33, 1, False),
    ("https://docs.example.com/login?next=/billing", "Google Chrome", CHROME_ID, 41, 1, False),
    ("https://example.com/login", "Google Chrome", CHROME_ID, 48, 2, False),
    ("cargo test --release", "Terminal", TERM, 52, 6, False),
    ("Call the dentist before noon", "Notes", NOTES, 64, 1, False),
    ("docker compose up -d", "Terminal", TERM, 71, 3, False),
    ("The meeting moved to 15:30, same room.", "Mail", MAIL, 90, 1, False),
]

# name -> (script run in the menu, height of the picture)
SCENES = {
    "menu": ("await go(2)", 600),
    "images": ("await go(3)", 600),
    "colours": ("await go(4)", 600),
    "by-app": ("press('g', {metaKey: true}); await go(1)", 640),
    "app-filter": ("await type('@chr')", 300),
    "app-search": ("await type('@chr'); press('Tab'); await type('login')", 300),
    "shortcuts": ("tap(); tap(); await go(1)", 640),
}


def entries() -> list[dict]:
    out = []
    for i, (text, app, app_id, mins, times, pinned) in enumerate(ROWS, 1):
        image = text == "IMAGE"
        out.append(
            dict(
                id=i,
                kind="image" if image else "text",
                text="Image (512×512)" if image else text,
                size=48_300 if image else len(text),
                lines=0 if image else text.count("\n") + 1,
                width=512 if image else 0,
                height=512 if image else 0,
                app=app,
                app_id=app_id,
                mins=mins,
                times_copied=times,
                pinned=pinned,
            )
        )
    return out


def body(name: str) -> str:
    html = (SRC / name).read_text()
    inner = re.search(r"<body>(.*)</body>", html, re.S).group(1)
    return re.sub(r"<script[^>]*></script>", "", inner)


def panel(name: str, script: str, bridge: str, after: str, icons: Path) -> str:
    """One panel's page: real markup, styles and scripts around a fake bridge."""
    return f"""<!doctype html><meta charset="utf-8">
<link rel="stylesheet" href="file://{SRC}/style.css">
<body>{body(name)}
<script>
const DATA = {json.dumps(entries())}.map((e) => ({{ ...e, copied_at: Date.now() / 1000 - e.mins * 60 }}));
const HEARD = {{}};
// Headless Chrome does not reliably run animation frames.
window.requestAnimationFrame = (f) => setTimeout(f, 8);
const say = (type, data) => parent.postMessage({{ type, data }}, "*");
window.__TAURI__ = {{
  core: {{ invoke: {bridge} }},
  event: {{ listen: (n, f) => (HEARD[n] = f), emitTo: () => {{}} }},
}};
</script>
<script src="file://{SRC}/kinds.js"></script>
<script>
Kinds.appIcon = (id, cls) => {{
  const img = document.createElement("img");
  img.className = cls;
  img.src = "file://{icons}/" + id + ".png";
  return img;
}};
Kinds.imageUrl = () => "file://{ROOT}/src-tauri/icons/icon.png";
</script>
<script src="file://{SRC}/{script}"></script>
<script>{after}</script>
</body>"""


def scene(action: str, height: int, work: Path, name: str) -> Path:
    icons = work / "icons"
    menu = work / f"{name}-menu.html"
    preview = work / f"{name}-preview.html"
    menu.write_text(
        panel(
            "index.html",
            "main.js",
            """async (c, a) => {
              if (c === "get_history") return DATA;
              if (c === "resize_menu") say("menu-height", a.height);
              if (c === "show_preview") say("preview", { entry: DATA.find((e) => e.id === a.id), top: a.rowTop });
              if (c === "hide_preview") say("no-preview");
              return null;
            }""",
            f"""
            const wait = (ms) => new Promise((r) => setTimeout(r, ms));
            const press = (key, o = {{}}) => document.dispatchEvent(new KeyboardEvent("keydown", {{ key, ...o }}));
            const tap = () => {{ press("Meta"); document.dispatchEvent(new KeyboardEvent("keyup", {{ key: "Meta" }})); }};
            const go = async (n) => {{ for (let i = 0; i < n; i++) press("ArrowDown"); await wait(200); }};
            const type = async (t) => {{ q.value = t; q.dispatchEvent(new Event("input")); await wait(60); }};
            (async () => {{
              await wait(500);
              HEARD["panel-shown"]({{ payload: {{ can_paste: true }} }});
              await wait(60);
              {action};
            }})();""",
            icons,
        )
    )
    preview.write_text(
        panel(
            "preview.html",
            "preview.js",
            """async (c, a) => { if (c === "resize_preview") say("preview-height", a.height); return null; }""",
            """addEventListener("message", (e) => HEARD["preview"]({ payload: e.data }));""",
            icons,
        )
    )
    page = work / f"{name}.html"
    page.write_text(f"""<!doctype html><meta charset="utf-8"><style>
      body {{ margin: 0; width: 860px; height: {height}px; overflow: hidden; background: #dfe3e8; position: relative;
              font: 14px/1.75 -apple-system, sans-serif; color: #3a3a3d; }}
      .panel {{ position: absolute; border-radius: 12px; overflow: hidden; background: rgba(250,250,251,.82);
               box-shadow: 0 0 0 .5px rgba(0,0,0,.14), 0 18px 48px rgba(20,30,50,.20), 0 2px 8px rgba(20,30,50,.10); }}
      iframe {{ border: 0; width: 320px; height: 100%; display: block; background: transparent; }}
      #menu {{ z-index: 1; left: 106px; top: 40px; width: 320px; height: 100px; }}
      #preview {{ left: 430px; width: 320px; height: 10px; visibility: hidden; }}
      .cursor {{ position: absolute; left: 90px; top: 46px; width: 13px; height: 20px; }}
    </style>
    <svg class="cursor" viewBox="0 0 13 20"><path d="M1 1v15l3.6-3.4 2.4 5.6 2.2-.9-2.3-5.5H12z" fill="#000" stroke="#fff"/></svg>
    <div class="panel" id="menu"><iframe src="file://{menu}"></iframe></div>
    <div class="panel" id="preview"><iframe src="file://{preview}"></iframe></div>
    <script>
      const m = document.getElementById("menu"), p = document.getElementById("preview");
      let top_ = 0;
      const place = () => {{
        const limit = document.body.offsetHeight - p.offsetHeight - 30;
        p.style.top = Math.max(40, Math.min(40 + top_ - 6, limit)) + "px";
      }};
      addEventListener("message", ({{ data: {{ type, data }} }}) => {{
        if (type === "menu-height") m.style.height = Math.min(data, 520) + "px";
        if (type === "preview") {{ top_ = data.top; p.firstChild.contentWindow.postMessage(data.entry, "*"); }}
        if (type === "preview-height") {{ p.style.height = data + "px"; p.style.visibility = "visible"; place(); }}
        if (type === "no-preview") p.style.visibility = "hidden";
      }});
    </script>""")
    target = OUT / f"{name}.png"
    subprocess.run(
        [CHROME, "--headless=new", "--hide-scrollbars", "--allow-file-access-from-files",
         "--force-device-scale-factor=2", f"--window-size=860,{height}", "--virtual-time-budget=3000",
         f"--screenshot={target}", f"file://{page}"],
        check=True, stderr=subprocess.DEVNULL,
    )
    return target


def main() -> None:
    work = Path(sys.argv[1]).resolve()
    (work / "icons").mkdir(parents=True, exist_ok=True)
    OUT.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        ["swift", str(Path(__file__).with_name("icons.swift")), str(work / "icons"), CHROME_ID, TERM, NOTES, SAFARI, MAIL],
        check=True,
    )
    for name, (action, height) in SCENES.items():
        print(scene(action, height, work, name))


main()
