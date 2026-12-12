// Regenerates the README screenshots in docs/screenshots/.
// Drives the UI (mock backend, fake data) in headless Chrome over the DevTools protocol.
// Usage: npm run dev (in another terminal), then: node scripts/screenshots/capture.mjs
import { spawn } from "node:child_process";
import { mkdtempSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const BASE = process.env.BASE ?? "http://localhost:1430";
const OUT = new URL("../../docs/screenshots/", import.meta.url).pathname;
const CHROME = process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const PORT = 9333;
const W = 1252, H = 852, PAD_X = (W - 1140) / 2, PAD_Y = (H - 740) / 2;

const profile = mkdtempSync(join(tmpdir(), "chestlock-shots-"));
const chrome = spawn(CHROME, [
  "--headless=new", `--remote-debugging-port=${PORT}`, `--user-data-dir=${profile}`,
  "--no-first-run", "--no-default-browser-check", "--hide-scrollbars", "--font-render-hinting=none", "about:blank",
], { stdio: "ignore" });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ws, seq = 0;
const pending = new Map();
function send(method, params = {}) {
  const id = ++seq;
  ws.send(JSON.stringify({ id, method, params }));
  return new Promise((res, rej) => pending.set(id, { res, rej }));
}

async function connect() {
  for (let i = 0; i < 50; i++) {
    try {
      const list = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json();
      const page = list.find((t) => t.type === "page");
      ws = new WebSocket(page.webSocketDebuggerUrl);
      await new Promise((r, j) => { ws.onopen = r; ws.onerror = j; });
      ws.onmessage = (m) => {
        const msg = JSON.parse(m.data);
        const p = pending.get(msg.id);
        if (!p) return;
        pending.delete(msg.id);
        msg.error ? p.rej(new Error(msg.error.message)) : p.res(msg.result);
      };
      return;
    } catch { await sleep(200); }
  }
  throw new Error("Chrome did not start");
}

// Evaluates fn(doc) inside the app iframe.
async function app(fn, ...args) {
  const expr = `(${fn})(document.getElementById("app").contentDocument, ...${JSON.stringify(args)})`;
  const r = await send("Runtime.evaluate", { expression: expr, awaitPromise: true, returnByValue: true });
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? "eval failed");
  return r.result.value;
}

// Finds a visible element by CSS selector and/or exact text; returns its centre in page coordinates.
async function locate(sel, text, nth = 0) {
  for (let i = 0; i < 40; i++) {
    const p = await app((doc, sel, text, nth) => {
      const els = [...doc.querySelectorAll(sel || "*")].filter((e) => {
        const r = e.getBoundingClientRect();
        if (!r.width || !r.height) return false;
        if (text == null) return true;
        if (e.textContent.trim() !== text) return false;
        return ![...e.children].some((c) => c.textContent.trim() === text);
      });
      const e = els[nth];
      if (!e) return null;
      const r = e.getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    }, sel, text, nth);
    if (p) return { x: p.x + PAD_X, y: p.y + PAD_Y };
    await sleep(100);
  }
  throw new Error(`Not found: ${sel ?? ""} ${text ?? ""}`);
}

async function mouse(type, x, y, extra = {}) {
  await send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1, ...extra });
}
async function click(sel, text, { nth = 0, right = false, modifiers = 0, double = false } = {}) {
  const { x, y } = await locate(sel, text, nth);
  const button = right ? "right" : "left";
  await mouse("mouseMoved", x, y, { button: "none" });
  for (let i = 1; i <= (double ? 2 : 1); i++) {
    await mouse("mousePressed", x, y, { button, clickCount: i, modifiers });
    await mouse("mouseReleased", x, y, { button, clickCount: i, modifiers });
  }
  await sleep(250);
}
async function hover(sel, text) {
  const { x, y } = await locate(sel, text);
  await mouse("mouseMoved", x, y, { button: "none" });
  await sleep(200);
}
async function type(text) {
  await send("Input.insertText", { text });
  await sleep(100);
}
async function key(k, code = k, keyCode = 0, text) {
  await send("Input.dispatchKeyEvent", { type: "keyDown", key: k, code, windowsVirtualKeyCode: keyCode, text });
  await send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: keyCode });
  await sleep(150);
}

async function open(hash = "", dark = false) {
  await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: dark ? "dark" : "light" }] });
  await send("Page.navigate", { url: `${BASE}/scripts/screenshots/frame.html?hash=${encodeURIComponent(hash)}${dark ? "&dark=1" : ""}` });
  await sleep(1200);
}
async function unlock(dark = false) {
  await open("#/chest/a1", dark);
  await click('input[type="password"]');
  await type("demo");
  await key("Enter", "Enter", 13, "\r");
  await sleep(1800);
}
async function shot(name) {
  await mouse("mouseMoved", 4, 4, { button: "none" }); // park the pointer outside the window
  await sleep(350);
  const { data } = await send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(OUT, `${name}.png`), Buffer.from(data, "base64"));
  console.log("✓", name);
}

const scenes = {
  async library() {
    await open("");
    await shot("library");
  },
  async unlockError() {
    await open("#/chest/a1");
    await click('input[type="password"]');
    await type("lisbon2019");
    await key("Enter", "Enter", 13, "\r");
    await sleep(1200);
    await shot("cooldown");
  },

  async explorer() {
    await unlock();
    await click(null, "Notes.md");
    await shot("explorer");
  },

  async list() {
    await unlock();
    await click('button[title="List (⌘2)"]');
    await sleep(400);
    // expand Finance and Legal using the disclosure triangles
    for (const name of ["Legal", "Finance"]) {
      const p = await app((doc, name) => {
        const el = [...doc.querySelectorAll("*")].filter((e) => e.textContent.trim() === name && !e.children.length).pop();
        let row = el;
        while (row && !row.querySelector(".twisty")) row = row.parentElement;
        const t = row.querySelector(".twisty").getBoundingClientRect();
        return { x: t.left + t.width / 2, y: t.top + t.height / 2 };
      }, name);
      await mouse("mousePressed", p.x + PAD_X, p.y + PAD_Y);
      await mouse("mouseReleased", p.x + PAD_X, p.y + PAD_Y);
      await sleep(500);
    }
    await click(null, "Lease agreement.pdf", { right: true });
    await sleep(300);
    await hover(null, "Copy Absolute Path");
    await shot("context-menu");
  },
  async settings() {
    await unlock();
    await click('button[title="Chest settings"]');
    await sleep(500);
    await shot("settings");
  },
  async protect() {
    await open("");
    await click(null, "Protect a Folder");
    await sleep(600);
    await click(null, "Choose…").catch(() => click(null, "Choose..."));
    await sleep(600);
    await click('input[placeholder="At least 4 characters"]');
    await type("correct horse battery staple");
    await click('input[placeholder="Type it again"]');
    await type("correct horse battery staple");
    await click('input[placeholder="Something only you would understand"]');
    await type("the xkcd one");
    await click('input[type="checkbox"]');
    await sleep(300);
    await shot("protect");
  },
  async dark() {
    await unlock(true);
    await click('button[title="Icons (⌘1)"]');
    await click(null, "Photos");
    await sleep(600);
    await click(null, "Mountains.webp");
    await shot("dark");
  },
};

try {
  await connect();
  await send("Page.enable");
  await send("Runtime.enable");
  await send("Emulation.setDeviceMetricsOverride", { width: W, height: H, deviceScaleFactor: 2, mobile: false });
  const only = process.argv.slice(2);
  for (const [name, run] of Object.entries(scenes)) {
    if (only.length && !only.includes(name)) continue;
    try { await run(); } catch (e) { console.error("✗", name, e.message); }
  }
} finally {
  ws?.close();
  chrome.kill();
  await sleep(300);
  rmSync(profile, { recursive: true, force: true });
}
