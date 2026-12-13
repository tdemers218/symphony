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
  const toUrl = (bytes) => toB64(bytes).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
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
  // A Home Screen icon's link carries this device's pairing ("d" and "k"):
  // on iOS the icon opens with storage of its own, empty, not the
  // browser's. Opened as that app, keep it and tidy the address.
  const standalone = navigator.standalone === true ||
    (window.matchMedia && matchMedia("(display-mode: standalone)").matches);
  if (!pairing && fragment.get("d") && fragment.get("k")) {
    try {
      saved = { id: fragment.get("d"), key: fromUrl(fragment.get("k")) };
      localStorage.setItem(STORE, JSON.stringify({ id: saved.id, key: toB64(saved.key) }));
    } catch (e) { /* stays paired while the page is open */ }
    // "m": moved here from the computer's address (see moveHome).
    if (standalone || fragment.get("m")) history.replaceState(null, "", location.pathname);
  }

  // Pairing by the six digits Symphony shows: a key pair for this try,
  // the digits, and the key agreed with Symphony once it answers.
  let typed = null;
  const key = () => (typed ? typed.key : pairing ? pairing.key : saved && saved.key);
  // The page Symphony serves now (server.rs page_version).
  const PAGE = (document.querySelector('meta[name="symphony-page"]') || {}).content;
  let ws = null;
  let seq = 0;
  // Answered, then hung up before welcoming us: not trusted (anymore).
  let opened = false;
  let welcomed = false;

  function status(text, kind) {
    $("status").textContent = text;
    $("dot").className = "dot" + (kind ? " " + kind : "");
  }
  function help(text, scan) {
    $("help").textContent = text;
    $("scan-row").classList.toggle("hidden", !scan);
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

  // The app's colour maths (egui's ecolor): HSV in linear light, shown in
  // sRGB, so the phone and the app agree on every colour.
  const toLinear = (u) => (u <= 10 ? u / 3294.6 : Math.pow((u + 14.025) / 269.025, 2.4));
  const toGamma = (l) => (l <= 0 ? 0 : l <= 0.0031308 ? Math.round(3294.6 * l)
    : l <= 1 ? Math.round(269.025 * Math.pow(l, 1 / 2.4) - 14.025) : 255);
  function hsvToRgb(h, s, v) {
    h = ((h % 1) + 1) % 1;
    s = Math.min(Math.max(s, 0), 1);
    const f = h * 6 - Math.floor(h * 6);
    const p = v * (1 - s), q = v * (1 - f * s), t = v * (1 - (1 - f) * s);
    switch (Math.floor(h * 6) % 6) {
      case 0: return [v, t, p];
      case 1: return [q, v, p];
      case 2: return [p, v, t];
      case 3: return [p, q, v];
      case 4: return [t, p, v];
      default: return [v, p, q];
    }
  }
  function rgbToHsv(r, g, b) {
    const min = Math.min(r, g, b), max = Math.max(r, g, b), range = max - min;
    let h = 0;
    if (max !== min) {
      if (max === r) h = (g - b) / (6 * range);
      else if (max === g) h = (b - r) / (6 * range) + 1 / 3;
      else h = (r - g) / (6 * range) + 2 / 3;
    }
    h = (h + 1) % 1;
    return [h, max === 0 ? 0 : 1 - min / max, max];
  }
  const srgbOf = (hsv) => hsvToRgb(hsv[0], hsv[1], hsv[2]).map(toGamma);
  const hsvOf = (c) => rgbToHsv(toLinear(c[0]), toLinear(c[1]), toLinear(c[2]));

  // OKLab and OKLCH, as symphony-core's colour.rs (same matrices, same
  // gamut test and mapping), for the Value layout.
  const srgbLinear = (u) => { const c = u / 255; return c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4); };
  const srgbByte = (l) => {
    const c = Math.min(Math.max(l, 0), 1);
    return Math.round(255 * (c <= 0.0031308 ? c * 12.92 : 1.055 * Math.pow(c, 1 / 2.4) - 0.055));
  };
  function labToLinear(L, a, b) {
    let l = L + 0.39633778 * a + 0.21580376 * b;
    let m = L - 0.105561346 * a - 0.06385417 * b;
    let s = L - 0.08948418 * a - 1.2914855 * b;
    l = l * l * l; m = m * m * m; s = s * s * s;
    return [4.0767417 * l - 3.3077116 * m + 0.23096994 * s,
      -1.268438 * l + 2.6097574 * m - 0.34131938 * s,
      -0.0041960863 * l - 0.7034186 * m + 1.7076147 * s];
  }
  function lchOf(c) {
    const [r, g, b] = c.slice(0, 3).map(srgbLinear);
    const l = Math.cbrt(0.41222146 * r + 0.53633255 * g + 0.051445995 * b);
    const m = Math.cbrt(0.2119035 * r + 0.6806995 * g + 0.10739696 * b);
    const s = Math.cbrt(0.08830246 * r + 0.28171885 * g + 0.6299787 * b);
    const L = 0.21045426 * l + 0.7936178 * m - 0.004072047 * s;
    const A = 1.9779985 * l - 2.4285922 * m + 0.4505937 * s;
    const B = 0.025904037 * l + 0.78277177 * m - 0.80867577 * s;
    return [L, Math.hypot(A, B), ((Math.atan2(B, A) * 180) / Math.PI + 360) % 360];
  }
  const fits = (rgb) => {
    const size = Math.max(Math.abs(rgb[0]), Math.abs(rgb[1]), Math.abs(rgb[2]));
    return rgb.every((c) => c >= -2e-6 * size && c <= 1 + 2e-6);
  };
  const labOf = (l, c, h) => { const r = (h * Math.PI) / 180; return [l, c * Math.cos(r), c * Math.sin(r)]; };
  function maxChroma(l, h) {
    if (l <= 0 || l >= 1) return 0;
    let lo = 0, hi = 0.4;
    for (let i = 0; i < 20; i++) {
      const mid = (lo + hi) / 2;
      if (fits(labToLinear(...labOf(l, mid, h)))) lo = mid; else hi = mid;
    }
    return lo;
  }
  function lchToSrgb(l, c, h) {
    l = Math.min(Math.max(l, 0), 1);
    c = Math.max(c, 0);
    if (!fits(labToLinear(...labOf(l, c, h)))) c = Math.min(c, maxChroma(l, h));
    return labToLinear(...labOf(l, c, h)).map(srgbByte);
  }
  // The Value layout's shape at a lightness (views/colour_picker.rs
  // value_shape): each hue's most chroma, the softened outline drawn for
  // it, and the outline's bounds in a and b.
  function softRing(v, passes) {
    let a = v.slice();
    const n = a.length;
    for (let p = 0; p < passes; p++) {
      const b = a.map((_, i) => (a[(i + n - 1) % n] + 2 * a[i] + a[(i + 1) % n]) / 4);
      a = b;
    }
    return a;
  }
  function valueShape(l) {
    const edges = [];
    for (let i = 0; i < 90; i++) edges.push(maxChroma(l, i * 4));
    const soft = softRing(edges, 24);
    const lo = [0, 0], hi = [0, 0];
    soft.forEach((c, i) => {
      const p = [c * Math.cos((i * 4 * Math.PI) / 180), c * Math.sin((i * 4 * Math.PI) / 180)];
      for (let k = 0; k < 2; k++) { lo[k] = Math.min(lo[k], p[k]); hi[k] = Math.max(hi[k], p[k]); }
    });
    const size = [Math.max(hi[0] - lo[0], 0.04), Math.max(hi[1] - lo[1], 0.04)];
    const outline = soft.map((c) => Math.max(c, 0.02));
    // Either list at any hue, between the 4° steps.
    const at = (list, h) => {
      const f = (((h % 360) + 360) % 360) / 4, i = Math.floor(f) % 90, k = f - Math.floor(f);
      return list[i] * (1 - k) + list[(i + 1) % 90] * k;
    };
    return { edges, outline, size, middle: [(hi[0] + lo[0]) / 2, (hi[1] + lo[1]) / 2], at };
  }

  let colours = null;
  let opacityDrag = false;
  // The editor: open or not, its layout (kept on this phone), the colour
  // as HSV (so a grey keeps the hue it was given), and the colour it had
  // when opened.
  const editor = { open: false, layout: "wheel", hsv: [0, 0, 0], lch: [0, 0, 0], before: null, target: null, swatch: null, sentAt: 0 };
  try { editor.layout = localStorage.getItem("symphony.picker") || "wheel"; } catch (e) { /* default */ }
  if (!["wheel", "square", "value"].includes(editor.layout)) editor.layout = "wheel";

  function current() {
    return colours && colours.swatches.find((w) => w.id === colours.current);
  }
  function showColours(s) {
    colours = s;
    $("palette-name").textContent = s.palette;
    // While a finger is on the picker, keep the rows still.
    if (!editor.target) {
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
        row.append(chip, el("span", "", w.name));
        if (w.protected) row.append(el("b", "lock"));
        // The whole row picks the colour; the current colour's chip opens
        // its editor, as in the app.
        row.addEventListener("click", (e) => {
          if (on && chip.contains(e.target)) toggleEditor();
          else send({ kind: "act", panel: "colours", action: { swatch: w.id } });
        });
        list.append(row);
      }
    }
    const c = current();
    if (!c) return;
    if (!opacityDrag) $("opacity-slider").value = c.rgba[3];
    fill($("opacity-slider"));
    $("opacity-value").textContent = Math.round(Number($("opacity-slider").value) / 2.55) + "%";
    if (editor.swatch !== c.id) {
      // Another colour is current: the editor starts over from it.
      editor.swatch = c.id;
      editor.before = c.rgba.slice();
    }
    // Not mid-drag, and not just after sending: Symphony may not have
    // answered yet, and the editor shouldn't jump back for a moment.
    if (!editor.target && Date.now() - editor.sentAt > 400) {
      const shown = srgbOf(editor.hsv);
      if (shown.some((v, i) => v !== c.rgba[i])) editor.hsv = hsvOf(c.rgba);
      const kept = lchToSrgb(...editor.lch);
      if (kept.some((v, i) => v !== c.rgba[i])) editor.lch = lchOf(c.rgba);
    }
    if (editor.open && tab === "colours") drawEditor();
  }
  function toggleEditor() {
    editor.open = !editor.open;
    const c = current();
    if (editor.open && c) {
      editor.before = c.rgba.slice();
      editor.hsv = hsvOf(c.rgba);
      editor.lch = lchOf(c.rgba);
    }
    $("editor").classList.toggle("hidden", !editor.open);
    $("colour-tip").textContent = editor.open ? "" : "Tap the current colour's chip to edit it.";
    if (editor.open) drawEditor();
  }
  function sendColour(rgb) {
    const c = current();
    if (!c) return;
    const value = rgb.slice(0, 3);
    value.push(Number($("opacity-slider").value));
    editor.sentAt = Date.now();
    throttled("colour", { kind: "act", panel: "colours", action: { swatch: c.id, rgba: value } });
  }
  const opacity = $("opacity-slider");
  opacity.addEventListener("input", () => {
    opacityDrag = true;
    fill(opacity);
    $("opacity-value").textContent = Math.round(Number(opacity.value) / 2.55) + "%";
    const c = current();
    if (c) sendColour(c.rgba);
  });
  opacity.addEventListener("change", () => (opacityDrag = false));
  window.addEventListener("pointerup", () => (opacityDrag = false));

  // The layouts' geometry, in points, as in views/colour_picker.rs.
  function geometry(w, h) {
    if (editor.layout === "wheel") {
      const size = Math.min(w, h);
      const centre = [w / 2, h / 2];
      const outer = size / 2 - 2, inner = outer - 18;
      const half = (inner - 6) / Math.SQRT2;
      return { centre, outer, inner, field: [centre[0] - half, centre[1] - half, 2 * half, 2 * half] };
    }
    if (editor.layout === "square") {
      return { field: [0, 0, w - 26, h], bar: [w - 18, 0, 18, h] };
    }
    // Value: the shape's bounds fitted into a square field, bar under it.
    const side = h - 26;
    const shape = valueShape(editor.lch[0]);
    const scale = (side - 4) / Math.max(shape.size[0], shape.size[1]);
    const centre = [w / 2 - shape.middle[0] * scale, side / 2 + shape.middle[1] * scale];
    return { field: [0, 0, w, side], bar: [0, h - 18, w, 18], shape, scale, centre };
  }
  // The picker, a pixel at a time, then the app's markers.
  function drawEditor() {
    const canvas = $("picker");
    const { g, w, h } = surface(canvas);
    const geo = geometry(w, h);
    const [hue, sat, val] = editor.hsv;
    const res = 2;
    const iw = Math.ceil(w * res), ih = Math.ceil(h * res);
    const img = new ImageData(iw, ih);
    const inside = (r, x, y) => x >= r[0] && x <= r[0] + r[2] && y >= r[1] && y <= r[1] + r[3];
    for (let py = 0; py < ih; py++) {
      for (let px = 0; px < iw; px++) {
        const x = (px + 0.5) / res, y = (py + 0.5) / res;
        let hsv = null, alpha = 1, rgbOut = null;
        if (editor.layout === "wheel") {
          const dx = x - geo.centre[0], dy = y - geo.centre[1];
          const d = Math.hypot(dx, dy);
          if (d >= geo.inner - 0.5 && d <= geo.outer + 0.5) {
            const ang = Math.atan2(dx, -dy) / (2 * Math.PI);
            hsv = [(ang + 1) % 1, 1, 1];
            alpha = Math.min(1, d - geo.inner + 0.5, geo.outer + 0.5 - d);
          } else if (inside(geo.field, x, y)) {
            hsv = [hue, (x - geo.field[0]) / geo.field[2], 1 - (y - geo.field[1]) / geo.field[3]];
          }
        } else if (editor.layout === "square") {
          if (inside(geo.field, x, y)) hsv = [hue, x / geo.field[2], 1 - y / geo.field[3]];
          else if (inside(geo.bar, x, y)) hsv = [y / geo.bar[3], 1, 1];
        } else if (inside(geo.field, x, y)) {
          // Each hue's colours spread from grey out to the soft outline.
          const dx = x - geo.centre[0], dy = -(y - geo.centre[1]);
          const hh = ((Math.atan2(dy, dx) * 180) / Math.PI + 360) % 360;
          const reach = geo.shape.at(geo.shape.outline, hh) * geo.scale;
          const d = Math.hypot(dx, dy);
          if (d <= reach + 0.5) {
            const t = Math.min(d / reach, 1);
            rgbOut = lchToSrgb(editor.lch[0], t * geo.shape.at(geo.shape.edges, hh), hh);
            alpha = Math.min(1, reach + 0.5 - d);
          }
        } else if (inside(geo.bar, x, y)) {
          rgbOut = lchToSrgb(x / geo.bar[2], editor.lch[1], editor.lch[2]);
        }
        if (!hsv && !rgbOut) continue;
        const [r, gg, b] = rgbOut || srgbOf(hsv);
        const i = 4 * (py * iw + px);
        img.data[i] = r; img.data[i + 1] = gg; img.data[i + 2] = b;
        img.data[i + 3] = Math.round(255 * Math.max(0, alpha));
      }
    }
    const off = document.createElement("canvas");
    off.width = iw; off.height = ih;
    off.getContext("2d").putImageData(img, 0, 0);
    g.imageSmoothingEnabled = true;
    g.drawImage(off, 0, 0, w, h);
    const marker = (x, y, r) => {
      g.beginPath(); g.arc(x, y, r, 0, 2 * Math.PI);
      g.lineWidth = 3; g.strokeStyle = "#000"; g.stroke();
      g.lineWidth = 1.4; g.strokeStyle = "#fff"; g.stroke();
    };
    const tick = (x, y, tw, th) => {
      g.beginPath(); g.roundRect(x - tw / 2, y - th / 2, tw, th, 2);
      g.lineWidth = 1.4; g.strokeStyle = "#fff"; g.stroke();
    };
    const f = geo.field;
    if (editor.layout === "wheel") {
      const mid = (geo.inner + geo.outer) / 2;
      marker(geo.centre[0] + Math.sin(hue * 2 * Math.PI) * mid, geo.centre[1] - Math.cos(hue * 2 * Math.PI) * mid, 6);
      marker(f[0] + sat * f[2], f[1] + (1 - val) * f[3], 5);
    } else if (editor.layout === "square") {
      tick(geo.bar[0] + 9, hue * geo.bar[3], 22, 5);
      marker(sat * f[2], (1 - val) * f[3], 5);
    } else {
      const [l, c, hh] = editor.lch;
      const most = maxChroma(l, hh);
      const t = most > 1e-4 ? Math.min(c / most, 1) : 0;
      const reach = t * geo.shape.at(geo.shape.outline, hh) * geo.scale;
      tick(l * geo.bar[2], geo.bar[1] + 9, 5, 22);
      marker(geo.centre[0] + Math.cos((hh * Math.PI) / 180) * reach,
        geo.centre[1] - Math.sin((hh * Math.PI) / 180) * reach, 5);
    }
    // New and current, and the hex code.
    const now = editor.layout === "value" ? lchToSrgb(...editor.lch) : srgbOf(editor.hsv);
    const c = current();
    const a = c ? c.rgba[3] : 255;
    $("new-chip").style.background = rgba(now.concat(a));
    if (editor.before) $("old-chip").style.background = rgba(editor.before);
    if (document.activeElement !== $("hex")) $("hex").value = hex(now);
    for (const b of document.querySelectorAll("[data-layout]")) b.classList.toggle("on", b.dataset.layout === editor.layout);
  }
  // A drag picks what the press began on, as in the app.
  function pickAt(e, start) {
    const canvas = $("picker");
    const r = canvas.getBoundingClientRect();
    const w = canvas.offsetWidth, h = canvas.offsetHeight;
    const x = ((e.clientX - r.left) / r.width) * w, y = ((e.clientY - r.top) / r.height) * h;
    const geo = geometry(w, h);
    const clamp = (v) => Math.min(Math.max(v, 0), 1);
    const f = geo.field;
    if (start) {
      if (editor.layout === "wheel") editor.target = Math.hypot(x - geo.centre[0], y - geo.centre[1]) > geo.inner - 2 ? "ring" : "field";
      else if (editor.layout === "square") editor.target = x > f[0] + f[2] + 4 ? "bar" : "field";
      else editor.target = y > f[1] + f[3] + 4 ? "bar" : "field";
    }
    const hsv = editor.hsv;
    if (editor.target === "ring") {
      hsv[0] = ((Math.atan2(x - geo.centre[0], -(y - geo.centre[1])) / (2 * Math.PI)) + 1) % 1;
    } else if (editor.layout === "value") {
      const lch = editor.lch;
      if (editor.target === "bar") lch[0] = clamp(x / geo.bar[2]);
      else {
        const dx = x - geo.centre[0], dy = y - geo.centre[1];
        lch[2] = ((Math.atan2(-dy, dx) * 180) / Math.PI + 360) % 360;
        // Past the edge picks the edge.
        const reach = geo.shape.at(geo.shape.outline, lch[2]) * geo.scale;
        lch[1] = Math.min(Math.hypot(dx, dy) / Math.max(reach, 1e-3), 1) * maxChroma(lch[0], lch[2]);
      }
      drawEditor();
      sendColour(lchToSrgb(...lch));
      return;
    } else if (editor.target === "bar") {
      hsv[0] = Math.min(clamp(y / geo.bar[3]), 0.9999);
    } else {
      hsv[1] = clamp((x - f[0]) / f[2]);
      hsv[2] = 1 - clamp((y - f[1]) / f[3]);
    }
    drawEditor();
    sendColour(srgbOf(hsv));
  }
  const picker = $("picker");
  // A click handler makes touch adjustment treat the picker (and the
  // ruler) as a target, so a touch near its edge isn't moved onto the
  // nearest row or button.
  picker.addEventListener("click", () => {});
  picker.addEventListener("pointerdown", (e) => {
    try { picker.setPointerCapture(e.pointerId); } catch (err) { /* a synthetic pointer */ }
    pickAt(e, true);
  });
  picker.addEventListener("pointermove", (e) => { if (editor.target) pickAt(e, false); });
  const lift = () => {
    if (!editor.target) return;
    editor.target = null;
    if (colours) showColours(colours);
  };
  picker.addEventListener("pointerup", lift);
  picker.addEventListener("pointercancel", lift);
  for (const b of document.querySelectorAll("[data-layout]")) {
    b.addEventListener("click", () => {
      editor.layout = b.dataset.layout;
      try { localStorage.setItem("symphony.picker", editor.layout); } catch (e) { /* not kept */ }
      drawEditor();
    });
  }
  // The right half of the chip goes back to the colour it had.
  $("old-chip").addEventListener("click", () => {
    if (!editor.before) return;
    editor.hsv = hsvOf(editor.before);
    editor.lch = lchOf(editor.before);
    drawEditor();
    sendColour(editor.before);
  });
  $("hex").addEventListener("change", () => {
    const m = /^#?([0-9a-f]{6})$/i.exec($("hex").value.trim());
    if (!m) return;
    const c = [0, 2, 4].map((i) => parseInt(m[1].slice(i, i + 2), 16));
    editor.hsv = hsvOf(c);
    editor.lch = lchOf(c);
    drawEditor();
    sendColour(c);
  });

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
  ruler.addEventListener("click", () => {});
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

  // ---- Tabs: a bar along the bottom, as phones have ------------------


  // ---- Draw --------------------------------------------------------------
  // The frame as a picture from Symphony, drawn on with a pen, a finger or
  // a mouse. The stroke shows at once under the pen, drawn here; its
  // samples go to Symphony in scene units, which makes the real stroke
  // with its own brush, and the next picture brings it back.
  //
  // Once a pen has drawn, fingers navigate (and a resting palm draws
  // nothing): two fingers pan and pinch, a two-finger tap undoes, three
  // redo. With no pen, one finger draws and two navigate. A mouse draws;
  // its wheel zooms.

  const stage = $("stage");
  const canvas = $("draw-canvas");
  // Cancel the page's zoom: the canvas works in the screen's own pixels.
  stage.style.zoom = String(1 / ZOOM);
  const draw = {
    state: null,
    picture: null,        // an Image of the frame
    pictureRev: -1,
    subscribed: false,
    view: null,           // { k, ox, oy }: screen = scene * k + (ox, oy)
    strokes: [],          // previews: { pts: [[x, y, p]], colour, size, eraser, doneAt, rev }
    stroke: null,         // the one being drawn
    pen: false,           // a pen has drawn here
    touches: new Map(),
    gesture: null,
    tap: null,
    queued: [],           // samples not sent yet
  };

  function stageSize() {
    const r = canvas.getBoundingClientRect();
    return { w: r.width, h: r.height, left: r.left, top: r.top };
  }

  function fit() {
    const st = draw.state;
    if (!st) return;
    const { w, h } = stageSize();
    const k = Math.min(w / st.w, h / st.h) * 0.94;
    draw.view = { k, ox: w / 2, oy: h / 2 };
    paintStage();
  }

  function toScene(clientX, clientY) {
    const { left, top } = stageSize();
    const v = draw.view;
    return [(clientX - left - v.ox) / v.k, (clientY - top - v.oy) / v.k];
  }

  function paintStage() {
    const st = draw.state;
    const dpr = window.devicePixelRatio || 1;
    const { w, h } = stageSize();
    const cw = Math.max(1, Math.round(w * dpr)), ch = Math.max(1, Math.round(h * dpr));
    if (canvas.width !== cw || canvas.height !== ch) {
      canvas.width = cw;
      canvas.height = ch;
    }
    const g = canvas.getContext("2d");
    g.setTransform(1, 0, 0, 1, 0, 0);
    g.fillStyle = "#000";
    g.fillRect(0, 0, cw, ch);
    if (!st || !draw.view) return;
    const v = draw.view;
    g.setTransform(dpr * v.k, 0, 0, dpr * v.k, dpr * v.ox, dpr * v.oy);
    // The stage: Symphony's picture, or plain paper until it comes.
    if (draw.picture) {
      g.imageSmoothingQuality = "high";
      g.drawImage(draw.picture, -st.w / 2, -st.h / 2, st.w, st.h);
    } else {
      g.fillStyle = token("--stage");
      g.fillRect(-st.w / 2, -st.h / 2, st.w, st.h);
    }
    g.lineCap = "round";
    g.lineJoin = "round";
    for (const s of draw.strokes.concat(draw.stroke ? [draw.stroke] : [])) {
      g.strokeStyle = s.eraser ? "rgba(212,213,215,0.9)" : rgba(s.colour);
      for (let i = 1; i < s.pts.length; i++) {
        const a = s.pts[i - 1], b = s.pts[i];
        g.lineWidth = Math.max(0.5 / v.k, s.size * (s.pressure ? b[2] : 1));
        g.beginPath();
        g.moveTo(a[0], a[1]);
        g.lineTo(b[0], b[1]);
        g.stroke();
      }
      if (s.pts.length === 1) {
        const p = s.pts[0];
        g.fillStyle = g.strokeStyle;
        g.beginPath();
        g.arc(p[0], p[1], s.size / 2, 0, Math.PI * 2);
        g.fill();
      }
    }
  }
  let painting = false;
  function repaint() {
    if (painting) return;
    painting = true;
    requestAnimationFrame(() => {
      painting = false;
      paintStage();
    });
  }

  function showDraw(st) {
    const first = !draw.state;
    const resized = draw.state && (draw.state.w !== st.w || draw.state.h !== st.h);
    draw.state = st;
    if (st.picture) {
      const img = new Image();
      const rev = st.picture_rev;
      img.onload = () => {
        if (rev < draw.pictureRev) return;
        draw.picture = img;
        draw.pictureRev = rev;
        // Strokes this picture already has, or that never made it (a
        // locked layer), stop standing in.
        draw.strokes = draw.strokes.filter((s) => s.rev > rev && Date.now() - s.doneAt < 4000);
        repaint();
      };
      img.src = "data:image/jpeg;base64," + st.picture.replace(/-/g, "+").replace(/_/g, "/");
    }
    for (const b of document.querySelectorAll("[data-tool]")) {
      b.classList.toggle("on", b.dataset.tool === st.tool);
    }
    $("draw-colour").style.background = rgba(st.colour);
    $("draw-undo").disabled = !st.undo;
    $("draw-undo").title = st.undo ? "Undo " + st.undo : "Nothing to undo";
    $("draw-redo").disabled = !st.redo;
    const note = $("stage-note");
    const text = $("stage-text");
    text.textContent = "";
    if (st.locked) {
      text.append(st.layer + " is locked");
    } else {
      const b = el("b", "", st.layer);
      text.append(b, " · Frame " + st.frame + (st.empty ? " · draw to start a drawing" : ""));
    }
    note.classList.toggle("warn", !!st.locked);
    if (first || resized || !draw.view) {
      if (tab === "draw") fit();
    } else {
      repaint();
    }
  }

  function sendDraw(action) {
    send({ kind: "act", panel: "draw", action });
  }
  const round = (v) => Math.round(v * 100) / 100;
  function sample(e) {
    const [x, y] = toScene(e.clientX, e.clientY);
    const pen = e.pointerType === "pen";
    // A mouse or a finger has no pressure: full, as on the desktop.
    const p = pen ? (e.pressure > 0 ? e.pressure : 0.5) : 1;
    return [round(x), round(y), round(p), pen ? e.tiltX || 0 : 0, pen ? e.tiltY || 0 : 0];
  }

  function startStroke(e, eraser) {
    const st = draw.state;
    if (!st || st.locked) return;
    const first = sample(e);
    const erasing = eraser || st.tool === "eraser";
    draw.stroke = {
      id: e.pointerId,
      touch: e.pointerType === "touch",
      start: performance.now(),
      pts: [first],
      colour: st.colour,
      size: st.size,
      pressure: e.pointerType === "pen",
      eraser: erasing,
    };
    if (st.tool === "paint" && !erasing) {
      // Paint fills where it's tapped; nothing to preview.
      draw.stroke = null;
      sendDraw({ t: "down", px: round(1 / draw.view.k), pts: [first] });
      sendDraw({ t: "up", px: round(1 / draw.view.k), pts: [] });
      return;
    }
    draw.queued = [];
    sendDraw({ t: "down", px: round(1 / draw.view.k), eraser: !!eraser, pts: [first] });
    repaint();
  }

  let flushing = false;
  function queue(points) {
    draw.queued.push.apply(draw.queued, points);
    if (flushing) return;
    flushing = true;
    requestAnimationFrame(() => {
      flushing = false;
      if (draw.stroke && draw.queued.length) {
        sendDraw({ t: "move", px: round(1 / draw.view.k), pts: draw.queued.splice(0, 400) });
      }
    });
  }

  function extendStroke(e) {
    const events = e.getCoalescedEvents ? e.getCoalescedEvents() : [];
    const points = (events.length ? events : [e]).map(sample);
    draw.stroke.pts.push.apply(draw.stroke.pts, points);
    queue(points);
    repaint();
  }

  function endStroke(e) {
    const s = draw.stroke;
    draw.stroke = null;
    const last = e ? [sample(e)] : [];
    sendDraw({ t: "up", px: round(1 / draw.view.k), pts: draw.queued.splice(0).concat(last) });
    s.doneAt = Date.now();
    s.rev = draw.state ? draw.state.rev + 1 : 0;
    draw.strokes.push(s);
    repaint();
  }

  function cancelStroke() {
    if (!draw.stroke) return;
    draw.stroke = null;
    draw.queued = [];
    sendDraw({ t: "cancel" });
    repaint();
  }

  function startGesture() {
    const pts = Array.from(draw.touches.values());
    if (pts.length < 2) return;
    const [a, b] = pts;
    draw.gesture = {
      dist: Math.hypot(a.x - b.x, a.y - b.y) || 1,
      mid: { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 },
      view: Object.assign({}, draw.view),
    };
  }

  function moveGesture() {
    const g = draw.gesture;
    const pts = Array.from(draw.touches.values());
    if (!g || pts.length < 2) return;
    const [a, b] = pts;
    const dist = Math.hypot(a.x - b.x, a.y - b.y) || 1;
    const mid = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
    const { left, top } = stageSize();
    const k = Math.min(64, Math.max(0.02, g.view.k * dist / g.dist));
    // The scene point under the fingers' middle stays under it.
    const sx = (g.mid.x - left - g.view.ox) / g.view.k;
    const sy = (g.mid.y - top - g.view.oy) / g.view.k;
    draw.view = { k, ox: mid.x - left - sx * k, oy: mid.y - top - sy * k };
    if (draw.tap && (Math.abs(dist - g.dist) > 10 || Math.hypot(mid.x - g.mid.x, mid.y - g.mid.y) > 10)) {
      draw.tap.moved = true;
    }
    repaint();
  }

  const fingersDraw = () => !draw.pen;

  canvas.addEventListener("pointerdown", (e) => {
    if (!draw.view) return;
    e.preventDefault();
    try { canvas.setPointerCapture(e.pointerId); } catch (err) { /* already gone */ }
    if (e.pointerType === "pen") {
      draw.pen = true;
      if (!draw.stroke) startStroke(e, e.button === 5 || (e.buttons & 32) !== 0);
      return;
    }
    if (e.pointerType === "mouse") {
      if (e.button === 0 && !draw.stroke) startStroke(e, false);
      else if (e.button === 1) draw.drag = { x: e.clientX, y: e.clientY, view: Object.assign({}, draw.view) };
      return;
    }
    draw.touches.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (draw.touches.size === 1) {
      draw.tap = { count: 1, at: performance.now(), moved: false };
      if (fingersDraw() && !draw.stroke) startStroke(e, false);
    } else {
      // A second finger: it was a gesture, not a stroke, if the stroke
      // has only just begun.
      if (draw.stroke && draw.stroke.touch) {
        if (performance.now() - draw.stroke.start < 300) cancelStroke();
        else return;
      }
      if (draw.tap) draw.tap.count = Math.max(draw.tap.count, draw.touches.size);
      startGesture();
    }
  });

  canvas.addEventListener("pointermove", (e) => {
    if (draw.stroke && draw.stroke.id === e.pointerId) {
      extendStroke(e);
      return;
    }
    if (draw.drag && e.pointerType === "mouse") {
      const d = draw.drag;
      draw.view = Object.assign({}, d.view, { ox: d.view.ox + e.clientX - d.x, oy: d.view.oy + e.clientY - d.y });
      repaint();
      return;
    }
    if (draw.touches.has(e.pointerId)) {
      draw.touches.set(e.pointerId, { x: e.clientX, y: e.clientY });
      moveGesture();
    }
  });

  function lifted(e) {
    if (draw.stroke && draw.stroke.id === e.pointerId) {
      if (e.type === "pointercancel") cancelStroke();
      else endStroke(e);
    }
    if (e.pointerType === "mouse") draw.drag = null;
    if (!draw.touches.delete(e.pointerId)) return;
    if (draw.touches.size < 2) draw.gesture = null;
    if (draw.touches.size === 0 && draw.tap) {
      const t = draw.tap;
      draw.tap = null;
      // A quick tap with two or three fingers: undo or redo.
      if (!t.moved && t.count >= 2 && performance.now() - t.at < 300 && e.type !== "pointercancel") {
        sendDraw({ t: t.count === 2 ? "undo" : "redo" });
      }
    }
  }
  canvas.addEventListener("pointerup", lifted);
  canvas.addEventListener("pointercancel", lifted);

  canvas.addEventListener("wheel", (e) => {
    e.preventDefault();
    if (!draw.view) return;
    const { left, top } = stageSize();
    const v = draw.view;
    const k = Math.min(64, Math.max(0.02, v.k * Math.exp(-e.deltaY * 0.002)));
    const sx = (e.clientX - left - v.ox) / v.k, sy = (e.clientY - top - v.oy) / v.k;
    draw.view = { k, ox: e.clientX - left - sx * k, oy: e.clientY - top - sy * k };
    repaint();
  }, { passive: false });

  for (const b of document.querySelectorAll("[data-tool]")) {
    b.addEventListener("click", () => sendDraw({ t: "tool", tool: b.dataset.tool }));
  }
  $("draw-undo").addEventListener("click", () => sendDraw({ t: "undo" }));
  $("draw-redo").addEventListener("click", () => sendDraw({ t: "redo" }));
  $("draw-previous").addEventListener("click", () => sendDraw({ t: "previous" }));
  $("draw-next").addEventListener("click", () => sendDraw({ t: "next" }));
  $("draw-fit").addEventListener("click", fit);
  $("draw-colour").addEventListener("click", () => showTab("colours"));

  function enterDraw(on) {
    stage.classList.toggle("hidden", !on);
    $("draw-bar").classList.toggle("hidden", !on);
    document.body.classList.toggle("drawing", on);
    if (!on) return;
    if (!draw.subscribed) {
      draw.subscribed = true;
      send({ kind: "subscribe", panel: "draw" });
    }
    if (draw.state) fit();
  }

  const TABS = ["draw", "brushes", "colours", "play", "search"];
  const TITLES = { draw: "Draw", brushes: "Brushes", colours: "Colours", play: "Playback", search: "Search" };
  let tab = "brushes";
  try { tab = localStorage.getItem("symphony.tab") || tab; } catch (e) { /* default */ }
  if (!TABS.includes(tab)) tab = "brushes";
  function showTab(name) {
    tab = name;
    try { localStorage.setItem("symphony.tab", name); } catch (e) { /* not kept */ }
    for (const t of TABS) $("tab-" + t).classList.toggle("hidden", t !== name);
    for (const b of document.querySelectorAll("[data-tab]")) {
      b.classList.toggle("on", b.dataset.tab === name);
      if (b.dataset.tab === name) b.setAttribute("aria-current", "page");
      else b.removeAttribute("aria-current");
    }
    $("view-title").textContent = TITLES[name];
    enterDraw(name === "draw");
    if (name === "brushes") drawBrushes();
    if (name === "colours" && editor.open) drawEditor();
    if (name === "play") drawRuler(shownFrame);
    if (name === "search") send({ kind: "search", query: $("query").value });
  }
  // Each panel keeps where it was scrolled, as tabs do in phone apps;
  // tapping the open one goes back to its top.
  const scrolled = {};
  for (const b of document.querySelectorAll("[data-tab]")) {
    b.addEventListener("click", () => {
      const name = b.dataset.tab;
      if (name === tab) {
        window.scrollTo({ top: 0, behavior: "smooth" });
        return;
      }
      scrolled[tab] = window.scrollY;
      showTab(name);
      window.scrollTo(0, scrolled[name] || 0);
    });
  }
  window.addEventListener("resize", () => {
    if (tab === "draw") fit();
    if (tab === "brushes") drawBrushes();
    if (tab === "play") drawRuler(shownFrame);
  });
  // The interface fonts arrive after the first layout: measure again.
  if (document.fonts) {
    document.fonts.ready.then(() => {
      if (tab === "play") drawRuler(shownFrame);
    });
  }

  // ---- Feel like an app ------------------------------------------------

  // No long-press menus (copy, save image) on the panels.
  document.addEventListener("contextmenu", (e) => {
    if (!e.target.closest("input")) e.preventDefault();
  });
  // A light tick when a choice is made, where the phone allows it
  // (Android; Safari has no vibration).
  document.addEventListener("click", (e) => {
    const touched = !navigator.userActivation || navigator.userActivation.hasBeenActive;
    if (touched && navigator.vibrate && e.target.closest(".bar-item, .preset, .swatch, .hit, .choice")) {
      try { navigator.vibrate(8); } catch (err) { /* not allowed */ }
    }
  });

  // ---- Add to Home Screen ----------------------------------------------

  const ios = /iPhone|iPad|iPod/.test(navigator.userAgent) ||
    (/Macintosh/.test(navigator.userAgent) && navigator.maxTouchPoints > 1);
  const android = /Android/.test(navigator.userAgent);
  function offerHome(show) {
    $("home-offer").classList.toggle("hidden", !show || standalone || !(ios || android) ||
      !$("home-card").classList.contains("hidden"));
  }
  function homeSteps() {
    const list = $("home-steps");
    list.replaceChildren();
    const steps = ios
      ? ["Tap Share in Safari. If you don't see it, tap the three dots first.",
         "Tap Add to Home Screen, keep Open as Web App on, then tap Add."]
      : ["Open the browser's menu (the three dots).", "Tap Add to Home screen, then Add."];
    for (const text of steps) list.append(el("li", null, text));
  }
  // The icon saves this page's address, so for a moment the address holds
  // this device's pairing: never the one-time code, and only on request.
  function homeAddress(on) {
    if (on && saved) {
      history.replaceState(null, "", location.pathname + "#d=" + encodeURIComponent(saved.id) + "&k=" + toUrl(saved.key));
    } else if (/[#&]k=/.test(location.hash)) {
      history.replaceState(null, "", location.pathname);
    }
  }
  let homeTimer = null;
  function closeHome() {
    clearTimeout(homeTimer);
    homeAddress(false);
    $("home-card").classList.add("hidden");
    offerHome(welcomed);
  }
  $("home-add").addEventListener("click", () => {
    homeSteps();
    homeAddress(true);
    $("home-card").classList.remove("hidden");
    offerHome(false);
    $("home-card").scrollIntoView({ behavior: "smooth", block: "end" });
    // Don't leave the pairing in the address bar for long.
    homeTimer = setTimeout(closeHome, 5 * 60 * 1000);
  });
  $("home-done").addEventListener("click", closeHome);

  function hidePanels() {
    for (const id of ["size", "views", "tabbar"]) $(id).classList.add("hidden");
    enterDraw(false);
    document.body.classList.remove("with-bar");
    document.documentElement.classList.remove("with-bar");
    offerHome(false);
  }

  // ---- Scan a pairing code ---------------------------------------------
  // A live camera needs HTTPS, which a page on a home network can't have,
  // so the phone takes one photo and the page reads the code from it, on
  // the phone. jsQR loads only now: most visits never need it.

  let jsqr = null;
  function loadJsQR() {
    if (window.jsQR) return Promise.resolve(window.jsQR);
    if (!jsqr) {
      jsqr = new Promise((ok, fail) => {
        const script = document.createElement("script");
        script.src = "/jsqr.js";
        script.onload = () => (window.jsQR ? ok(window.jsQR) : fail(new Error("jsQR")));
        script.onerror = () => { jsqr = null; fail(new Error("jsQR")); };
        document.head.append(script);
      });
    }
    return jsqr;
  }
  // Phone photos are big: look small first (fast), then larger.
  async function readCode(file) {
    const [decode, bitmap] = await Promise.all([loadJsQR(), createImageBitmap(file)]);
    try {
      for (const side of [1024, 2048]) {
        const k = Math.min(1, side / Math.max(bitmap.width, bitmap.height));
        const w = Math.max(1, Math.round(bitmap.width * k));
        const h = Math.max(1, Math.round(bitmap.height * k));
        const canvas = document.createElement("canvas");
        canvas.width = w;
        canvas.height = h;
        const g = canvas.getContext("2d", { willReadFrequently: true });
        g.drawImage(bitmap, 0, 0, w, h);
        const found = decode(g.getImageData(0, 0, w, h).data, w, h);
        if (found) return found.data;
        if (k === 1) break;
      }
      return null;
    } finally {
      if (bitmap.close) bitmap.close();
    }
  }
  // Pair with a scanned link. A code for another address (Symphony's
  // computer moved) opens that address instead.
  function pairFrom(text) {
    let url, code, key;
    try {
      url = new URL(text);
      const f = new URLSearchParams(url.hash.slice(1));
      code = f.get("p");
      key = f.get("k") && fromUrl(f.get("k"));
    } catch (e) {
      return false;
    }
    if (url.protocol !== "http:" || !code || !key || key.length !== 32) return false;
    if (url.host !== location.host) {
      location.replace(url.href);
      return true;
    }
    pairing = { code, key };
    typed = null;
    restart();
    return true;
  }
  $("scan").addEventListener("click", () => $("scan-input").click());
  $("scan-input").addEventListener("change", async () => {
    const file = $("scan-input").files[0];
    $("scan-input").value = "";
    if (!file) return;
    help("Reading the code…");
    let text = null;
    try {
      text = await readCode(file);
    } catch (e) {
      text = null;
    }
    if (!text) {
      help("Couldn't find a code in that photo. Hold the phone so the code fills most of the picture, and try again.", true);
    } else if (!pairFrom(text)) {
      help("That isn't a Symphony pairing code. Scan the one in Preferences → Devices.", true);
    }
  });

  // ---- Connection ------------------------------------------------------

  // The QR code opens the computer's network address, which can change
  // from one day to the next, and a page's pairing is kept per address.
  // Symphony also answers at the computer's name (name.local), which
  // stays: if this phone can reach it, move there with the pairing, so
  // the page, a bookmark or a Home Screen icon reconnects by itself from
  // now on. A Home Screen app stays put (iOS would open the move in
  // Safari).
  function moveHome(home) {
    if (!home || !saved || standalone || location.origin.toLowerCase() === home.toLowerCase()) return;
    const stop = new AbortController();
    const late = setTimeout(() => stop.abort(), 2500);
    fetch(home + "/icon.png", { mode: "no-cors", cache: "no-store", signal: stop.signal })
      .then(() => {
        clearTimeout(late);
        location.replace(home + "/#d=" + encodeURIComponent(saved.id) + "&k=" + toUrl(saved.key) + "&m=1");
      })
      .catch(() => clearTimeout(late));
  }

  let retry = null;

  const PAIR_HELP = "In Symphony, open Preferences → Devices (or search “Connect device”) and type its 6-digit code here.";

  // The key from Symphony's answer to a typed pairing, as seal.rs agree
  // makes it: SHA-512 of a label, the shared secret and both public keys.
  function agree(theirs) {
    const shared = nacl.scalarMult(typed.pair.secretKey, theirs);
    const label = utf8.encode("symphony pairing");
    const all = new Uint8Array(label.length + 96);
    all.set(label);
    all.set(shared, label.length);
    all.set(typed.pair.publicKey, label.length + 32);
    all.set(theirs, label.length + 64);
    return nacl.hash(all).slice(0, 32);
  }

  function restart() {
    clearTimeout(retry);
    if (ws) {
      ws.onclose = null;
      ws.close();
      ws = null;
    }
    connect();
  }

  function pairByCode(text) {
    const code = text.replace(/\D/g, "");
    if (code.length !== 6) {
      help("The code has 6 digits. " + PAIR_HELP, true);
      return;
    }
    $("pair-code").blur();
    pairing = null;
    typed = { code, pair: nacl.box.keyPair(), key: null };
    restart();
  }
  $("pair-form").addEventListener("submit", (e) => {
    e.preventDefault();
    pairByCode($("pair-code").value);
  });
  // The sixth digit pairs: nothing else to tap.
  $("pair-code").addEventListener("input", () => {
    const digits = $("pair-code").value.replace(/\D/g, "");
    if (digits.length === 6) pairByCode(digits);
  });

  function connect() {
    if (!key() && !typed) {
      status("Not paired", "off");
      help(PAIR_HELP, true);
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
      // A typed code: first agree on a key (Symphony answers with its half).
      if (typed) ws.send(JSON.stringify({ x: toB64(typed.pair.publicKey) }));
      else if (pairing) send(hello, { p: pairing.code });
      else send(hello, { d: saved.id });
    };
    ws.onmessage = (e) => {
      if (typed && !typed.key) {
        let theirs = null;
        try {
          theirs = fromB64(JSON.parse(e.data).x);
        } catch (err) { /* not an answer */ }
        if (!theirs || theirs.length !== 32) return;
        typed.key = agree(theirs);
        send({ kind: "hello", name: deviceName(), code: typed.code });
        return;
      }
      const m = open(e.data);
      if (!m) return;
      if (m.kind === "welcome") {
        welcomed = true;
        const paired = typed || pairing;
        if (paired) {
          saved = { id: m.device, key: paired.key };
          try {
            localStorage.setItem(STORE, JSON.stringify({ id: saved.id, key: toB64(saved.key) }));
          } catch (err) { /* stays paired until the page closes */ }
          pairing = null;
          typed = null;
          $("pair-code").value = "";
        }
        // Symphony was updated while this page stayed open: load the new
        // one (once, in case something serves the old page again).
        if (m.page && PAGE && m.page !== PAGE) {
          let tried = null;
          try { tried = sessionStorage.getItem("symphony.page"); } catch (err) { /* reload anyway */ }
          if (tried !== m.page) {
            try { sessionStorage.setItem("symphony.page", m.page); } catch (err) { /* once is likely */ }
            ws.onclose = null;
            ws.close();
            location.reload();
            return;
          }
        }
        status("Connected", "on");
        help("");
        moveHome(m.home);
        for (const panel of ["tool-size", "brushes", "colours", "playback"]) {
          send({ kind: "subscribe", panel });
        }
        // A new connection: Draw subscribes again when it shows.
        draw.subscribed = false;
        $("views").classList.remove("hidden");
        $("tabbar").classList.remove("hidden");
        document.body.classList.add("with-bar");
        document.documentElement.classList.add("with-bar");
        showTab(tab);
        offerHome(true);
      } else if (m.kind === "snapshot") {
        if (m.panel === "tool-size") showSize(m.state);
        else if (m.panel === "brushes") showBrushes(m.state);
        else if (m.panel === "colours") showColours(m.state);
        else if (m.panel === "playback") showPlay(m.state);
        else if (m.panel === "draw") showDraw(m.state);
      } else if (m.kind === "results") {
        showResults(m);
      }
    };
    ws.onclose = () => {
      ws = null;
      if (typed) {
        typed = null;
        hidePanels();
        status("Pairing failed", "off");
        help("That code didn't work. Check the 6 digits in Symphony's Preferences → Devices (each code works once, for 5 minutes) and try again.", true);
        $("pair-code").value = "";
        return;
      }
      if (pairing) {
        // The code was refused (used, old or wrong).
        pairing = null;
        hidePanels();
        status("Pairing failed", "off");
        help("That code has expired or was already used. " + PAIR_HELP, true);
        return;
      }
      if (opened && !welcomed) {
        // Symphony answered but refused this phone: it was forgotten.
        saved = null;
        try { localStorage.removeItem(STORE); } catch (err) { /* nothing kept */ }
        hidePanels();
        status("Not paired", "off");
        help("Symphony doesn't know this device anymore. " + PAIR_HELP, true);
        return;
      }
      status("Reconnecting…", "off");
      help("Symphony isn't answering. This page reconnects by itself once Symphony is open, on the same Wi-Fi.");
      retry = setTimeout(connect, 2000);
    };
  }
  connect();

  // Back from the background: phones pause the page and often leave its
  // socket dead without closing it. After more than a moment away,
  // connect afresh at once rather than wait to notice.
  let hiddenAt = 0;
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) {
      hiddenAt = Date.now();
      return;
    }
    if (!key() || Date.now() - hiddenAt < 3000) return;
    clearTimeout(retry);
    if (ws) {
      ws.onclose = null;
      ws.close();
      ws = null;
    }
    connect();
  });
})();
