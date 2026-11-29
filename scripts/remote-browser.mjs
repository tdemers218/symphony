// scripts/remote-browser.sh: drives real headless Chrome, at iPhone size, through the DevTools
// protocol: open the pairing link, screenshot, move the slider, reload
// (the saved device reconnects), screenshot again.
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
let id = 0; const waiting = {}; const logs = [];
ws.onmessage = (e) => {
  const m = JSON.parse(e.data);
  if (m.id && waiting[m.id]) { waiting[m.id](m); delete waiting[m.id]; }
  if (m.method === "Runtime.consoleAPICalled") logs.push("console: " + m.params.args.map((a) => a.value).join(" "));
  if (m.method === "Runtime.exceptionThrown") logs.push("exception: " + JSON.stringify(m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text));
  if (m.method === "Log.entryAdded") logs.push("log: " + m.params.entry.text);
};
const call = (method, params = {}) => new Promise((r) => { const n = ++id; waiting[n] = r; ws.send(JSON.stringify({ id: n, method, params })); });
const text = async (js) => (await call("Runtime.evaluate", { expression: js, returnByValue: true })).result?.result?.value;
const shot = async (name) => {
  const r = await call("Page.captureScreenshot", { format: "png" });
  fs.writeFileSync(`${out}/${name}.png`, Buffer.from(r.result.data, "base64"));
};
await call("Runtime.enable"); await call("Log.enable"); await call("Page.enable");
await call("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 3, mobile: true });
await call("Emulation.setUserAgentOverride", { userAgent: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1" });
await call("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
const state = () => text(`JSON.stringify({status: document.getElementById("status").textContent, size: document.getElementById("size-value").textContent, tool: document.getElementById("tool").textContent, note: document.getElementById("size-note").textContent, help: document.getElementById("help").textContent, url: location.href, stored: !!localStorage.getItem("symphony.device")})`);
await call("Page.navigate", { url: link });
await sleep(2500);
logs.push("paired: " + await state());
await shot("1-paired");
// Drag the slider most of the way, as a finger would: input events.
await text(`(() => { const s = document.getElementById("size-slider"); for (const v of [500, 600, 700, 800]) { s.value = v; s.dispatchEvent(new Event("input")); } })()`);
await sleep(1500);
logs.push("moved: " + await state());
await shot("2-moved");
// Reload: no code in the link now, so it reconnects as the saved device,
// and the size it shows comes from Symphony.
await call("Page.reload");
await sleep(2500);
logs.push("reloaded: " + await state());
await shot("3-reloaded");
fs.writeFileSync(`${out}/log.txt`, logs.join("\n") + "\n");
await call("Browser.close").catch(() => {});
process.exit(0);
