# Remote Workspace: plan

Phones, tablets and other computers as extra panels for Symphony, through
a web browser on the local network: no app, no account, no cloud. This
plan comes from Tristan's brief (2026-11-28) and an audit of the code at
0e30d15.

## In short

- **Reuse, don't rebuild.** Search (`search_entries` → `search::rank` →
  `run_command`) is already a command registry. A phone search box can
  call it as it is, and every command is reachable from the phone on day
  one. Panels send the same commands and session changes the desktop
  makes.
- **Small server, no async runtime.** Symphony has no tokio today.
  Threads with `tiny_http` (pages) and `tungstenite` (WebSocket) are
  enough for a handful of devices and keep the build light. Axum would
  bring in tokio and hyper to serve a few phones.
- **The UI thread stays in charge.** Network threads never touch the
  scene. Commands arrive on a channel and the UI thread applies them at
  the start of a frame, like file loads do now. State goes out only when
  it changed and only while a device is connected. With the feature off,
  nothing runs: no thread, no socket, one `Option` check per frame.
- **Encrypted from the QR code.** There's no practical HTTPS on a home
  network without a domain or certificate warnings. Instead, the QR code
  carries a secret key in the URL's `#` part, which browsers never send
  over the network. Every message after the page loads is sealed with it
  (NaCl secretbox). Limits are in *Security* below.
- **Draw on a tablet.** An iPad with Apple Pencil or a Galaxy Tab with
  S Pen becomes a drawing surface: the Drawing view on the tablet, with
  pressure and tilt, going through Symphony's own stroke pipeline. See
  *Tablet drawing*.
- **First milestone:** "Connect device" in search → QR code → the phone
  shows a brush-size slider that stays in sync both ways. Tested on
  Tristan's iPhone and an Android phone before anything else is built.

## What the audit found

| Need | What exists | Use |
|---|---|---|
| Command registry | `search::Entry { title, keywords, context, command, key }`, built by `SymphonyApp::search_entries()`; `search::rank(entries, query, here, uses)`; `SymphonyApp::run_command(ctx, Command)` | Remote search ranks on the desktop and returns titles and keys. The phone runs an entry by its stable `key`, which is looked up again on the desktop and never sent as a `Command`. |
| Panels | `workspace::View` (13 views) in `egui_dock` layouts, kept per workspace | Move/Mirror means removing or keeping a `View` tab; the dock remembers where it was. |
| Brushes | `Session.brush / pencil / eraser: BrushSettings` (`min_width`, `max_width`, `smoothing`, …), presets through `Command::UsePreset { pencil, name }` | The Brushes panel reads `BrushSettings` and the preset list, and selects with `UsePreset`. |
| Colours | `doc.palette.swatches`, `Session.swatch`, `views/colour_picker.rs` | The Colours panel lists swatches and selects one. Colour edits go through the same palette edits (undoable). |
| Playback | `Session.frame`, `playing`, `play_range`, `loop_playback` | Playback panel. |
| Undo | `History::apply_merged(scene, name, key, edit)` merges a gesture into one step; `end_gesture()` seals it | Remote slider drags carry a gesture key and an end. A missed end seals itself after 0.5 s. |
| Background work | `std::thread::spawn` + `mpsc` + `ctx.request_repaint()` (recovery scan, updates, import) | The same pattern for the server. |
| Settings | eframe storage (Preferences) | Trusted devices and their layouts. |
| Rules | E6.1 (UI thread only paints, nothing rebuilt per frame), E13.7 (no telemetry), AI policy | The server only listens; it never calls out. Voice goes through the phone keyboard's own dictation, so Symphony never handles audio. |

## How it works

```
Phone browser ──HTTP──▶ tiny_http thread ──▶ the bundled page (one HTML file, include_str!)
Phone browser ◀─WebSocket─▶ one thread per device (max 8)
                     │ sealed messages, checked, numbered
                     ▼
               mpsc::Sender<RemoteIn> ──▶ UI thread, start of frame: apply (≤ 64 per frame)
               UI thread, end of frame: if a device subscribes and the state changed
                     └──▶ RemoteOut (only the changed panel's state) ──▶ device threads
```

- **Messages** are JSON inside a secretbox: `{seq, kind, …}`.
  - The phone sends `hello`, `subscribe(panel)`, `set(prop, value, gesture?)`, `end(gesture)`, `run(entry key)`, `search(query)` and `pick(panel action)`.
  - The desktop sends `snapshot(panel, state)`, `patch(panel, changes)`, `results(query, hits)`, `notice` and `scene(key)`.
- **Duplicates:** each device's `seq` only goes up; the desktop drops anything at or below the last one it saw. After a dropped connection the phone discards everything it hadn't sent and asks for fresh snapshots. Nothing destructive is ever replayed.
- **Project switching:** messages carry the scene `key`. A change makes the phone reload its panels, and commands addressed to the old scene are dropped.
- **Panel registry** (`remote/panels.rs`): each panel has a stable id, a title, an icon name, and three functions:
  - `state(&Session) -> json`, for the subscription;
  - `fingerprint(&Session) -> u64`, a cheap test for "did it change";
  - `apply(&mut Session, action)`.

  Simple property panels describe their controls as data (slider, toggle, choice) and the phone draws them generically. Complex panels (node editor, timeline) get their own phone code later. None of this touches the desktop panels.

## Pairing and devices

1. Search "Connect device", or open Preferences > Devices. Symphony starts the server on the computer's local address and a fixed port (kept between runs, so trusted devices find it again).
2. The window shows a QR code for `http://192.168.1.20:7313/#p=<one-time code>&k=<key>`, plus the same link to type or copy. The code is good for 2 minutes and one device.
3. The phone camera opens it. The page pairs and stores its own device secret on the phone, then asks which panels to show.
4. The desktop lists the device ("iPhone", which can be renamed), its status and its panels, with **Forget** (which revokes it) and **Stop server**.

Reconnecting: a trusted device's page reconnects by itself while the server runs. Browsers keep a page's storage per address, though. If the computer's local address changes (a new router, another network), the phone has a different address and has to scan again. Symphony says so in the devices window instead of failing silently. A `.local` name would avoid this, but Android support for those names is uneven, so it's a later improvement.

The server starts only when you ask for it. "Let trusted devices reconnect when Symphony opens" is a setting, off by default.

## Security

- **Explicit start.** The server binds only to the local network address, never `0.0.0.0` on all interfaces, and never sets up port forwarding.
- **Pairing codes** are 128-bit random, single use, and expire after 2 minutes. More than 10 bad attempts a minute close pairing until a new code is shown. (Typed six-digit codes came later, with a key agreed over X25519: see "Pairing by typed code" below.)
- **Device secrets** are random and stored hashed on the desktop. Forgetting a device closes its socket at once.
- **WebSocket checks:** the `Origin` must be the page Symphony served, and the first message must be a valid sealed `hello`, or the socket closes. Limits:
  - 8 sockets;
  - 64 KB per message;
  - 200 messages a second per device, with slider moves merged first.
- **Every command is checked on the desktop.** Values are clamped, ids must exist, and only search entries and panel actions can run. There's no file access, no shell and no add-ons from a phone.
- **Destructive or unclear commands** ask for confirmation on the phone. Search entries get a `confirm` flag (delete, clear, revert…).
- **What the encryption covers.** Every message after load is secret and tamper-proof against anyone who never saw the QR code. What it doesn't cover: the page itself (HTML and JavaScript) loads over plain HTTP. Someone already on your network and actively attacking at the moment you open it could swap the page. Proper HTTPS on a home network means either a certificate warning on every phone or a public domain, which needs the internet. Symphony will say this in one line in the devices window. A "local certificate" option for advanced users can come later.
- **Why not encrypt with the browser's own tools:** `crypto.subtle` only exists on HTTPS pages. The page therefore bundles TweetNaCl-js (public domain, about 7 KB), and the desktop uses the matching Rust crate (`crypto_secretbox`).

## Voice

Search on the phone is an ordinary text field. The phone keyboard's microphone button (iOS and Android dictation) types into it, and the words go to Symphony's normal search. There's no separate command language, and no microphone permission, which a plain HTTP page couldn't get anyway.

The phone's own operating system does the speech recognition. Symphony never receives audio, so this stays inside the AI policy; the devices window says so. Values in a request ("opacity to forty percent") are a search feature to add later, and they'll work the same from the desktop.

## Tablet drawing

Tristan's addition: the Drawing view works on tablets with Apple Pencil
and Samsung S Pen, so people can draw in Symphony on their tablet.

- **Pen input.** Browsers report pens through Pointer Events: `pointerType`
  is `"pen"`, with `pressure`, `tiltX` and `tiltY`, and the extra
  in-between samples (`getCoalescedEvents`) where the browser offers them.
  The page turns each sample into the fields of `symphony_pen::PenSample`
  (position, pressure, tilt, phase, time).
  - On the desktop they go through the same stroke pipeline as a Wacom or
    Veikk: pressure curve, smoothing, stabilization, the active brush.
    The tablet is then simply one more pen backend, so the "one sample
    format for every tablet" design in `symphony-pen` already covers it.
  - Which browsers report which fields is to be checked on real devices
    and recorded in `docs/TABLETS.md`, not assumed.
- **Pen draws, fingers navigate.** Pen strokes draw. One finger does
  nothing by default, which avoids marks from a resting palm. Two fingers
  pan, pinch zooms and twist rotates the view. Two-finger tap undoes and
  three-finger tap redoes, as in tablet drawing apps (both can be changed).
  The page turns off the browser's own scrolling, zoom, text selection and
  long-press menus on the canvas.
- **No waiting for the network.** The tablet draws the stroke under the
  pen tip itself, at once, as a plain preview. Samples go to the desktop
  in small batches, about every 16 ms. When the desktop finishes the
  stroke with the real brush, the finished stroke replaces the preview.
  Wi-Fi delay then never shows under the pen.
- **What the tablet shows.** No video. The tablet receives the current
  drawing's strokes as data (vector lines and fills, with the light table
  and onion skins when on) and draws them itself. After that it gets only
  the strokes that changed. Bitmap layers come as image tiles, only for
  what is on screen.
  - The tablet's look is a close preview: textured brushes are simplified
    at first.
  - Building Symphony's own renderer for the browser (WebAssembly) would
    make it exact; that's a later option, chosen once the simple version
    has been tried.
- **Tools on the tablet.** A compact toolbar: brush, pencil, eraser, the
  colour, size, undo/redo and frame stepping. Everything else goes
  through search. The tablet can show the Drawing panel next to Brushes
  and Colours, or on its own, full screen.
- **Speed checks:**
  - pen-to-ink delay on the tablet;
  - samples per second that reach the desktop;
  - the desktop's frame time while a tablet draws (`scripts/perf.sh`).
- **Tests:**
  - samples become correct `PenSample`s (pressure, tilt, phase);
  - a stroke drawn from a simulated tablet equals the same stroke drawn
    locally;
  - a dropped connection mid-stroke never leaves a half-stroke or a stuck
    pen;
  - undo/redo from the tablet;
  - then Tristan on an iPad with Apple Pencil and a Samsung tablet with
    S Pen.

## Milestones

1. **Connection prototype.**
   - `remote/` module: server, pairing, sealing, devices.
   - "Connect device" in search; Preferences > Devices with the QR code and the device list.
   - The bundled page, with one synced brush-size slider.
   - Tests:
     - pairing and expiry;
     - a wrong code, a wrong origin or a bad seal is rejected;
     - forgetting a device;
     - duplicate `seq`;
     - two devices;
     - server shutdown frees the port and its threads.
   - **Then Tristan tries it on iPhone Safari and Android Chrome, and with the Wi-Fi offline, before Milestone 2.**
2. **Useful.** Brushes (presets with small previews, made on a worker and cached by preset), Colours (palette, picker, current colour), Search (with confirmation), Playback (play, step, scrub, range). Reconnection and resync, undo grouping for slider drags, timings in `scripts/perf.sh` with two devices connected.
3. **Flexible.** Panels assigned per device, Mirror / Move from a panel's menu and from search, a "bring back" notice when a device leaves, layouts remembered per device, tablet layouts, tool properties that follow the active tool.
4. **Tablet drawing.** The Drawing view on tablets with Apple Pencil and S Pen, as above. It comes after Milestone 2 because it needs the connection, sync and undo work done there.
5. **Later.** Push-to-talk, custom control surfaces (dials, XY pads, macros bound to commands and properties, changing with context: brush size while drawing, chart curvature in Smart Charts), node editor, Xsheet, Smart Chart controls, layers.

## New dependencies (Milestone 1)

All are small, pure Rust and GPL-compatible:

- `tungstenite` (MIT/Apache)
- `qrcode` (MIT/Apache; drawn as an egui texture)
- `crypto_secretbox` (MIT/Apache)
- TweetNaCl-js 1.0.3 (public domain), bundled in the page.
- Later: jsQR 1.4.0 (Apache-2.0), bundled and loaded only when the page
  scans a code from a photo.
- Later: `x25519-dalek` (BSD-3-Clause), for pairing by typed code.

## Milestone 1 as built (2026-11-29)

`crates/symphony-app/src/remote/`. Two changes from the plan above:

- **No `tiny_http`.** Its WebSocket upgrade hands back a boxed stream with
  no way to set a read timeout, so a device's thread couldn't both wait
  for messages and send updates. Pages are served from `std::net` (the
  request is read with `peek`, so `tungstenite` can do the WebSocket
  handshake itself), and each device thread reads with a 20 ms timeout.
- **Device keys are stored, not hashed.** Messages are sealed with a
  symmetric key, so the desktop needs the key itself; it lives in
  Symphony's own settings, as it does in the phone's page storage.

Network threads wake the interface with a repaint when a message
arrives, so nothing polls while devices are idle. The tool-size panel
goes through `Session::scale_tool_size`, the same path as holding R.
Tests run a real server on localhost against a Rust client speaking the
page's protocol, and the real `app.js` and `nacl.min.js` were run in Node
against it (pairing, both directions, stored device).
`scripts/remote-browser.sh` repeats that in real headless Chrome at iPhone
size against the real app window, over this computer's network address:
pair, move the slider, reload and reconnect as the saved device, with
screenshots. Still worth doing on real phones (iPhone Safari, Android
Chrome) as Milestone 2 lands.

`getrandom` is already in the tree. The local address comes from the standard library (the address of a UDP socket "connected" to a private test address; nothing is sent).

## Milestone 2 as built (2026-11-29)

`remote/panels.rs` is the panel registry: each panel's state is plain
JSON, made at most once a frame and only while a device listens, and
sent only when its fingerprint changes. Actions are checked there:

- **Brushes** sends each preset's numbers (sizes, stencil, tips), and the
  page draws the same sample stroke as Tool Properties on a canvas. So
  there are no preview images to render, cache or send, and no worker.
- **Colours** edits go through `Session::set_swatch`, which merges a
  drag into one undo step per swatch. Picking a colour is the search
  command `SelectSwatch`.
- **Playback** buttons and presets come back to the app as the same
  `search::Command`s the menu and search run (`Request::Command`), so a
  phone can't do anything the desktop couldn't.
- **Search** runs the desktop's ranking (phrases, then `search::rank`).
  It leaves out what needs the computer itself (file dialogs, the
  manual, the updater) and marks results that are hard to take back
  (`panels::needs_confirm`). The desktop refuses those without
  `confirmed`, whatever the page does.

`scripts/remote-browser.sh` checks all of it in headless Chrome at iPhone
size against the real app (16 checks, with screenshots). Doing that found
a desktop bug: Tool Properties' sliders rounded untouched values to their
step, so a preset read as "Changed from" as soon as it was shown.

Not done from the Milestone 2 list: timings in `scripts/perf.sh` with two
devices connected, and the scene key on messages (a phone's commands
already act on whatever scene is open, and every panel resends when it
changes).

### The page looks like the app

The page uses the app's tokens and metrics (theme.rs), in points, scaled
up evenly with CSS `zoom` for a phone. It loads the app's own fonts (Inter
and JetBrains Mono, served from `symphony-ui`). Its icons come from
`symphony_ui::icons::svg`, which records the shapes `icons::paint` draws
through a headless egui pass and writes them as SVG, inlined into the page
once. The brush samples, the Timeline ruler and the amber frame tag are
the app's drawing code ported line for line, and so is the colour editor
(Wheel, Square and Value, with egui's linear-light HSV so both pick the
same colours). The differences: textured brushes' samples are drawn
solid, and the phone has no Perceptual layout yet.

### Tab bar and Home Screen (2026-12-11)

A first try on a real phone showed the panel tabs read as a heading: the
app's view-tab style is too quiet on a phone. They're now a phone-style
bar fixed along the bottom, an icon over each name (Paint for Colours,
and a new `Icon::Search`), and the card shows the chosen panel's name.

**Add to Home Screen** works over plain HTTP, with no service worker or
manifest: iOS 26 opens every site added to the Home Screen as a web app
by default (WebKit, WWDC25), and an Android shortcut opens in the browser
with the browser's storage. The catch is iOS: a Home Screen app has its
own storage, not Safari's (WebKit bug 181849), so the pairing saved in
Safari isn't there. The page therefore puts this device's id and key in
the address's fragment (`#d=…&k=…`, never sent over the network) only
while its Add to Home Screen steps show, for at most five minutes; the
icon saves that address, and opened as a web app the page reads it and
tidies the address. There's no manifest on purpose: a manifest's
`start_url` replaces the address iOS saves. Not yet checked on a real
iPhone: that iOS keeps the fragment in the icon's address.

## Milestone 4 as built: drawing from any device (2026-12-12)

Tristan's addition: not only tablets with pens, but any device that
opens the page (phones with a finger, another computer with a mouse).

- **No vector sync yet.** The desktop renders the current frame
  (`remote/draw.rs`, `Feed`) off the interface thread whenever
  `History::revision` (new), the frame or the art layer changes, one
  render at a time, as a JPEG up to 1600 px, and sends it only to devices
  that haven't had it. That shows exactly what Symphony shows, textured
  brushes included, without porting the renderer; vector data stays the
  later option.
- **Strokes** arrive as samples in scene units with the device's scale
  (`px`), and `DevicePen` runs them through the same steps as the Camera
  view: pressure curve, Smoother with stabilization, stencil, stroke
  detail, `commit_stroke` or `paint_stroke`; erasing uses `Session::erase`
  with discs along the path; Paint fills. One `DevicePen` per device; a
  device that drops mid-stroke cancels its stroke.
- **The page** draws the stroke itself at once and keeps it until a
  picture made at a later revision arrives. Its stage cancels the page's
  CSS zoom so the canvas is in screen pixels. Pen draws (eraser end
  erases); once a pen has been seen, fingers only navigate; otherwise one
  finger draws, and a second finger within 300 ms turns the stroke into
  a gesture. Two- and three-finger taps undo and redo.
- `scripts/remote-browser.sh` draws a finger stroke in headless Chrome
  and checks Symphony's undo names it, then undoes with a two-finger tap,
  and screenshots phone and tablet sizes.

Still to check on real devices: Apple Pencil pressure and tilt in Safari,
S Pen in Chrome, and that the stage's zoom cancelling lands the pen
exactly under the tip in Safari.

### Reconnecting without scanning (2026-12-12)

Tristan: having to scan every time is the pain, and the page's scanner
reads badly. Two causes: Symphony only listened after **Start** (which
also made a new code), and the page's pairing is kept per address, which
DHCP can change.

- Symphony listens at launch when it has paired devices, unless the
  artist pressed **Stop** (`devices_stopped`, saved). No code is made.
- The welcome carries `home`, `http://name.local:port` (macOS
  `scutil --get LocalHostName`, lowercased as browsers write it). The
  page checks the name answers (a no-cors fetch of the icon, 2.5 s) and
  moves there with its pairing in the fragment, then tidies the address.
  A Home Screen app doesn't move (iOS would open Safari).
- A name can lead to any of the computer's addresses (Wi-Fi and
  Ethernet), so the server listens on every IPv4 address and drops
  connections from outside private, link-local and loopback ranges;
  sockets are let in from the QR code's address, the name, or another
  private address on the port. A port another program holds on the main
  address is skipped (macOS lets a wildcard bind share it).
- The page's CSP allows the socket back to the Host it was served from
  and to the name.

Not yet checked on real devices: iPhone Safari resolving the name and
following the move; Android Chrome, which may not resolve `.local` and
then stays on the address.

### Pairing by typed code (2026-12-13)

On his iPhone, the Home Screen icon opened disconnected and the Draw tab
was missing. The icon gets storage of its own, so it needs a pairing of
its own. The Draw tab was missing because a page left open from before
the update kept running the old script. Two copies of Symphony were also
open, on ports 7313 and 7314, splitting the devices between them. He
asked for a code to type instead of scanning.

- Preferences → Devices shows the address to open (the name, else the
  IP) and six digits, large; the QR code folds under **Or scan a QR
  code**. Codes last 5 minutes (was 2) and are used once.
- The page opens with `{x: public key}` (X25519, TweetNaCl
  `nacl.box.keyPair`), and Symphony answers with its own. Both make the
  key as SHA-512("symphony pairing" ‖ shared ‖ device key ‖ Symphony's
  key), first 32 bytes (`seal::agree`, app.js `agree`; a test pins the
  two together). The hello, sealed with that key, carries the digits.
  Wrong digits count toward the 10-a-minute limit. That key is the
  device's key from then on. A passive listener can't learn it. An
  active attacker on the network at that moment could, but the same
  attacker could already swap the plain-HTTP page, so the trust model is
  unchanged.
- The page pairs on the sixth digit (`autocomplete="one-time-code"`,
  numeric keypad). Scanning stays as the second choice.
- The welcome carries `page`, a hash of the page and its scripts. A page
  that hears a different one reloads, once per version.
- At launch Symphony listens only if the usual port is free on every
  address. A second copy stays quiet instead of taking 7314.
- The browser test now pairs by typing (a wrong code first), checks the
  Draw tab shows, and then checks that a photo of the used QR code is
  refused.

### Scanning from the page, and a native feel (2026-12-11)

An unpaired page (a Home Screen icon whose pairing iOS dropped, a
forgotten phone, a computer that moved) offers **Scan the code…**.
`getUserMedia` only exists in secure contexts, so there's no live camera
on a LAN page; a file input with `capture="environment"` opens the
camera for one photo instead, and jsQR reads it on the phone
(`createImageBitmap`, looked at 1024 px wide first, then 2048). A code
for another address opens that address. `SYMPHONY_SHOT_QR` saves the
pairing QR as a PNG, and the browser test pairs by "photographing" it.

Native feel: sticky frosted header and tab bar, no overscroll or
double-tap zoom or long-press menus, `maximum-scale=1` so focusing the
search field doesn't zoom, press states on rows, per-tab scroll memory
(tap the open tab for its top), an 8 ms vibration on choices where
supported (Android, after a real tap), and a fresh connection when the
page comes back after 3 s or more in the background, since phones leave
suspended sockets dead without closing them.
