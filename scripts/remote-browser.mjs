// scripts/remote-browser.sh: drives real headless Chrome, at iPhone size,
// through the DevTools protocol. It pairs with the link, then uses each
// panel the way a thumb would and checks that Symphony answered: what a
// panel shows always comes back from the desktop, so a change that shows
// up is a change Symphony made.
import fs from "node:fs";
const [port, link, out] = process.argv.slice(2);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let targets;
for (let i = 0; i < 50; i++) {
  try { targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json(); break; } catch { await sleep(200); }
}
const page = targets.find((t) => t.type === "page");
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let id = 0; const waiting = {}; const logs = []; let failed = 0;
ws.onmessage = (e) => {
  const m = JSON.parse(e.data);
  if (m.id && waiting[m.id]) { waiting[m.id](m); delete waiting[m.id]; }
  if (m.method === "Runtime.consoleAPICalled") logs.push("console: " + m.params.args.map((a) => a.value).join(" "));
  if (m.method === "Runtime.exceptionThrown") { failed++; logs.push("EXCEPTION: " + JSON.stringify(m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text)); }
  if (m.method === "Log.entryAdded") logs.push("log: " + m.params.entry.text);
};
const call = (method, params = {}) => new Promise((r) => { const n = ++id; waiting[n] = r; ws.send(JSON.stringify({ id: n, method, params })); });
const js = async (expr) => (await call("Runtime.evaluate", { expression: expr, returnByValue: true })).result?.result?.value;
const shot = async (name) => {
  const r = await call("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  fs.writeFileSync(`${out}/${name}.png`, Buffer.from(r.result.data, "base64"));
};
const text = (sel) => js(`document.querySelector(${JSON.stringify(sel)})?.textContent ?? null`);
const tap = (sel) => js(`(() => { const e = document.querySelector(${JSON.stringify(sel)}); if (!e) return false; e.click(); return true; })()`);
const check = (what, ok, detail) => { if (!ok) failed++; logs.push((ok ? "ok   " : "FAIL ") + what + (detail ? " (" + detail + ")" : "")); };
const until = async (expr, ms = 3000) => { const t = Date.now(); while (Date.now() - t < ms) { if (await js(expr)) return true; await sleep(100); } return false; };

await call("Runtime.enable"); await call("Log.enable"); await call("Page.enable");
await call("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 3, mobile: true });
await call("Emulation.setUserAgentOverride", { userAgent: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1" });
await call("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
await call("Page.navigate", { url: link });

// Pairing.
check("pairs", await until(`document.getElementById("status").textContent === "Connected"`));
check("the key leaves the address bar", !(await js("location.href")).includes("#"));
await until(`document.querySelectorAll(".preset").length > 0`);

// Tool size.
await js(`(() => { const s = document.getElementById("size-slider"); for (const v of [500, 600, 700]) { s.value = v; s.dispatchEvent(new Event("input")); } })()`);
await sleep(800);

// Brushes: pick the second preset; Symphony highlights it.
await tap("[data-tab=brushes]");
const second = await text(".preset:nth-child(2) span");
await tap(".preset:nth-child(2)");
check("picks a preset", await until(`document.querySelector(".preset.on span")?.textContent === ${JSON.stringify(second)}`), second);
await shot("1-brushes");

// Colours: pick the third swatch, then recolour it.
await tap("[data-tab=colours]");
const third = await text(".swatch:nth-child(3) span");
await tap(".swatch:nth-child(3)");
check("picks a colour", await until(`document.getElementById("current-name").textContent === ${JSON.stringify(third)}`), third);
await js(`(() => { const c = document.getElementById("colour-input"); c.value = "#20b070"; c.dispatchEvent(new Event("input")); c.dispatchEvent(new Event("change")); })()`);
check("recolours it", await until(`document.getElementById("current-chip").style.background.includes("32, 176, 112")`));
await shot("2-colours");

// Playback: two frames on, a range, loop.
await tap("[data-tab=play]");
const before = await text("#frame-value");
await tap("[data-do=next]"); await sleep(150); await tap("[data-do=next]");
check("steps frames", await until(`document.getElementById("frame-value").textContent.startsWith("3 /")`), before + " → " + await text("#frame-value"));
await tap("[data-do=start]");
check("sets the range start", await until(`document.getElementById("play-range").textContent.startsWith("Plays 3")`));
await tap("[data-do=whole]");
check("clears the range", await until(`document.getElementById("play-range").textContent === "Whole scene"`));
await js(`(() => { const s = document.getElementById("frame-slider"); s.value = 10; s.dispatchEvent(new Event("input")); s.dispatchEvent(new Event("change")); })()`);
check("scrubs", await until(`document.getElementById("frame-value").textContent.startsWith("10 /")`));
await tap("[data-do=play]");
check("plays", await until(`document.getElementById("play").classList.contains("on")`));
await sleep(600);
await shot("3-playback");
await tap("[data-do=play]");
check("pauses", await until(`!document.getElementById("play").classList.contains("on")`));

// Search: "onion" finds onion skin settings; run the first.
await tap("[data-tab=search]");
await js(`(() => { const q = document.getElementById("query"); q.value = "onion"; q.dispatchEvent(new Event("input")); })()`);
check("searches", await until(`document.querySelectorAll(".hit").length > 0`));
const first = await text(".hit span");
await tap(".hit");
check("runs a result", await until(`document.querySelector(".hit span").textContent.endsWith("✓")`), first);
await js(`(() => { const q = document.getElementById("query"); q.value = "delete"; q.dispatchEvent(new Event("input")); })()`);
await until(`[...document.querySelectorAll(".hit span")].some((s) => s.textContent.startsWith("Delete"))`);
await shot("4-search");

// Brushes again: the preset still reads as unchanged.
await tap("[data-tab=brushes]");
check("the preset stays unchanged", (await text("#brushes-note")) === "", await text("#brushes-note"));

// Reload: no code in the link now; it reconnects as the saved device and
// shows the size Symphony kept.
const size = await text("#size-value");
await call("Page.reload");
check("reconnects after a reload", await until(`document.getElementById("status").textContent === "Connected" && document.getElementById("size-value").textContent === ${JSON.stringify(size)}`), "size " + size);

fs.writeFileSync(`${out}/log.txt`, logs.join("\n") + "\n" + (failed ? `${failed} failed\n` : "All passed\n"));
await call("Browser.close").catch(() => {});
process.exit(failed ? 1 : 0);
