// scripts/remote-browser.sh: drives real headless Chrome, at iPhone size,
// through the DevTools protocol. It pairs by typing the digits, then uses each
// panel the way a thumb would and checks that Symphony answered: what a
// panel shows always comes back from the desktop, so a change that shows
// up is a change Symphony made.
import fs from "node:fs";
const [port, link, out, digits] = process.argv.slice(2);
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
// A crash still writes what happened so far.
const bail = (e) => { fs.writeFileSync(`${out}/log.txt`, logs.join("\n") + "\nCRASH: " + (e?.stack ?? e) + "\n"); process.exit(1); };
process.on("uncaughtException", bail);
process.on("unhandledRejection", bail);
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
// Not paired yet: type the six digits Symphony shows. A wrong code first.
await call("Page.navigate", { url: new URL(link).origin + "/" });
check("unpaired, it asks for the code", await until(`document.getElementById("status").textContent === "Not paired" && !document.getElementById("scan-row").classList.contains("hidden")`));
await shot("0-pair");
const type = async (code) => {
  await js(`(() => { const e = document.getElementById("pair-code"); e.value = ""; e.focus(); })()`);
  await call("Input.insertText", { text: code });
};
await type(digits === "000000" ? "111111" : "000000");
check("a wrong code is refused", await until(`document.getElementById("status").textContent === "Pairing failed" && !document.getElementById("scan-row").classList.contains("hidden")`));
await type(digits.slice(0, 3) + " " + digits.slice(3));
check("pairs by typing the code", await until(`document.getElementById("status").textContent === "Connected"`, 8000), digits);
check("the draw tab shows", await js(`!!document.querySelector('[data-tab="draw"]') && document.querySelector('[data-tab="draw"]').getBoundingClientRect().width > 0`));
// Once connected, the page moves to the computer's local name (it stays
// when the address changes) and reconnects there without a code.
const named = await until(`location.hostname.endsWith(".local") && document.getElementById("status").textContent === "Connected"`, 8000);
check("moves to the computer's name and reconnects", named, await js("location.href"));
check("the move leaves no key in the address", !(await js("location.href")).includes("#"));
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

// Colours: pick the third swatch, then recolour it with the chip's picker.
await tap("[data-tab=colours]");
const third = await text(".swatch:nth-child(3) span:last-of-type");
await tap(".swatch:nth-child(3)");
check("picks a colour", await until(`document.querySelector(".swatch.on span:last-of-type")?.textContent === ${JSON.stringify(third)}`), third);
// Open the current colour's editor from its chip, in the Value layout.
await tap(".swatch.on .chip");
check("opens the colour editor", await until(`!document.getElementById("editor").classList.contains("hidden")`));
await tap("[data-layout=value]");
// Scroll it into view, as a thumb would.
await js(`document.getElementById("picker").scrollIntoView({ block: "center" })`);
await sleep(200);
const pick = await js(`(() => { const r = document.getElementById("picker").getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; })()`);
const touch = async (fx, fy) => {
  const p = { x: pick[0] + pick[2] * fx, y: pick[1] + pick[3] * fy };
  await call("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [p] });
  await call("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await sleep(300);
};
const chipColour = `getComputedStyle(document.querySelector(".swatch.on .chip i")).backgroundColor.match(/\\d+/g).map(Number)`;
// The lightness bar: low is dark, high is light, whatever the hue.
await touch(0.25, 0.97);
check("the lightness bar darkens it", await until(`Math.max(...${chipColour}.slice(0, 3)) < 110`), await js(`${chipColour}.join(",")`));
await touch(0.85, 0.97);
check("and lightens it", await until(`Math.min(...${chipColour}.slice(0, 3)) > 150`), await js(`${chipColour}.join(",")`));
// The field: a colour of that lightness from the shape.
const light = await js(`${chipColour}.join(",")`);
await touch(0.3, 0.3);
check("the field picks another colour", await until(`${chipColour}.join(",") !== ${JSON.stringify(light)}`), await js(`${chipColour}.join(",")`));
await shot("2-colours");

// Playback: two frames on, a range, a drag along the ruler, play.
await tap("[data-tab=play]");
const before = await text("#frame-value");
await tap("[data-do=next]"); await sleep(150); await tap("[data-do=next]");
check("steps frames", await until(`document.getElementById("frame-value").textContent === "Frame 3"`), before + " → " + await text("#frame-value"));
await tap("[data-do=start]");
check("sets the range start", await until(`document.getElementById("play-range").textContent.startsWith("Plays frames 3")`));
await shot("3-range");
await tap("[data-do=whole]");
check("clears the range", await until(`document.getElementById("play-range").textContent === "Plays the whole scene"`));
// A real finger drag (through the browser's input), from a third of the
// way along the ruler to the middle.
const box = await js(`(() => { const r = document.getElementById("ruler").getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; })()`);
const at = (f) => ({ x: box[0] + box[2] * f, y: box[1] + box[3] / 2 });
await call("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at(0.33)] });
for (const f of [0.38, 0.43, 0.48, 0.5]) { await call("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [at(f)] }); await sleep(40); }
await call("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
check("scrubs the ruler", await until(`(() => { const n = Number(document.getElementById("frame-value").textContent.slice(6)); return n >= 20 && n <= 28; })()`), await text("#frame-value"));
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
check("runs a result", await until(`document.querySelector(".hit small").textContent === "Done"`), first);
await js(`(() => { const q = document.getElementById("query"); q.value = "delete"; q.dispatchEvent(new Event("input")); })()`);
await until(`[...document.querySelectorAll(".hit span")].some((s) => s.textContent.startsWith("Delete"))`);
await tap(".hit");
check("asks before deleting", (await text(".hit small")) === "Tap again");
await shot("4-search");

// Draw: the frame arrives as a picture, a finger stroke lands in
// Symphony (its undo names it), and a two-finger tap undoes it.
await tap("[data-tab=draw]");
const centre = `(() => { const c = document.getElementById("draw-canvas"); if (c.width < 10) return null; const d = c.getContext("2d").getImageData(c.width / 2, c.height / 2, 1, 1).data; return [d[0], d[1], d[2]]; })()`;
check("shows the frame", await until(`(${centre}) !== null && (${centre})[0] > 100`, 8000), JSON.stringify(await js(centre)));
const [bx, by, bw, bh] = await js(`(() => { const r = document.getElementById("draw-canvas").getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; })()`);
const onStage = (fx, fy) => ({ x: bx + bw * fx, y: by + bh * fy });
await call("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [onStage(0.3, 0.45)] });
for (let i = 1; i <= 12; i++) {
  await call("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [onStage(0.3 + i * 0.03, 0.45 + Math.sin(i / 2) * 0.05)] });
  await sleep(16);
}
await call("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
check("a finger stroke lands in Symphony", await until(`document.getElementById("draw-undo").title === "Undo Brush stroke"`, 4000), await js(`document.getElementById("draw-undo").title`));
await sleep(1200);
await shot("7-draw");
await call("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [onStage(0.4, 0.5), onStage(0.6, 0.5)] });
await sleep(60);
await call("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
check("a two-finger tap undoes", await until(`document.getElementById("draw-undo").title !== "Undo Brush stroke"`), await js(`document.getElementById("draw-undo").title`));
// The same page on a tablet.
await call("Emulation.setDeviceMetricsOverride", { width: 1024, height: 1366, deviceScaleFactor: 2, mobile: true });
await sleep(800);
await shot("8-draw-tablet");
await call("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 3, mobile: true });
await sleep(300);

// Brushes again: the preset still reads as unchanged.
await tap("[data-tab=brushes]");
check("the preset stays unchanged", (await text("#brushes-note")) === "", await text("#brushes-note"));

// Reload: no code in the link now; it reconnects as the saved device and
// shows the size Symphony kept.
const size = await text("#size-value");
await call("Page.reload");
check("reconnects after a reload", await until(`document.getElementById("status").textContent === "Connected" && document.getElementById("size-value").textContent === ${JSON.stringify(size)}`), "size " + size);

// The panels' tabs sit along the bottom of the screen.
check("the tab bar is along the bottom", await js(`(() => { const r = document.getElementById("tabbar").getBoundingClientRect(); return r.height > 0 && Math.abs(r.bottom - innerHeight) < 2; })()`));

// Add to Home Screen: the steps show, and for a moment the address holds
// this device's pairing (not the one-time code), so the icon keeps it.
check("offers Add to Home Screen", await js(`!document.getElementById("home-offer").classList.contains("hidden")`));
await tap("#home-add");
const home = await js("location.href");
check("the address holds the pairing", /#d=[^&]+&k=/.test(home) && !/[#&]p=/.test(home));
await sleep(800);
check("Done shows above the tab bar", await js(`document.getElementById("home-done").getBoundingClientRect().bottom <= document.getElementById("tabbar").getBoundingClientRect().top`));
await shot("5-home");
await tap("#home-done");
check("Done clears it", !(await js("location.href")).includes("#"));

// Opened from the icon, iOS gives the page empty storage: the link alone
// must reconnect it.
await js("localStorage.clear()");
await call("Page.navigate", { url: "about:blank" });
await sleep(300);
await call("Page.navigate", { url: home });
check("the Home Screen link reconnects with empty storage", await until(`document.getElementById("status").textContent === "Connected"`));

// The code was used by typing: a photo of its QR code now reads, but
// pairs no more.
await js("localStorage.clear()");
await call("Page.navigate", { url: "about:blank" });
await sleep(300);
await call("Page.navigate", { url: new URL(link).origin + "/" });
await until(`!document.getElementById("scan-row").classList.contains("hidden")`);
const doc = await call("DOM.getDocument");
const input = await call("DOM.querySelector", { nodeId: doc.result.root.nodeId, selector: "#scan-input" });
await call("DOM.setFileInputFiles", { nodeId: input.result.nodeId, files: [fs.realpathSync(`${out}/qr.png`)] });
check("a photo of a used code reads, and is refused", await until(`document.getElementById("status").textContent === "Pairing failed"`, 8000), await text("#status"));
// Its link opened directly: refused too, and the key leaves the address.
await call("Page.navigate", { url: "about:blank" });
await sleep(300);
await call("Page.navigate", { url: link });
check("a used link is refused", await until(`document.getElementById("status").textContent === "Pairing failed" && !document.getElementById("scan-row").classList.contains("hidden")`));
check("the key leaves the address bar", !(await js("location.href")).includes("#"));
await shot("6-scan");

fs.writeFileSync(`${out}/log.txt`, logs.join("\n") + "\n" + (failed ? `${failed} failed\n` : "All passed\n"));
await call("Browser.close").catch(() => {});
process.exit(failed ? 1 : 0);
