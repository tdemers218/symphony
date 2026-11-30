// Symphony's remote panels (docs/plans/remote-workspace.md). Every message
// is sealed with nacl.secretbox using the key from the QR code, which rides
// after "#" in the link: browsers never send that part over the network.
// The page copies the app's look: its tokens, metrics and drawing code
// (views/panels.rs paint_sample, views/timing.rs ruler and frame tag).
"use strict";

(function () {
  const STORE = "symphony.device";
  const $ = (id) => document.getElementById(id);
  const css = getComputedStyle(document.documentElement);
  const token = (name) => css.getPropertyValue(name).trim();
  const ZOOM = parseFloat(token("--zoom")) || 1;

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
  // Answered, then hung up before welcoming us: not trusted (anymore).
  let opened = false;
  let welcomed = false;

  function status(text, kind) {
    $("status").textContent = text;
    $("dot").className = "dot" + (kind ? " " + kind : "");
  }
  function help(text) {
    $("help").textContent = text;
    $("help-card").classList.toggle("hidden", !text);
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

  const el = (tag, cls, text) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text !== undefined) e.textContent = text;
    return e;
  };
  const rgba = (c) => "rgba(" + c[0] + "," + c[1] + "," + c[2] + "," + (c[3] / 255) + ")";
  const hex = (c) => "#" + c.slice(0, 3).map((v) => v.toString(16).padStart(2, "0")).join("");

  // The app's slider: the fill runs up to the knob.
  function fill(slider) {
    const span = Number(slider.max) - Number(slider.min);
    const p = span > 0 ? (100 * (Number(slider.value) - Number(slider.min))) / span : 0;
    slider.style.setProperty("--p", p + "%");
  }

  // A canvas drawn in the app's points, sharp on this screen.
  function surface(canvas) {
    const w = canvas.offsetWidth, h = canvas.offsetHeight;
    const scale = (window.devicePixelRatio || 1) * ZOOM;
    canvas.width = Math.max(1, Math.round(w * scale));
    canvas.height = Math.max(1, Math.round(h * scale));
    const g = canvas.getContext("2d");
    g.setTransform(scale, 0, 0, scale, 0, 0);
    return { g, w, h };
  }

  // ---- Tool size -------------------------------------------------------

  let size = null;
  let dragging = false;
  // The slider is logarithmic: small sizes get most of its length.
  const toSlider = (v, s) => Math.round(1000 * Math.log(v / s.min) / Math.log(s.max / s.min));
  const fromSlider = (x, s) => s.min * Math.pow(s.max / s.min, x / 1000);
  const TOOL_ICONS = { Brush: "brush", Pencil: "pencil", Eraser: "eraser", Line: "line" };

  function showSize(s) {
    size = s;
    $("size").classList.remove("hidden");
    $("tool").textContent = s.tool;
    $("tool-icon").setAttribute("href", "#i-" + (TOOL_ICONS[s.tool] || "brush"));
    $("size-value").textContent = s.size.toFixed(1);
    $("size-slider").disabled = !s.enabled;
    $("size-note").textContent = s.enabled ? "" : "Pick a Brush, Pencil, Line or Eraser in Symphony.";
    if (!dragging) $("size-slider").value = toSlider(s.size, s);
    fill($("size-slider"));
  }
  const slider = $("size-slider");
  slider.addEventListener("input", () => {
    if (!size) return;
    fill(slider);
    const v = fromSlider(Number(slider.value), size);
    $("size-value").textContent = v.toFixed(1);
    throttled("size", { kind: "set", prop: "tool.size", value: v });
  });
  slider.addEventListener("pointerdown", () => (dragging = true));
  window.addEventListener("pointerup", () => (dragging = false));
  window.addEventListener("pointercancel", () => (dragging = false));

  // ---- Brushes ---------------------------------------------------------

  // The app's sample stroke (views/panels.rs paint_sample): pressure swells
  // and fades along a gentle wave, or follows the Pencil's stencil.
  function drawSample(canvas, p, ink, stage, gamma, radius) {
    const { g, w, h } = surface(canvas);
    g.fillStyle = "rgb(" + stage.join(",") + ")";
    g.beginPath();
    g.roundRect(0, 0, w, h, radius);
    g.fill();
    g.fillStyle = g.strokeStyle = rgba(ink);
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
    const curve = (raw) => Math.pow(Math.min(Math.max(raw, 0), 1), Math.min(Math.max(gamma, 0.2), 5));
    const pt = (i) => {
      const t = i / n;
      const pressure = p.stencil ? stencilAt(p.stencil, t) : curve(Math.sin(t * Math.PI));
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

  let brushes = null;
  function showBrushes(s) {
    brushes = s;
    $("brushes-title").textContent = s.tool;
    const list = $("presets");
    list.replaceChildren();
    for (const p of s.presets) {
      const row = el("button", "preset" + (p.name === s.current ? " on" : ""));
      const canvas = el("canvas");
      canvas._preset = p;
      row.append(canvas, el("span", "", p.name));
      if (p.stencil) row.append(el("small", "", "Stencil"));
      row.addEventListener("click", () => send({ kind: "act", panel: "brushes", action: { pick: p.name } }));
      list.append(row);
    }
    $("brushes-note").textContent = !s.active
      ? "Picking a preset switches Symphony to the " + s.tool + "."
      : s.changed ? "Changed from " + s.current + "." : "";
    if (tab === "brushes") drawBrushes();
  }
  // Canvases measure nothing while their tab is hidden: draw on showing.
  function drawBrushes() {
    if (!brushes) return;
    drawSample($("preview"), brushes.now, brushes.ink, brushes.stage, brushes.gamma, 4);
    for (const c of document.querySelectorAll(".preset canvas")) {
      drawSample(c, c._preset, brushes.ink, brushes.stage, 1, 3);
    }
  }

  // ---- Colours ---------------------------------------------------------

  let colours = null;
  let editing = false;
  let opacityDrag = false;
  function current() {
    return colours && colours.swatches.find((w) => w.id === colours.current);
  }
  function showColours(s) {
    colours = s;
    $("palette-name").textContent = s.palette;
    // While the phone's colour picker is open, keep its input in place.
    if (!editing) {
      const list = $("swatches");
      list.replaceChildren();
      for (const w of s.swatches) {
        const on = w.id === s.current;
        const row = el("div", "swatch" + (on ? " on" : ""));
        row.setAttribute("role", "button");
        row.setAttribute("aria-label", w.name);
        const chip = el("span", "chip");
        const paint = el("i");
        paint.style.background = rgba(w.rgba);
        chip.append(paint);
        // The current colour's chip opens the phone's colour picker, as
        // the app's chip opens its editor.
        if (on) {
          const input = el("input");
          input.type = "color";
          input.value = hex(w.rgba);
          input.setAttribute("aria-label", "Edit " + w.name);
          input.addEventListener("input", () => {
            editing = true;
            paint.style.background = input.value;
            sendColour(input.value);
          });
          input.addEventListener("change", () => { editing = false; sendColour(input.value); });
          input.addEventListener("blur", () => (editing = false));
          chip.append(input);
        }
        row.append(chip, el("span", "", w.name));
        if (w.protected) row.append(el("b", "lock"));
        row.addEventListener("click", (e) => {
          if (e.target.tagName !== "INPUT") send({ kind: "act", panel: "colours", action: { swatch: w.id } });
        });
        list.append(row);
      }
    }
    const c = current();
    if (c) {
      if (!opacityDrag) $("opacity-slider").value = c.rgba[3];
      fill($("opacity-slider"));
      $("opacity-value").textContent = Math.round(Number($("opacity-slider").value) / 2.55) + "%";
    }
  }
  function sendColour(h) {
    const c = current();
    if (!c) return;
    const value = h ? [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16)) : c.rgba.slice(0, 3);
    value.push(Number($("opacity-slider").value));
    throttled("colour", { kind: "act", panel: "colours", action: { swatch: c.id, rgba: value } });
  }
  const opacity = $("opacity-slider");
  opacity.addEventListener("input", () => {
    opacityDrag = true;
    fill(opacity);
    $("opacity-value").textContent = Math.round(Number(opacity.value) / 2.55) + "%";
    sendColour(null);
  });
  opacity.addEventListener("change", () => (opacityDrag = false));
  window.addEventListener("pointerup", () => (opacityDrag = false));

  // ---- Playback --------------------------------------------------------

  let play = null;
  let scrubbing = false;
  let shownFrame = 1;
  // The Timeline's beats (views/timing.rs ruler_steps): at 24 fps, numbers
  // every 6, a half second every 12, a second every 24.
  function rulerSteps(fps) {
    const second = Math.max(1, Math.round(fps));
    const half = second % 2 === 0 ? second / 2 : second;
    const d = [4, 6, 5, 3, 2].find((d) => second % d === 0 && second / d >= 3);
    return [Math.max(1, d ? second / d : half), Math.max(1, half), second];
  }
  const RULER_PAD = 8;
  function frameAt(clientX) {
    const canvas = $("ruler");
    const r = canvas.getBoundingClientRect();
    const w = canvas.offsetWidth;
    const x = ((clientX - r.left) / r.width) * w;
    const cw = (w - 2 * RULER_PAD) / play.length;
    return Math.min(play.length, Math.max(1, Math.floor((x - RULER_PAD) / cw) + 1));
  }
  function drawRuler(frame) {
    if (!play) return;
    const { g, w, h } = surface($("ruler"));
    const len = Math.max(1, play.length);
    const cw = (w - 2 * RULER_PAD) / len;
    const fx = (f) => RULER_PAD + (f - 1) * cw;
    const top = 2, bottom = h - 2;
    // The playback range, as a band along the ruler.
    if (play.range) {
      const a = Math.min(Math.max(Math.min(play.range[0], play.range[1]), 1), len);
      const b = Math.min(Math.max(Math.max(play.range[0], play.range[1]), 1), len);
      g.fillStyle = "rgba(240, 166, 58, 0.16)";
      g.beginPath(); g.roundRect(fx(a), top + 2, fx(b) + cw - fx(a), bottom - top - 4, 4); g.fill();
    }
    const [small, half, second] = rulerSteps(play.fps);
    let labels = small * cw >= 22 ? small : half;
    while (labels * cw < 22) labels += second;
    g.strokeStyle = token("--line-strong");
    g.lineWidth = 1;
    g.font = "11px Mono";
    g.textAlign = "center";
    g.textBaseline = "top";
    for (let f = 1; f <= len; f++) {
      const level = f % second === 0 ? 3 : f % half === 0 ? 2 : f % small === 0 ? 1 : 0;
      if (level === 0 && cw < 3) continue;
      const x = fx(f) + cw / 2;
      const t = level === 0 ? 22 : level === 1 ? 18 : 15;
      g.beginPath(); g.moveTo(x, top + t); g.lineTo(x, bottom - 2); g.stroke();
      if (f === 1 || f % labels === 0) {
        g.fillStyle = level === 3 ? token("--text-primary") : token("--text-secondary");
        g.fillText(String(f), x, top + 4);
      }
    }
    // The amber playhead and its frame tag (D3.9).
    const amber = token("--accent-time");
    const cx = fx(Math.min(frame, len)) + cw / 2;
    g.strokeStyle = amber;
    g.lineWidth = 1.5;
    g.beginPath(); g.moveTo(cx, bottom - 4); g.lineTo(cx, bottom); g.stroke();
    const text = String(frame);
    const tw = 10 + 7 * text.length;
    const tx = Math.min(Math.max(cx - tw / 2, 0), w - tw);
    g.fillStyle = amber;
    g.beginPath(); g.roundRect(tx, bottom - 20, tw, 16, 4); g.fill();
    g.fillStyle = token("--bg-base");
    g.textBaseline = "middle";
    g.fillText(text, tx + tw / 2, bottom - 12 + 0.5);
  }
  function showPlay(s) {
    play = s;
    if (!scrubbing) shownFrame = s.frame;
    $("frame-value").textContent = "Frame " + shownFrame;
    $("play-range").textContent = s.range ? "Plays frames " + s.range[0] + " to " + s.range[1] : "Plays the whole scene";
    $("play").setAttribute("aria-label", s.playing ? "Pause" : "Play");
    $("play-icon").setAttribute("href", s.playing ? "#i-pause" : "#i-play");
    $("play").classList.toggle("on", s.playing);
    $("loop").classList.toggle("on", s.loop);
    if (tab === "play") drawRuler(shownFrame);
  }
  const ruler = $("ruler");
  function scrub(e) {
    if (!play) return;
    shownFrame = frameAt(e.clientX);
    $("frame-value").textContent = "Frame " + shownFrame;
    drawRuler(shownFrame);
    throttled("frame", { kind: "act", panel: "playback", action: { frame: shownFrame } });
  }
  ruler.addEventListener("pointerdown", (e) => {
    scrubbing = true;
    try { ruler.setPointerCapture(e.pointerId); } catch (err) { /* a synthetic pointer */ }
    scrub(e);
  });
  ruler.addEventListener("pointermove", (e) => { if (scrubbing) scrub(e); });
  ruler.addEventListener("pointerup", () => (scrubbing = false));
  ruler.addEventListener("pointercancel", () => (scrubbing = false));
  for (const b of document.querySelectorAll("[data-do]")) {
    b.addEventListener("click", () => send({ kind: "act", panel: "playback", action: { do: b.dataset.do } }));
  }

  // ---- Search ----------------------------------------------------------

  // Results come from Symphony's own search. Results that can't be undone
  // easily ask for a second tap.
  let asked = null;
  function showResults(m) {
    if (m.query !== $("query").value) return;
    const list = $("results");
    list.replaceChildren();
    asked = null;
    for (const hit of m.hits) {
      const row = el("button", "hit");
      const title = el("span", "", hit.title);
      const kind = el("small", "", hit.kind);
      row.append(title, kind);
      if (hit.shortcut) row.append(el("small", "", hit.shortcut));
      row.addEventListener("click", () => {
        if (hit.confirm && asked !== row) {
          if (asked) asked.classList.remove("ask");
          asked = row;
          row.classList.add("ask");
          kind.textContent = "Tap again";
          return;
        }
        send({ kind: "run", query: m.query, key: hit.key, confirmed: hit.confirm });
        row.classList.remove("ask");
        kind.textContent = "Done";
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

  // ---- Tabs: the app's view tabs, whose highlight slides ---------------

  const TABS = ["brushes", "colours", "play", "search"];
  let tab = "brushes";
  try { tab = localStorage.getItem("symphony.tab") || tab; } catch (e) { /* default */ }
  if (!TABS.includes(tab)) tab = "brushes";
  function placeSlide(animate) {
    const on = document.querySelector('[data-tab="' + tab + '"]');
    const slide = $("tab-slide");
    if (!on || !on.offsetWidth) return;
    slide.style.transition = animate ? "" : "none";
    slide.style.left = on.offsetLeft + "px";
    slide.style.width = on.offsetWidth + "px";
  }
  function showTab(name, animate) {
    tab = name;
    try { localStorage.setItem("symphony.tab", name); } catch (e) { /* not kept */ }
    for (const t of TABS) $("tab-" + t).classList.toggle("hidden", t !== name);
    for (const b of document.querySelectorAll("[data-tab]")) b.classList.toggle("on", b.dataset.tab === name);
    placeSlide(animate);
    if (name === "brushes") drawBrushes();
    if (name === "play") drawRuler(shownFrame);
    if (name === "search") send({ kind: "search", query: $("query").value });
  }
  for (const b of document.querySelectorAll("[data-tab]")) {
    b.addEventListener("click", () => showTab(b.dataset.tab, true));
  }
  window.addEventListener("resize", () => {
    placeSlide(false);
    if (tab === "brushes") drawBrushes();
    if (tab === "play") drawRuler(shownFrame);
  });
  // The interface fonts arrive after the first layout: measure again.
  if (document.fonts) {
    document.fonts.ready.then(() => {
      placeSlide(false);
      if (tab === "play") drawRuler(shownFrame);
    });
  }

  function hidePanels() {
    for (const id of ["size", "views"]) $(id).classList.add("hidden");
  }

  // ---- Connection ------------------------------------------------------

  function connect() {
    if (!key()) {
      status("Not paired", "off");
      help("In Symphony, open Preferences → Devices (or search “Connect device”) and scan the code with this phone's camera.");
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
        help("");
        for (const panel of ["tool-size", "brushes", "colours", "playback"]) {
          send({ kind: "subscribe", panel });
        }
        $("views").classList.remove("hidden");
        showTab(tab, false);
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
        help("That code has expired or was already used. Show a new code in Symphony and scan it again.");
        return;
      }
      if (opened && !welcomed) {
        // Symphony answered but refused this phone: it was forgotten.
        saved = null;
        try { localStorage.removeItem(STORE); } catch (err) { /* nothing kept */ }
        hidePanels();
        status("Not paired", "off");
        help("Symphony doesn't know this phone anymore. Show a new code in Preferences → Devices and scan it.");
        return;
      }
      status("Reconnecting…", "off");
      help("Symphony isn't answering. Check that it's open with Devices started and that both are on the same Wi-Fi.");
      setTimeout(connect, 2000);
    };
  }
  connect();
})();
