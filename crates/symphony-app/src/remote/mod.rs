//! Remote workspace (docs/plans/remote-workspace.md): phones and tablets
//! as extra panels, through their web browser on the local network. No
//! app, no account, no cloud.
//!
//! Milestone 1: pairing by QR code, every message sealed with a key that
//! only travels inside the QR code, and one panel, the tool size, kept in
//! step both ways.
//!
//! Nothing runs until the artist starts it (Preferences → Devices, or
//! "Connect device" in search). The interface thread only reads a channel
//! and, while a device listens, sends what changed.

pub mod seal;
mod server;

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::session::{Session, Tool};
use seal::KEY_LEN;
pub use server::CODE_LIFE;

/// The port Symphony asks for first, so trusted devices find it again.
pub const PORT: u16 = 7313;

/// A device that paired: remembered between runs (Preferences).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TrustedDevice {
    pub id: String,
    pub name: String,
    /// Its key, base64. Messages are sealed with it, so the desktop keeps
    /// it as the phone does (in Symphony's own settings file).
    pub key: String,
}

impl TrustedDevice {
    fn key(&self) -> Option<[u8; KEY_LEN]> {
        seal::from_url(&self.key)?.try_into().ok()
    }
}

/// Panels a device can show (Milestone 1: one).
pub const PANEL_SIZE: &str = "tool-size";

#[derive(Default)]
pub struct Remote {
    pub devices: Vec<TrustedDevice>,
    server: Option<(Arc<server::Shared>, Receiver<server::Event>)>,
    /// Connected devices, and what they listen to.
    connected: HashMap<String, (Sender<String>, HashSet<String>)>,
    /// What each device was last sent, by panel.
    sent: HashMap<(String, String), u64>,
    /// The last thing refused or gone wrong, with when.
    pub notice: Option<(String, Instant)>,
}

impl Remote {
    /// Not listening yet, trusting `devices` once it starts.
    pub fn with_devices(devices: Vec<TrustedDevice>) -> Self {
        Remote {
            devices,
            ..Default::default()
        }
    }

    pub fn running(&self) -> bool {
        self.server.is_some()
    }

    pub fn address(&self) -> Option<SocketAddr> {
        self.server.as_ref().map(|(s, _)| s.address)
    }

    pub fn is_connected(&self, id: &str) -> bool {
        self.connected.contains_key(id)
    }

    /// Start listening on the local network. `wake` is called from the
    /// network threads whenever a device sends something (a repaint).
    pub fn start(&mut self, wake: Arc<dyn Fn() + Send + Sync>) -> Result<SocketAddr, String> {
        if let Some(address) = self.address() {
            return Ok(address);
        }
        let ip = server::local_ip().ok_or(
            "This computer isn't on a network. Join the same Wi-Fi as your phone and try again.",
        )?;
        self.start_on(ip, PORT, wake)
    }

    fn start_on(
        &mut self,
        ip: IpAddr,
        port: u16,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<SocketAddr, String> {
        let keys = self
            .devices
            .iter()
            .filter_map(|d| Some((d.id.clone(), d.key()?)))
            .collect();
        let (tx, rx) = std::sync::mpsc::channel();
        let shared = server::start(ip, port, keys, server::Events { tx, wake })?;
        let address = shared.address;
        self.server = Some((shared, rx));
        Ok(address)
    }

    /// Stop listening and hang up on every device.
    pub fn stop(&mut self) {
        if let Some((shared, _)) = self.server.take() {
            shared.stop.store(true, Ordering::Relaxed);
        }
        self.connected.clear();
        self.sent.clear();
    }

    /// A new pairing code (the old one stops working). Returns the link
    /// for the QR code: the code and the key ride after `#`, which a
    /// browser never sends over the network.
    pub fn new_code(&mut self) -> Option<String> {
        let (shared, _) = self.server.as_ref()?;
        let code = seal::to_url(&seal::random::<16>());
        let key = seal::random::<KEY_LEN>();
        let link = format!(
            "http://{}/#p={}&k={}",
            shared.address,
            code,
            seal::to_url(&key)
        );
        *shared.offer.lock().ok()? = Some(server::Offer {
            code,
            key,
            made: Instant::now(),
            used: false,
        });
        Some(link)
    }

    /// The pairing code's time left, if one is showing and unused.
    pub fn code_left(&self) -> Option<Duration> {
        let (shared, _) = self.server.as_ref()?;
        let offer = shared.offer.lock().ok()?;
        let o = offer.as_ref().filter(|o| !o.used)?;
        CODE_LIFE.checked_sub(o.made.elapsed())
    }

    /// Stop trusting a device, and hang up on it now.
    pub fn forget(&mut self, id: &str) {
        self.devices.retain(|d| d.id != id);
        self.connected.remove(id);
        self.sent.retain(|(d, _), _| d != id);
        if let Some((shared, _)) = &self.server {
            if let Ok(mut keys) = shared.keys.lock() {
                keys.remove(id);
            }
        }
    }

    /// Apply what devices sent (at most 64 messages a frame). Returns true
    /// when the trusted list changed and should be saved.
    pub fn poll(&mut self, s: &mut Session) -> bool {
        let Some((_, rx)) = &self.server else {
            return false;
        };
        let mut events = Vec::new();
        while events.len() < 64 {
            match rx.try_recv() {
                Ok(e) => events.push(e),
                Err(_) => break,
            }
        }
        let mut trusted_changed = false;
        for event in events {
            match event {
                server::Event::Paired { id, name, key } => {
                    self.devices.push(TrustedDevice {
                        id,
                        name,
                        key: seal::to_url(&key),
                    });
                    trusted_changed = true;
                }
                server::Event::Connected { id, to } => {
                    // A forgotten device that was mid-handshake: hang up.
                    if self.devices.iter().any(|d| d.id == id) {
                        self.connected.insert(id, (to, HashSet::new()));
                    }
                }
                server::Event::Gone { id } => {
                    self.connected.remove(&id);
                    self.sent.retain(|(d, _), _| *d != id);
                }
                server::Event::Subscribe { id, panel } => {
                    if let Some((_, panels)) = self.connected.get_mut(&id) {
                        panels.insert(panel.clone());
                        // Send it fresh.
                        self.sent.remove(&(id, panel));
                    }
                }
                server::Event::Set { prop, value } => apply(s, &prop, value),
                server::Event::Refused(why) => self.notice = Some((why, Instant::now())),
            }
        }
        trusted_changed
    }

    /// Send each listening device what changed in its panels.
    pub fn publish(&mut self, s: &Session) {
        if self.connected.is_empty() {
            return;
        }
        let (fingerprint, state) = tool_size(s);
        for (id, (to, panels)) in &self.connected {
            if !panels.contains(PANEL_SIZE) {
                continue;
            }
            let key = (id.clone(), PANEL_SIZE.to_owned());
            if self.sent.get(&key) == Some(&fingerprint) {
                continue;
            }
            let message = serde_json::json!({
                "kind": "snapshot",
                "panel": PANEL_SIZE,
                "state": state,
            });
            if to.send(message.to_string()).is_ok() {
                self.sent.insert(key, fingerprint);
            }
        }
    }
}

/// Tools whose size the panel sets.
fn sized(tool: Tool) -> bool {
    matches!(tool, Tool::Brush | Tool::Pencil | Tool::Eraser | Tool::Line)
}

/// The tool-size panel: the tool, its size, and the slider's range.
fn tool_size(s: &Session) -> (u64, serde_json::Value) {
    let tool = s.tool;
    let size = match tool {
        Tool::Pencil => s.pencil.max_width,
        Tool::Eraser => s.eraser.max_width,
        _ => s.brush.max_width,
    };
    let on = sized(tool);
    let name = format!("{tool:?}");
    let fingerprint = name
        .bytes()
        .fold(u64::from(size.to_bits()) ^ u64::from(on), |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
    let state = serde_json::json!({
        "tool": name,
        "size": size,
        "min": if tool == Tool::Eraser { 1.0 } else { 0.5 },
        "max": crate::views::panels::MAX_TOOL_SIZE,
        "enabled": on,
    });
    (fingerprint, state)
}

/// A device changed a value. Checked here, on the desktop: unknown
/// properties do nothing and values are clamped by the session.
fn apply(s: &mut Session, prop: &str, value: f64) {
    if prop == "tool.size" && sized(s.tool) {
        s.scale_tool_size(|_| value as f32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn local() -> Remote {
        let mut r = Remote::default();
        r.start_on(IpAddr::V4(Ipv4Addr::LOCALHOST), 47_313, Arc::new(|| {}))
            .unwrap();
        r
    }

    /// A page-side client: connects, says hello sealed, and reads replies.
    struct Phone {
        ws: tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>>,
        key: [u8; KEY_LEN],
        id: Option<String>,
        seq: u64,
    }

    impl Phone {
        fn connect(
            addr: SocketAddr,
            origin: &str,
        ) -> Option<tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>>>
        {
            use tungstenite::client::IntoClientRequest;
            let mut request = format!("ws://{addr}/ws").into_client_request().ok()?;
            request.headers_mut().insert("Origin", origin.parse().ok()?);
            tungstenite::connect(request).ok().map(|(ws, _)| ws)
        }

        fn pair(addr: SocketAddr, link: &str) -> Option<Phone> {
            let fragment = link.split('#').nth(1)?;
            let field = |name: &str| {
                fragment
                    .split('&')
                    .find_map(|kv| kv.strip_prefix(&format!("{name}=")))
                    .map(str::to_owned)
            };
            let key: [u8; KEY_LEN] = seal::from_url(&field("k")?)?.try_into().ok()?;
            let ws = Self::connect(addr, &format!("http://{addr}"))?;
            let mut phone = Phone {
                ws,
                key,
                id: None,
                seq: 0,
            };
            phone.send_with_code(
                field("p"),
                r#"{"kind":"hello","seq":1,"name":"Test phone"}"#,
            );
            phone.seq = 1;
            let welcome = phone.read()?;
            phone.id = welcome["device"].as_str().map(str::to_owned);
            Some(phone)
        }

        fn send_with_code(&mut self, code: Option<String>, plain: &str) {
            let mut frame = seal::seal(&self.key, plain);
            frame.p = code;
            frame.d = self.id.clone();
            let _ = self.ws.send(tungstenite::Message::text(
                serde_json::to_string(&frame).unwrap(),
            ));
        }

        fn send(&mut self, kind: serde_json::Value) {
            self.seq += 1;
            let mut v = kind;
            v["seq"] = self.seq.into();
            self.send_with_code(None, &v.to_string());
        }

        fn read(&mut self) -> Option<serde_json::Value> {
            loop {
                match self.ws.read().ok()? {
                    tungstenite::Message::Text(t) => {
                        let frame: seal::Frame = serde_json::from_str(t.as_str()).ok()?;
                        return serde_json::from_str(&seal::open(&self.key, &frame)?).ok();
                    }
                    tungstenite::Message::Close(_) => return None,
                    _ => continue,
                }
            }
        }
    }

    /// Run the desktop side until `done` or a second passes.
    fn pump(r: &mut Remote, s: &mut Session, mut done: impl FnMut(&Remote, &Session) -> bool) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) {
            r.poll(s);
            r.publish(s);
            if done(r, s) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_phone_pairs_and_moves_the_tool_size_both_ways() {
        let mut r = local();
        let mut s = Session::new_scene();
        s.tool = Tool::Brush;
        let addr = r.address().unwrap();
        let link = r.new_code().unwrap();
        let mut phone = Phone::pair(addr, &link).expect("pairs");
        pump(&mut r, &mut s, |r, _| {
            r.devices.len() == 1 && !r.connected.is_empty()
        });
        assert_eq!(r.devices[0].name, "Test phone");
        phone.send(serde_json::json!({"kind":"subscribe","panel":PANEL_SIZE}));
        pump(&mut r, &mut s, |r, _| !r.sent.is_empty());
        let snap = phone.read().unwrap();
        assert_eq!(snap["panel"], PANEL_SIZE);
        assert_eq!(
            snap["state"]["size"].as_f64().unwrap() as f32,
            s.brush.max_width
        );
        // Phone to desktop.
        phone.send(serde_json::json!({"kind":"set","prop":"tool.size","value":21.0}));
        pump(&mut r, &mut s, |_, s| s.brush.max_width == 21.0);
        assert_eq!(s.brush.max_width, 21.0);
        // Desktop to phone.
        s.scale_tool_size(|_| 7.0);
        pump(&mut r, &mut s, |_, _| false);
        let mut latest = None;
        while let Some(v) = phone.read() {
            latest = Some(v);
            if latest.as_ref().unwrap()["state"]["size"].as_f64() == Some(7.0) {
                break;
            }
        }
        assert_eq!(latest.unwrap()["state"]["size"].as_f64(), Some(7.0));
        r.stop();
    }

    #[test]
    fn a_code_works_once_and_a_wrong_one_is_refused() {
        let mut r = local();
        let mut s = Session::new_scene();
        let addr = r.address().unwrap();
        let link = r.new_code().unwrap();
        assert!(Phone::pair(addr, &link).is_some());
        // The same code again: no welcome.
        assert!(Phone::pair(addr, &link).is_none());
        // A made-up code.
        let other = format!(
            "http://{addr}/#p=nope&k={}",
            seal::to_url(&seal::random::<KEY_LEN>())
        );
        assert!(Phone::pair(addr, &other).is_none());
        pump(&mut r, &mut s, |r, _| r.notice.is_some());
        assert!(r.notice.is_some());
        assert_eq!(r.devices.len(), 1);
        r.stop();
    }

    #[test]
    fn another_web_page_cant_connect() {
        let mut r = local();
        let addr = r.address().unwrap();
        assert!(Phone::connect(addr, "http://evil.example").is_none());
        r.stop();
    }

    #[test]
    fn a_wrong_seal_or_a_repeat_does_nothing() {
        let mut r = local();
        let mut s = Session::new_scene();
        s.tool = Tool::Brush;
        let addr = r.address().unwrap();
        let link = r.new_code().unwrap();
        let mut phone = Phone::pair(addr, &link).unwrap();
        pump(&mut r, &mut s, |r, _| !r.connected.is_empty());
        let before = s.brush.max_width;
        // The same number twice: the second is a repeat.
        phone.seq = 5;
        phone.send_with_code(
            None,
            r#"{"kind":"set","seq":6,"prop":"tool.size","value":30}"#,
        );
        phone.send_with_code(
            None,
            r#"{"kind":"set","seq":6,"prop":"tool.size","value":40}"#,
        );
        pump(&mut r, &mut s, |_, s| s.brush.max_width != before);
        assert_eq!(s.brush.max_width, 30.0);
        // Sealed with another key: the device is hung up on.
        phone.key = seal::random::<KEY_LEN>();
        phone.send(serde_json::json!({"kind":"set","prop":"tool.size","value":50}));
        pump(&mut r, &mut s, |r, _| r.connected.is_empty());
        assert!(r.connected.is_empty());
        assert_eq!(s.brush.max_width, 30.0);
        r.stop();
    }

    #[test]
    fn forgetting_a_device_hangs_up_and_it_cant_return() {
        let mut r = local();
        let mut s = Session::new_scene();
        let addr = r.address().unwrap();
        let link = r.new_code().unwrap();
        let mut phone = Phone::pair(addr, &link).unwrap();
        pump(&mut r, &mut s, |r, _| !r.connected.is_empty());
        let id = r.devices[0].id.clone();
        r.forget(&id);
        // The device's thread notices and closes.
        assert!(phone.read().is_none());
        // Coming back with its id and key: refused.
        let mut again = Phone {
            ws: Phone::connect(addr, &format!("http://{addr}")).unwrap(),
            key: phone.key,
            id: Some(id),
            seq: 10,
        };
        again.send_with_code(None, r#"{"kind":"hello","seq":11,"name":"x"}"#);
        assert!(again.read().is_none());
        r.stop();
    }

    #[test]
    fn two_devices_both_follow_the_desktop() {
        let mut r = local();
        let mut s = Session::new_scene();
        s.tool = Tool::Pencil;
        let addr = r.address().unwrap();
        let mut a = Phone::pair(addr, &r.new_code().unwrap()).unwrap();
        let mut b = Phone::pair(addr, &r.new_code().unwrap()).unwrap();
        pump(&mut r, &mut s, |r, _| r.connected.len() == 2);
        for p in [&mut a, &mut b] {
            p.send(serde_json::json!({"kind":"subscribe","panel":PANEL_SIZE}));
        }
        pump(&mut r, &mut s, |r, _| r.sent.len() == 2);
        assert_eq!(a.read().unwrap()["state"]["tool"], "Pencil");
        assert_eq!(b.read().unwrap()["state"]["tool"], "Pencil");
        r.stop();
    }

    #[test]
    fn stopping_frees_the_port() {
        let mut r = Remote::default();
        let addr = r
            .start_on(IpAddr::V4(Ipv4Addr::LOCALHOST), 47_413, Arc::new(|| {}))
            .unwrap();
        r.stop();
        // The listener notices within a few tens of milliseconds.
        let start = Instant::now();
        while std::net::TcpListener::bind(addr).is_err() {
            assert!(start.elapsed() < Duration::from_secs(2), "port still taken");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn the_page_and_scripts_are_served() {
        use std::io::{Read, Write};
        let mut r = local();
        let addr = r.address().unwrap();
        for (path, needle) in [
            ("/", "<title>"),
            ("/app.js", "secretbox"),
            ("/nacl.js", "secretbox"),
        ] {
            let mut c = std::net::TcpStream::connect(addr).unwrap();
            write!(c, "GET {path} HTTP/1.1\r\nHost: {addr}\r\n\r\n").unwrap();
            let mut body = String::new();
            c.read_to_string(&mut body).unwrap();
            assert!(body.starts_with("HTTP/1.1 200"), "{path}");
            assert!(body.contains(needle), "{path}");
        }
        r.stop();
    }
}
