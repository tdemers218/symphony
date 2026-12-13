//! The remote workspace's network side: one listening thread, and one
//! thread per connected device. None of them touch the scene: they turn
//! what devices send into `Event`s on a channel, which the interface thread
//! applies at the start of a frame, and send devices what it publishes.
//!
//! Plain `std::net` for pages and `tungstenite` for WebSockets. No async
//! runtime: a handful of phones doesn't need one.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;
use tungstenite::{Message, WebSocket};

use super::seal::{self, Frame, KEY_LEN};

pub const PAGE: &str = include_str!("page.html");

/// The page, with Symphony's own icons inlined where it says
/// `<!--ICONS-->` (made once, from the same code the app draws them with).
/// Which page this Symphony serves: a hash of the page and its scripts. A
/// page left open across an update hears a different one in the welcome
/// and reloads (app.js), so it never runs without the newest panels.
fn page_version() -> &'static str {
    use std::hash::{Hash, Hasher};
    static MADE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    MADE.get_or_init(|| {
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        (PAGE, SCRIPT, NACL).hash(&mut hash);
        format!("{:016x}", hash.finish())
    })
}

fn page() -> &'static str {
    use symphony_ui::icons::{svg, Icon};
    static MADE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    MADE.get_or_init(|| {
        let icons = [
            ("brush", Icon::Brush),
            ("pen", Icon::Pen),
            ("pencil", Icon::Pencil),
            ("eraser", Icon::Eraser),
            ("line", Icon::Line),
            ("first", Icon::FirstFrame),
            ("previous", Icon::PrevFrame),
            ("play", Icon::Play),
            ("pause", Icon::Pause),
            ("next", Icon::NextFrame),
            ("last", Icon::LastFrame),
            ("paint", Icon::Paint),
            ("search", Icon::Search),
            ("undo", Icon::RotateLeft),
            ("redo", Icon::RotateRight),
            ("fit", Icon::Fit),
        ];
        let mut sprite = String::from(r#"<svg class="sprite" aria-hidden="true">"#);
        for (name, icon) in icons {
            let full = svg(icon);
            let inner = full
                .split_once('>')
                .and_then(|(_, rest)| rest.strip_suffix("</svg>"))
                .unwrap_or("");
            sprite.push_str(&format!(
                r#"<symbol id="i-{name}" viewBox="0 0 16 16">{inner}</symbol>"#
            ));
        }
        sprite.push_str("</svg>");
        PAGE.replacen("<!--ICONS-->", &sprite, 1)
            .replacen("<!--VERSION-->", page_version(), 1)
    })
}
pub const SCRIPT: &str = include_str!("app.js");
pub const NACL: &str = include_str!("nacl.min.js");
/// jsQR, to read a pairing code from a photo (jsqr-LICENSE.txt). Loaded
/// only when the page scans: live camera needs HTTPS, a photo doesn't.
pub const JSQR: &str = include_str!("jsqr.js");
/// The Home Screen icon: the app's mark on its dark background, 180 px as
/// iOS asks for (Android scales it).
pub const ICON: &[u8] = include_bytes!("../../assets/phone-icon.png");

/// How long a pairing code lasts.
pub const CODE_LIFE: Duration = Duration::from_secs(300);
const MAX_DEVICES: usize = 8;
const MAX_MESSAGE: usize = 64 * 1024;
const MAX_PER_SECOND: u32 = 200;
const MAX_BAD_PAIRINGS: usize = 10;

/// A one-time pairing code and the key the new device will use: the QR
/// code's link carries `code` and `key`; a typed pairing uses `digits`.
pub struct Offer {
    pub code: String,
    pub key: [u8; KEY_LEN],
    pub digits: String,
    pub made: Instant,
    pub used: bool,
}

/// What the network threads share.
pub struct Shared {
    pub stop: AtomicBool,
    pub offer: Mutex<Option<Offer>>,
    /// Trusted devices' keys, by id.
    pub keys: Mutex<HashMap<String, [u8; KEY_LEN]>>,
    pub address: SocketAddr,
    /// The same server by this computer's local name (`http://name.local:
    /// port`), once known: it stays the same when the network gives the
    /// computer a new address, so a page there keeps its pairing.
    pub home: Mutex<Option<String>>,
    connected: AtomicUsize,
    bad_pairings: Mutex<Vec<Instant>>,
}

/// The channel to the interface thread, which also wakes it (a repaint)
/// so a message is handled at once without the app polling.
#[derive(Clone)]
pub struct Events {
    pub tx: Sender<Event>,
    pub wake: Arc<dyn Fn() + Send + Sync>,
}

impl Events {
    pub fn send(&self, event: Event) -> Result<(), std::sync::mpsc::SendError<Event>> {
        let sent = self.tx.send(event);
        (self.wake)();
        sent
    }
}

/// From a device, for the interface thread.
pub enum Event {
    /// A new device paired: trust it from now on.
    Paired {
        id: String,
        name: String,
        key: [u8; KEY_LEN],
    },
    /// A device is connected; send it messages through `to`.
    Connected {
        id: String,
        to: Sender<String>,
    },
    Gone {
        id: String,
    },
    Subscribe {
        id: String,
        panel: String,
    },
    Set {
        prop: String,
        value: f64,
    },
    /// A tap or drag in a panel; checked by the panel (remote/panels.rs).
    Act {
        id: String,
        panel: String,
        action: serde_json::Value,
    },
    /// Search from the device; answered to it alone.
    Search {
        id: String,
        query: String,
    },
    /// Run a search result, found again by its query and key.
    Run {
        query: String,
        key: String,
        confirmed: bool,
    },
    /// Something was refused; shown in the devices window.
    Refused(String),
}

/// What a device says, inside the seal.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum In {
    Hello {
        seq: u64,
        #[serde(default)]
        name: String,
        /// The six digits, when pairing by typed code.
        #[serde(default)]
        code: String,
    },
    Subscribe {
        seq: u64,
        panel: String,
    },
    Set {
        seq: u64,
        prop: String,
        value: f64,
    },
    Act {
        seq: u64,
        panel: String,
        action: serde_json::Value,
    },
    Search {
        seq: u64,
        query: String,
    },
    Run {
        seq: u64,
        query: String,
        key: String,
        #[serde(default)]
        confirmed: bool,
    },
    Ping {
        seq: u64,
    },
}

impl In {
    fn seq(&self) -> u64 {
        match self {
            In::Hello { seq, .. }
            | In::Subscribe { seq, .. }
            | In::Set { seq, .. }
            | In::Act { seq, .. }
            | In::Search { seq, .. }
            | In::Run { seq, .. }
            | In::Ping { seq } => *seq,
        }
    }
}

/// The computer's address on the local network: the one the system would
/// use to reach a private address. Nothing is sent.
pub fn local_ip() -> Option<IpAddr> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("10.255.255.255:1").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

/// This computer's name on the local network (Bonjour or mDNS), such as
/// `Studio-Mac.local`. Phones find it by name whatever address the
/// network gives the computer today. None when there's no usable name.
pub fn local_name() -> Option<String> {
    let run = |cmd: &str, args: &[&str]| {
        std::process::Command::new(cmd)
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
    };
    let name = if cfg!(target_os = "macos") {
        run("scutil", &["--get", "LocalHostName"])
    } else if cfg!(windows) {
        std::env::var("COMPUTERNAME").ok()
    } else {
        std::fs::read_to_string("/etc/hostname")
            .ok()
            .map(|s| s.trim().to_owned())
            .or_else(|| run("hostname", &[]))
    }?;
    let name = name.trim_end_matches(".local");
    let ok = !name.is_empty()
        && name.len() <= 63
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    // Lowercase, as browsers write it: the page compares addresses.
    ok.then(|| format!("{}.local", name.to_ascii_lowercase()))
}

/// Start listening on `ip`, from `port` (or the next free one of a few).
pub fn start(
    ip: IpAddr,
    port: u16,
    keys: HashMap<String, [u8; KEY_LEN]>,
    events: Events,
) -> Result<Arc<Shared>, String> {
    // On every IPv4 address, not just `ip`: the computer's local name can
    // lead a phone to any of them (Wi-Fi and Ethernet both). Only home
    // networks are let in (`private`). Tests keep to loopback.
    let bind = if ip.is_loopback() {
        ip
    } else {
        IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED)
    };
    // macOS lets "every address" share a port with another program on one
    // address, which then takes that address's connections: check the
    // QR code's own address is free first (another Symphony, say).
    let listener = (port..port.saturating_add(10))
        .find_map(|p| {
            drop(TcpListener::bind((ip, p)).ok()?);
            TcpListener::bind((bind, p)).ok()
        })
        .ok_or_else(|| format!("Couldn't listen on {ip}: every port from {port} is taken."))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    // The address the QR code gives.
    let address = SocketAddr::new(ip, port);
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("Couldn't listen ({e})."))?;
    let shared = Arc::new(Shared {
        stop: AtomicBool::new(false),
        offer: Mutex::new(None),
        keys: Mutex::new(keys),
        address,
        home: Mutex::new(None),
        connected: AtomicUsize::new(0),
        bad_pairings: Mutex::new(Vec::new()),
    });
    // Asking the system for its name runs a small program: not on the
    // interface thread.
    let s = shared.clone();
    let _ = std::thread::Builder::new()
        .name("remote-name".into())
        .spawn(move || {
            if let (Some(name), Ok(mut home)) = (local_name(), s.home.lock()) {
                *home = Some(format!("http://{name}:{}", s.address.port()));
            }
        });
    let s = shared.clone();
    std::thread::Builder::new()
        .name("remote-listen".into())
        .spawn(move || listen(listener, s, events))
        .map_err(|e| e.to_string())?;
    Ok(shared)
}

/// Addresses on a home or office network (and this computer itself): the
/// only ones Symphony answers.
fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_loopback(),
    }
}

/// Does a page at `origin` belong to this server: its address, its local
/// name, or another of this computer's home-network addresses on its port?
fn our_origin(origin: &str, shared: &Shared) -> bool {
    if origin == format!("http://{}", shared.address) {
        return true;
    }
    if shared.home.lock().ok().and_then(|h| h.clone()).as_deref() == Some(origin) {
        return true;
    }
    origin
        .strip_prefix("http://")
        .and_then(|rest| rest.parse::<SocketAddr>().ok())
        .is_some_and(|a| a.port() == shared.address.port() && private(a.ip()))
}

fn listen(listener: TcpListener, shared: Arc<Shared>, events: Events) {
    while !shared.stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, peer)) if !private(peer.ip()) => drop(stream),
            Ok((stream, _)) => {
                let (s, e) = (shared.clone(), events.clone());
                let _ = std::thread::Builder::new()
                    .name("remote-conn".into())
                    .spawn(move || connection(stream, s, e));
            }
            // Nothing waiting: look again shortly (the stop flag too).
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(30))
            }
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    // Dropping the listener frees the port.
}

/// The request line and headers, read without taking them off the socket
/// (a WebSocket handshake reads them again itself).
fn peek_request(stream: &TcpStream) -> Option<(String, HashMap<String, String>, usize)> {
    let mut buf = [0u8; 8192];
    let start = Instant::now();
    loop {
        let n = stream.peek(&mut buf).ok()?;
        if let Some(end) = buf[..n].windows(4).position(|w| w == b"\r\n\r\n") {
            let text = std::str::from_utf8(&buf[..end]).ok()?;
            let mut lines = text.split("\r\n");
            let path = lines.next()?.split(' ').nth(1)?.to_owned();
            let headers = lines
                .filter_map(|l| l.split_once(':'))
                .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
                .collect();
            return Some((path, headers, end + 4));
        }
        if n == buf.len() || n == 0 && start.elapsed() > Duration::from_millis(200) {
            return None;
        }
        if start.elapsed() > Duration::from_secs(3) {
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn connection(mut stream: TcpStream, shared: Arc<Shared>, events: Events) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let Some((path, headers, length)) = peek_request(&stream) else {
        return;
    };
    if path == "/ws"
        && headers
            .get("upgrade")
            .is_some_and(|u| u.eq_ignore_ascii_case("websocket"))
    {
        // Only the page Symphony served may connect, by address or by name.
        if !headers
            .get("origin")
            .is_some_and(|o| our_origin(o, &shared))
        {
            let _ = events.send(Event::Refused(
                "A connection from another web page was refused.".into(),
            ));
            return;
        }
        if shared.connected.load(Ordering::Relaxed) >= MAX_DEVICES {
            return;
        }
        let config = tungstenite::protocol::WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE))
            .max_frame_size(Some(MAX_MESSAGE));
        let Ok(ws) = tungstenite::accept_with_config(stream, Some(config)) else {
            return;
        };
        shared.connected.fetch_add(1, Ordering::Relaxed);
        device(ws, &shared, &events);
        shared.connected.fetch_sub(1, Ordering::Relaxed);
        return;
    }
    // A page: take the request off the socket, then answer.
    let mut skip = vec![0u8; length];
    if stream.read_exact(&mut skip).is_err() {
        return;
    }
    let (status, kind, body, cache): (_, _, &[u8], _) = match path.as_str() {
        "/" | "/index.html" => (
            "200 OK",
            "text/html; charset=utf-8",
            page().as_bytes(),
            false,
        ),
        "/app.js" => (
            "200 OK",
            "text/javascript; charset=utf-8",
            SCRIPT.as_bytes(),
            false,
        ),
        "/nacl.js" => (
            "200 OK",
            "text/javascript; charset=utf-8",
            NACL.as_bytes(),
            false,
        ),
        "/jsqr.js" => (
            "200 OK",
            "text/javascript; charset=utf-8",
            JSQR.as_bytes(),
            true,
        ),
        // The interface fonts, so the page looks like the app. Not secret:
        // the phone may keep them.
        "/inter.ttf" => ("200 OK", "font/ttf", symphony_ui::theme::INTER_TTF, true),
        "/mono.ttf" => ("200 OK", "font/ttf", symphony_ui::theme::MONO_TTF, true),
        // iOS also asks for /apple-touch-icon.png on its own.
        "/icon.png" | "/apple-touch-icon.png" => ("200 OK", "image/png", ICON, true),
        _ => (
            "404 Not Found",
            "text/plain; charset=utf-8",
            b"Not found",
            false,
        ),
    };
    // Scripts only from this page; sockets only back to Symphony, by its
    // address or its local name (and a look at the name before moving
    // there, app.js moveHome).
    let named = shared
        .home
        .lock()
        .ok()
        .and_then(|h| h.clone())
        .map(|home| format!(" {home} ws://{}", home.trim_start_matches("http://")))
        .unwrap_or_default();
    // The socket goes back to where the page came from (its Host).
    let host = headers
        .get("host")
        .filter(|h| {
            h.chars()
                .all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c))
        })
        .cloned()
        .unwrap_or_else(|| shared.address.to_string());
    let policy = format!(
        "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
         connect-src ws://{host}{named}; img-src 'self' data:"
    );
    let cache = if cache {
        "public, max-age=604800"
    } else {
        "no-store"
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
         Cache-Control: {cache}\r\nContent-Security-Policy: {policy}\r\n\
         X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

/// Send `plain` to the device, sealed.
fn send(ws: &mut WebSocket<TcpStream>, key: &[u8; KEY_LEN], plain: &str) -> bool {
    let frame = seal::seal(key, plain);
    let text = serde_json::to_string(&frame).unwrap_or_default();
    ws.send(Message::text(text)).is_ok()
}

/// A device's first frame: who it is (or its pairing code), and its key.
fn greet(
    ws: &mut WebSocket<TcpStream>,
    shared: &Shared,
    events: &Events,
) -> Option<(String, [u8; KEY_LEN], u64)> {
    let first = loop {
        match ws.read() {
            Ok(Message::Text(t)) => break t,
            Ok(Message::Ping(_) | Message::Pong(_)) => continue,
            _ => return None,
        }
    };
    let frame: Frame = serde_json::from_str(&first).ok()?;
    if let Some(device) = &frame.x {
        return typed_pairing(ws, shared, events, device);
    }
    if let Some(code) = &frame.p {
        let mut offer = shared.offer.lock().ok()?;
        let fresh = offer
            .as_ref()
            .filter(|o| !o.used && o.made.elapsed() < CODE_LIFE && o.code == *code);
        let Some(key) = fresh.map(|o| o.key) else {
            refuse_pairing(shared, &mut offer, events);
            return None;
        };
        let plain = seal::open(&key, &frame)?;
        let In::Hello { seq, name, .. } = serde_json::from_str(&plain).ok()? else {
            return None;
        };
        if let Some(o) = offer.as_mut() {
            o.used = true;
        }
        return Some((admit(shared, events, key, &name), key, seq));
    }
    let id = frame.d.clone()?;
    let key = *shared.keys.lock().ok()?.get(&id)?;
    let plain = seal::open(&key, &frame)?;
    let In::Hello { seq, .. } = serde_json::from_str(&plain).ok()? else {
        return None;
    };
    Some((id, key, seq))
}

/// Pairing by the six digits Symphony shows (no camera needed): agree on
/// a key with the device (`seal::agree`), then its hello, sealed with that
/// key, must carry the digits. The agreed key is the device's from then on.
fn typed_pairing(
    ws: &mut WebSocket<TcpStream>,
    shared: &Shared,
    events: &Events,
    device: &str,
) -> Option<(String, [u8; KEY_LEN], u64)> {
    // Nothing to agree for while no code shows.
    if !shared
        .offer
        .lock()
        .ok()?
        .as_ref()
        .is_some_and(|o| !o.used && o.made.elapsed() < CODE_LIFE)
    {
        return None;
    }
    let device = seal::from_b64(device)?;
    let (secret, ours) = seal::key_pair();
    let key = seal::agree(secret, &ours, &device)?;
    let answer = serde_json::json!({ "x": seal::to_b64(&ours) }).to_string();
    ws.send(Message::text(answer)).ok()?;
    let hello = loop {
        match ws.read() {
            Ok(Message::Text(t)) => break t,
            Ok(Message::Ping(_) | Message::Pong(_)) => continue,
            _ => return None,
        }
    };
    let frame: Frame = serde_json::from_str(&hello).ok()?;
    let In::Hello { seq, name, code } = serde_json::from_str(&seal::open(&key, &frame)?).ok()?
    else {
        return None;
    };
    let mut offer = shared.offer.lock().ok()?;
    let digits: String = code.chars().filter(char::is_ascii_digit).collect();
    let right = offer
        .as_ref()
        .is_some_and(|o| !o.used && o.made.elapsed() < CODE_LIFE && o.digits == digits);
    if !right {
        refuse_pairing(shared, &mut offer, events);
        return None;
    }
    if let Some(o) = offer.as_mut() {
        o.used = true;
    }
    Some((admit(shared, events, key, &name), key, seq))
}

/// Trust a newly paired device: a new id, its key kept, the app told.
fn admit(shared: &Shared, events: &Events, key: [u8; KEY_LEN], name: &str) -> String {
    let id = seal::to_url(&seal::random::<12>());
    if let Ok(mut keys) = shared.keys.lock() {
        keys.insert(id.clone(), key);
    }
    let _ = events.send(Event::Paired {
        id: id.clone(),
        name: clean_name(name),
        key,
    });
    id
}

/// A wrong or stale pairing code. Too many in a minute ends pairing until a
/// new code is shown.
fn refuse_pairing(shared: &Shared, offer: &mut Option<Offer>, events: &Events) {
    let Ok(mut bad) = shared.bad_pairings.lock() else {
        return;
    };
    bad.retain(|t| t.elapsed() < Duration::from_secs(60));
    bad.push(Instant::now());
    if bad.len() > MAX_BAD_PAIRINGS {
        *offer = None;
        bad.clear();
        let _ = events.send(Event::Refused(
            "Too many wrong pairing codes: pairing stopped. Show a new code to pair.".into(),
        ));
    } else {
        let _ = events.send(Event::Refused(
            "A device tried an old or wrong pairing code. Show a new code and try again.".into(),
        ));
    }
}

/// A device's name as shown: printable, short.
fn clean_name(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
    let name = name.trim();
    if name.is_empty() {
        "Device".into()
    } else {
        name.into()
    }
}

fn device(mut ws: WebSocket<TcpStream>, shared: &Shared, events: &Events) {
    let Some((id, key, mut last_seq)) = greet(&mut ws, shared, events) else {
        let _ = ws.close(None);
        return;
    };
    let home = shared.home.lock().ok().and_then(|h| h.clone());
    let welcome = serde_json::json!({
        "kind": "welcome",
        "device": id,
        "home": home,
        "page": page_version(),
    })
    .to_string();
    if !send(&mut ws, &key, &welcome) {
        return;
    }
    let (to, from_app) = std::sync::mpsc::channel::<String>();
    let _ = events.send(Event::Connected { id: id.clone(), to });
    // Short reads, so this thread also sends what the app publishes.
    let _ = ws
        .get_mut()
        .set_read_timeout(Some(Duration::from_millis(20)));
    let mut window = (Instant::now(), 0u32);
    loop {
        if shared.stop.load(Ordering::Relaxed) {
            let _ = ws.close(None);
            break;
        }
        // The app forgot this device, or quit: hang up.
        let outgoing: Result<Vec<String>, ()> = {
            let mut out = Vec::new();
            loop {
                match from_app.try_recv() {
                    Ok(m) => out.push(m),
                    Err(TryRecvError::Empty) => break Ok(out),
                    Err(TryRecvError::Disconnected) => break Err(()),
                }
            }
        };
        let Ok(outgoing) = outgoing else {
            let _ = ws.close(None);
            break;
        };
        if outgoing.iter().any(|m| !send(&mut ws, &key, m)) {
            break;
        }
        match ws.read() {
            Ok(Message::Text(text)) => {
                if window.0.elapsed() > Duration::from_secs(1) {
                    window = (Instant::now(), 0);
                }
                window.1 += 1;
                if window.1 > MAX_PER_SECOND {
                    continue;
                }
                let Some(msg) = serde_json::from_str::<Frame>(&text)
                    .ok()
                    .and_then(|f| seal::open(&key, &f))
                    .and_then(|p| serde_json::from_str::<In>(&p).ok())
                else {
                    // Not sealed with this device's key: not from it.
                    break;
                };
                // Numbers only go up: anything old is a repeat.
                if msg.seq() <= last_seq {
                    continue;
                }
                last_seq = msg.seq();
                let event = match msg {
                    In::Subscribe { panel, .. } => Event::Subscribe {
                        id: id.clone(),
                        panel,
                    },
                    In::Set { prop, value, .. } if value.is_finite() => Event::Set { prop, value },
                    In::Act { panel, action, .. } => Event::Act {
                        id: id.clone(),
                        panel,
                        action,
                    },
                    // Searches are short; a longer one is not typed.
                    In::Search { query, .. } if query.len() <= 200 => Event::Search {
                        id: id.clone(),
                        query,
                    },
                    In::Run {
                        query,
                        key,
                        confirmed,
                        ..
                    } if query.len() <= 200 => Event::Run {
                        query,
                        key,
                        confirmed,
                    },
                    _ => continue,
                };
                let _ = events.send(event);
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => break,
        }
    }
    let _ = events.send(Event::Gone { id });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared(home: Option<&str>) -> Shared {
        Shared {
            stop: AtomicBool::new(false),
            offer: Mutex::new(None),
            keys: Mutex::new(HashMap::new()),
            address: "192.168.0.88:7313".parse().unwrap(),
            home: Mutex::new(home.map(str::to_owned)),
            connected: AtomicUsize::new(0),
            bad_pairings: Mutex::new(Vec::new()),
        }
    }

    /// The page may come from the QR code's address, the computer's name
    /// or its other home-network address; never from anywhere else.
    #[test]
    fn only_symphonys_own_pages_connect() {
        let s = shared(Some("http://Studio.local:7313"));
        assert!(our_origin("http://192.168.0.88:7313", &s));
        assert!(our_origin("http://Studio.local:7313", &s));
        assert!(
            our_origin("http://192.168.0.89:7313", &s),
            "the Wi-Fi address"
        );
        assert!(!our_origin("http://192.168.0.89:8080", &s), "another port");
        assert!(!our_origin("http://8.8.8.8:7313", &s), "not a home network");
        assert!(!our_origin("http://evil.example", &s));
        assert!(!our_origin("http://Other.local:7313", &shared(None)));
        assert!(private("10.1.2.3".parse().unwrap()));
        assert!(!private("1.1.1.1".parse().unwrap()));
    }
}
