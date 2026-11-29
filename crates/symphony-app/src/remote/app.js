// Symphony's remote panel (docs/plans/remote-workspace.md). Every message
// is sealed with nacl.secretbox using the key from the QR code, which rides
// after "#" in the link: browsers never send that part over the network.
"use strict";

(function () {
  const STORE = "symphony.device";
  const $ = (id) => document.getElementById(id);

  // Base64 both ways (standard for messages, URL-safe for the link).
  const toB64 = (bytes) => btoa(String.fromCharCode.apply(null, bytes));
  const fromB64 = (text) => Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
  const fromUrl = (text) => {
    const t = text.replace(/-/g, "+").replace(/_/g, "/");
    return fromB64(t + "===".slice((t.length + 3) % 4));
  };
  const utf8 = new TextEncoder();
  const unutf8 = new TextDecoder();

  // A pairing link: take the code and key, then clear them from the address
  // bar and history.
  let pairing = null;
  const fragment = new URLSearchParams(location.hash.slice(1));
  if (fragment.get("p") && fragment.get("k")) {
    pairing = { code: fragment.get("p"), key: fromUrl(fragment.get("k")) };
    history.replaceState(null, "", location.pathname);
  }
  let saved = null;
  try {
    const s = JSON.parse(localStorage.getItem(STORE) || "null");
    if (s && s.id && s.key) saved = { id: s.id, key: fromB64(s.key) };
  } catch (e) { /* private mode: pair each time */ }

  const key = () => (pairing ? pairing.key : saved && saved.key);
  let ws = null;
  let seq = 0;
  let dragging = false;
  let state = null;
  // Answered, then hung up before welcoming us: not trusted (anymore).
  let opened = false;
  let welcomed = false;

  function status(text, kind) {
    $("status").textContent = text;
    $("dot").className = "dot" + (kind ? " " + kind : "");
  }

  function send(message, extra) {
    if (!ws || ws.readyState !== 1) return;
    message.seq = ++seq;
    const nonce = nacl.randomBytes(24);
    const sealed = nacl.secretbox(utf8.encode(JSON.stringify(message)), nonce, key());
    const frame = Object.assign({ n: toB64(nonce), c: toB64(sealed) }, extra || {});
    ws.send(JSON.stringify(frame));
  }

  function open(text) {
    try {
      const frame = JSON.parse(text);
      const plain = nacl.secretbox.open(fromB64(frame.c), fromB64(frame.n), key());
      return plain ? JSON.parse(unutf8.decode(plain)) : null;
    } catch (e) {
      return null;
    }
  }

  function deviceName() {
    const ua = navigator.userAgent;
    if (/iPad/.test(ua) || (/Macintosh/.test(ua) && navigator.maxTouchPoints > 1)) return "iPad";
    if (/iPhone/.test(ua)) return "iPhone";
    if (/Android/.test(ua)) return /Mobile/.test(ua) ? "Android phone" : "Android tablet";
    return "Browser";
  }

  // The slider is logarithmic: small sizes get most of its length.
  const toSlider = (v, s) => Math.round(1000 * Math.log(v / s.min) / Math.log(s.max / s.min));
  const fromSlider = (x, s) => s.min * Math.pow(s.max / s.min, x / 1000);

  // Tool size: always at the top.
  function showSize(s) {
    state = s;
    $("size").classList.remove("hidden");
    $("tool").textContent = s.tool + " size";
    $("size-value").textContent = s.size.toFixed(1);
    $("size-slider").disabled = !s.enabled;
    $("size-note").textContent = s.enabled ? "" : "Pick a Brush, Pencil, Line or Eraser in Symphony.";
    if (!dragging) $("size-slider").value = toSlider(s.size, s);
  }

  // At most one message per frame of the phone's screen for each control:
  // a drag sends its latest value, not every step.
  const waiting = {};
  function throttled(name, message) {
    if (!(name in waiting)) {
      requestAnimationFrame(() => {
        send(waiting[name]);
        delete waiting[name];
      });
    }
    waiting[name] = message;
  }

  const slider = $("size-slider");
  slider.addEventListener("input", () => {
    if (!state) return;
    const v = fromSlider(Number(slider.value), state);
    $("size-value").textContent = v.toFixed(1);
    throttled("size", { kind: "set", prop: "tool.size", value: v });
  });
  slider.addEventListener("pointerdown", () => (dragging = true));
  window.addEventListener("pointerup", () => (dragging = false));
  window.addEventListener("pointercancel", () => (dragging = false));

  const el = (tag, cls, text) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text !== undefined) e.textContent = text;
    return e;
  };
  const css = (rgba) => "rgba(" + rgba[0] + "," + rgba[1] + "," + rgba[2] + "," + (rgba[3] / 255) + ")";
  const hex = (rgba) => "#" + rgba.slice(0, 3).map((v) => v.toString(16).padStart(2, "0")).join("");

  // Brushes: the desktop's sample stroke, drawn from the preset's numbers
  // (views/panels.rs paint_sample): pressure swells and fades along a
  // gentle wave, or follows the Pencil's thickness stencil.
  function drawSample(canvas, p, ink, stage) {
    const ratio = window.devicePixelRatio || 1;
    const w = 104, h = 44;
    canvas.width = w * ratio;
    canvas.height = h * ratio;
    const g = canvas.getContext("2d");
    g.scale(ratio, ratio);
    g.fillStyle = "rgb(" + stage.join(",") + ")";
    g.fillRect(0, 0, w, h);
    g.fillStyle = g.strokeStyle = css(ink);
    const n = 48;
    const maxw = Math.max(Math.min(p.max, h - 8), 0.5);
    const minw = Math.min(p.min, maxw);
    const wave = Math.min(h * 0.15, 8);
    const stencilAt = (st, t) => {
      const x = Math.min(Math.max(t, 0), 1) * (st.length - 1);
      const i = Math.min(Math.floor(x), st.length - 2);
      const f = x - i;
      return st[i] * (1 - f) + st[i + 1] * f;
    };
    const pt = (i) => {
      const t = i / n;
      const pressure = p.stencil ? stencilAt(p.stencil, t) : Math.sin(t * Math.PI);
      return [12 + t * (w - 24), h / 2 + Math.sin(t * 2 * Math.PI) * wave, minw + (maxw - minw) * pressure];
    };
    const dot = (x, y, d) => { g.beginPath(); g.arc(x, y, d / 2, 0, 2 * Math.PI); g.fill(); };
    for (let i = 0; i < n; i++) {
      const [ax, ay, wa] = pt(i), [cx, cy, wc] = pt(i + 1);
      g.lineWidth = (wa + wc) / 2;
      g.beginPath(); g.moveTo(ax, ay); g.lineTo(cx, cy); g.stroke();
      if (i + 1 < n || p.round[1]) dot(cx, cy, wc);
    }
    if (p.round[0]) { const [ax, ay, wa] = pt(0); dot(ax, ay, wa); }
  }

  function showBrushes(s) {
    $("brushes-title").textContent = s.tool + " presets";
    const list = $("presets");
    list.replaceChildren();
    for (const p of s.presets) {
      const row = el("button", "preset" + (p.name === s.current ? " on" : ""));
      const canvas = el("canvas");
      drawSample(canvas, p, s.ink, s.stage);
      row.append(canvas, el("span", "", p.name));
      if (p.stencil) row.append(el("small", "", "Stencil"));
      else if (p.textured) row.append(el("small", "", "Textured"));
      row.addEventListener("click", () => send({ kind: "act", panel: "brushes", action: { pick: p.name } }));
      list.append(row);
    }
    $("brushes-note").textContent = !s.active
      ? "Picking a preset switches Symphony to the " + s.tool + "."
      : s.changed ? "Changed from " + s.current + " in Symphony." : "";
  }

  // Colours: the scene palette, and the current colour's editor (the
  // phone's own colour picker, plus opacity).
  let colours = null;
  let editing = false;
  function showColours(s) {
    colours = s;
    const current = s.swatches.find((w) => w.id === s.current);
    if (current) {
      $("current-chip").style.background = css(current.rgba);
      $("current-name").textContent = current.name;
      if (!editing) {
        $("colour-input").value = hex(current.rgba);
        $("opacity-slider").value = current.rgba[3];
      }
      $("opacity-value").textContent = Math.round(current.rgba[3] / 2.55) + "%";
    }
    $("palette-name").textContent = s.palette;
    const grid = $("swatches");
    grid.replaceChildren();
    for (const w of s.swatches) {
      const b = el("button", "swatch" + (w.id === s.current ? " on" : ""));
      const chip = el("div", "chip");
      const fill = el("i");
      fill.style.background = css(w.rgba);
      chip.append(fill);
      if (w.protected) chip.append(el("b", "lock"));
      b.append(chip, el("span", "", w.name));
      b.setAttribute("aria-label", w.name);
      b.addEventListener("click", () => send({ kind: "act", panel: "colours", action: { swatch: w.id } }));
      grid.append(b);
    }
  }
  function sendColour() {
    if (!colours) return;
    const h = $("colour-input").value;
    const rgba = [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
    rgba.push(Number($("opacity-slider").value));
    throttled("colour", { kind: "act", panel: "colours", action: { swatch: colours.current, rgba } });
  }
  for (const id of ["colour-input", "opacity-slider"]) {
    const input = $(id);
    input.addEventListener("input", () => { editing = true; sendColour(); });
    input.addEventListener("change", () => { editing = false; sendColour(); });
  }
  $("opacity-slider").addEventListener("pointerup", () => (editing = false));

  // Playback.
  let scrubbing = false;
  function showPlay(s) {
    const f = $("frame-slider");
    f.max = s.length;
    if (!scrubbing) f.value = s.frame;
    $("frame-value").textContent = s.frame + " / " + s.length;
    $("play-range").textContent = s.range ? "Plays " + s.range[0] + "–" + s.range[1] : "Whole scene";
    $("play").classList.toggle("on", s.playing);
    $("play").setAttribute("aria-label", s.playing ? "Pause" : "Play");
    $("play-icon").setAttribute("d", s.playing ? "M7 5h4v14H7zM13 5h4v14h-4z" : "M8 5v14l11-7z");
    $("loop").classList.toggle("on", s.loop);
  }
  $("frame-slider").addEventListener("input", (e) => {
    scrubbing = true;
    $("frame-value").textContent = e.target.value + " / " + e.target.max;
    throttled("frame", { kind: "act", panel: "playback", action: { frame: Number(e.target.value) } });
  });
  $("frame-slider").addEventListener("change", () => (scrubbing = false));
  for (const b of document.querySelectorAll("[data-do]")) {
    b.addEventListener("click", () => send({ kind: "act", panel: "playback", action: { do: b.dataset.do } }));
  }

  // Search: results come from Symphony's own search. Results that can't
  // be undone easily ask for a second tap.
  let asked = null;
  function showResults(m) {
    if (m.query !== $("query").value) return;
    const list = $("results");
    list.replaceChildren();
    asked = null;
    for (const hit of m.hits) {
      const row = el("button", "hit");
      const title = el("span", "", hit.title);
      row.append(title, el("small", "", hit.shortcut || hit.kind));
      row.addEventListener("click", () => {
        if (hit.confirm && asked !== row) {
          if (asked) asked.classList.remove("ask");
          asked = row;
          row.classList.add("ask");
          title.textContent = hit.title + " — tap again to run";
          return;
        }
        send({ kind: "run", query: m.query, key: hit.key, confirmed: hit.confirm });
        row.classList.remove("ask");
        title.textContent = hit.title + " ✓";
      });
      list.append(row);
    }
    $("search-note").textContent = m.hits.length ? "" : "Nothing found.";
  }
  let searchTimer = null;
  $("query").addEventListener("input", () => {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => send({ kind: "search", query: $("query").value }), 120);
  });

  // Tabs, remembered on this phone.
  const TABS = ["brushes", "colours", "play", "search"];
  let tab = "brushes";
  try { tab = localStorage.getItem("symphony.tab") || tab; } catch (e) { /* default */ }
  if (!TABS.includes(tab)) tab = "brushes";
  function showTab(name) {
    tab = name;
    try { localStorage.setItem("symphony.tab", name); } catch (e) { /* not kept */ }
    for (const t of TABS) $("tab-" + t).classList.toggle("hidden", t !== name);
    for (const b of document.querySelectorAll("[data-tab]")) b.classList.toggle("on", b.dataset.tab === name);
    if (name === "search") send({ kind: "search", query: $("query").value });
  }
  for (const b of document.querySelectorAll("[data-tab]")) {
    b.addEventListener("click", () => showTab(b.dataset.tab));
  }

  function hidePanels() {
    for (const id of ["size", "tabs", "tab-brushes", "tab-colours", "tab-play", "tab-search"]) {
      $(id).classList.add("hidden");
    }
  }

  function connect() {
    if (!key()) {
      status("Not paired", "off");
      $("help").textContent =
        "In Symphony, open Preferences → Devices (or search “Connect device”) and scan the code with this phone's camera.";
      return;
    }
    status("Connecting…");
    ws = new WebSocket("ws://" + location.host + "/ws");
    seq = 0;
    opened = false;
    welcomed = false;
    ws.onopen = () => {
      opened = true;
      const hello = { kind: "hello", name: deviceName() };
      if (pairing) send(hello, { p: pairing.code });
      else send(hello, { d: saved.id });
    };
    ws.onmessage = (e) => {
      const m = open(e.data);
      if (!m) return;
      if (m.kind === "welcome") {
        welcomed = true;
        if (pairing) {
          saved = { id: m.device, key: pairing.key };
          try {
            localStorage.setItem(STORE, JSON.stringify({ id: saved.id, key: toB64(saved.key) }));
          } catch (err) { /* stays paired until the page closes */ }
          pairing = null;
        }
        status("Connected", "on");
        $("help").textContent = "";
        for (const panel of ["tool-size", "brushes", "colours", "playback"]) {
          send({ kind: "subscribe", panel });
        }
        $("tabs").classList.remove("hidden");
        showTab(tab);
      } else if (m.kind === "snapshot") {
        if (m.panel === "tool-size") showSize(m.state);
        else if (m.panel === "brushes") showBrushes(m.state);
        else if (m.panel === "colours") showColours(m.state);
        else if (m.panel === "playback") showPlay(m.state);
      } else if (m.kind === "results") {
        showResults(m);
      }
    };
    ws.onclose = () => {
      ws = null;
      if (pairing) {
        // The code was refused (used, old or wrong).
        pairing = null;
        hidePanels();
        status("Pairing failed", "off");
        $("help").textContent = "That code has expired or was already used. Show a new code in Symphony and scan it again.";
        return;
      }
      if (opened && !welcomed) {
        // Symphony answered but refused this phone: it was forgotten.
        saved = null;
        try { localStorage.removeItem(STORE); } catch (err) { /* nothing kept */ }
        hidePanels();
        status("Not paired", "off");
        $("help").textContent = "Symphony doesn't know this phone anymore. Show a new code in Preferences → Devices and scan it.";
        return;
      }
      status("Reconnecting…", "off");
      $("help").textContent =
        "Symphony isn't answering. Check that it's open with Devices started and that both are on the same Wi-Fi.";
      setTimeout(connect, 2000);
    };
  }
  connect();
})();
