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

  function show(s) {
    state = s;
    $("size").classList.remove("hidden");
    $("tool").textContent = s.tool + " size";
    $("size-value").textContent = s.size.toFixed(1);
    $("size-slider").disabled = !s.enabled;
    $("size-note").textContent = s.enabled ? "" : "Pick a Brush, Pencil, Line or Eraser in Symphony.";
    if (!dragging) $("size-slider").value = toSlider(s.size, s);
  }

  // At most one size message per frame of the phone's screen.
  let pending = null;
  function sendSize() {
    if (pending === null) return;
    send({ kind: "set", prop: "tool.size", value: pending });
    pending = null;
  }
  const slider = $("size-slider");
  slider.addEventListener("input", () => {
    if (!state) return;
    const v = fromSlider(Number(slider.value), state);
    $("size-value").textContent = v.toFixed(1);
    if (pending === null) requestAnimationFrame(sendSize);
    pending = v;
  });
  slider.addEventListener("pointerdown", () => (dragging = true));
  window.addEventListener("pointerup", () => (dragging = false));
  window.addEventListener("pointercancel", () => (dragging = false));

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
        send({ kind: "subscribe", panel: "tool-size" });
      } else if (m.kind === "snapshot" && m.panel === "tool-size") {
        show(m.state);
      }
    };
    ws.onclose = () => {
      ws = null;
      if (pairing) {
        // The code was refused (used, old or wrong).
        pairing = null;
        status("Pairing failed", "off");
        $("help").textContent = "That code has expired or was already used. Show a new code in Symphony and scan it again.";
        return;
      }
      if (opened && !welcomed) {
        // Symphony answered but refused this phone: it was forgotten.
        saved = null;
        try { localStorage.removeItem(STORE); } catch (err) { /* nothing kept */ }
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
