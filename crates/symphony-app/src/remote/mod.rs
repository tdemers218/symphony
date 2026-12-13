//! Remote workspace (docs/plans/remote-workspace.md): phones and tablets
//! as extra panels, through their web browser on the local network. No
//! app, no account, no cloud.
//!
//! Pairing is by QR code, and every message is sealed with a key that only
//! travels inside the QR code. Panels (remote/panels.rs): the tool size,
//! brushes, colours and playback, kept in step both ways, plus search.
//!
//! Nothing runs until the artist starts it (Preferences → Devices, or
//! "Connect device" in search). The interface thread only reads a channel
//! and, while a device listens, sends what changed.

pub mod draw;
pub mod panels;
pub mod seal;
mod server;

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::presets::Presets;
use crate::search::Command;
use crate::session::Session;
pub use panels::Ctx;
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

/// What the app does for devices, after `poll`: things only it can do.
#[derive(Debug, PartialEq)]
pub enum Request {
    /// Run this, as if chosen in search (playback buttons, presets...).
    Command(Command),
    /// Search for this device; answer with `Remote::results`.
    Search { id: String, query: String },
    /// Run a search result, found again by query and key. The app checks
    /// `panels::needs_confirm` against `confirmed`.
    Run {
        query: String,
        key: String,
        confirmed: bool,
    },
}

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
    /// Wakes the interface from other threads (a repaint).
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    /// The frame as a picture, for devices drawing.
    feed: draw::Feed,
    /// Strokes in progress from devices, one per device.
    pens: HashMap<String, draw::DevicePen>,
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

    /// This server by the computer's local name, once known.
    pub fn home(&self) -> Option<String> {
        let (shared, _) = self.server.as_ref()?;
        shared.home.lock().ok()?.clone()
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

    /// Listen as Symphony opens, for paired devices to come back to. Only
    /// on the usual port: when another Symphony already has it, that one
    /// keeps the devices (two would split them, and a Home Screen icon
    /// would lead to whichever opened first).
    pub fn start_at_launch(&mut self, wake: Arc<dyn Fn() + Send + Sync>) -> Result<(), String> {
        if std::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, PORT)).is_err() {
            return Ok(());
        }
        self.start(wake).map(|_| ())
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
        self.wake = Some(wake.clone());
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
            digits: seal::digits(),
            made: Instant::now(),
            used: false,
        });
        Some(link)
    }

    /// The six digits to type on a device, while the code is unused.
    pub fn digits(&self) -> Option<String> {
        let (shared, _) = self.server.as_ref()?;
        let offer = shared.offer.lock().ok()?;
        offer.as_ref().filter(|o| !o.used).map(|o| o.digits.clone())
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

    /// Apply what devices sent (at most 64 messages a frame): simple
    /// edits happen here, the rest comes back as requests for the app.
    /// New trusted devices are saved with the other settings.
    pub fn poll(&mut self, s: &mut Session, presets: &Presets) -> Vec<Request> {
        let mut out = Vec::new();
        let Some((_, rx)) = &self.server else {
            return out;
        };
        let mut events = Vec::new();
        while events.len() < 64 {
            match rx.try_recv() {
                Ok(e) => events.push(e),
                Err(_) => break,
            }
        }
        for event in events {
            match event {
                server::Event::Paired { id, name, key } => {
                    self.devices.push(TrustedDevice {
                        id,
                        name,
                        key: seal::to_url(&key),
                    });
                }
                server::Event::Connected { id, to } => {
                    // A forgotten device that was mid-handshake: hang up.
                    if self.devices.iter().any(|d| d.id == id) {
                        self.connected.insert(id, (to, HashSet::new()));
                    }
                }
                server::Event::Gone { id } => {
                    // A stroke cut off mid-way is dropped, never left half
                    // drawn.
                    if let Some(mut pen) = self.pens.remove(&id) {
                        pen.act(s, &serde_json::json!({ "t": "cancel" }));
                    }
                    self.connected.remove(&id);
                    self.sent.retain(|(d, _), _| *d != id);
                }
                server::Event::Subscribe { id, panel } => {
                    if let (Some((_, subscribed)), true) = (
                        self.connected.get_mut(&id),
                        panels::ALL.contains(&panel.as_str()),
                    ) {
                        subscribed.insert(panel.clone());
                        // Send it fresh.
                        self.sent.remove(&(id, panel));
                    }
                }
                server::Event::Set { prop, value } => {
                    if prop == "tool.size" && panels::sized(s.tool) {
                        s.scale_tool_size(|_| value as f32);
                    }
                }
                server::Event::Act { id, panel, action } => {
                    let cmd = if panel == panels::DRAW {
                        self.pens.entry(id).or_default().act(s, &action)
                    } else {
                        panels::act(&panel, &action, s, presets)
                    };
                    if let Some(cmd) = cmd {
                        out.push(Request::Command(cmd));
                    }
                }
                server::Event::Search { id, query } => out.push(Request::Search { id, query }),
                server::Event::Run {
                    query,
                    key,
                    confirmed,
                } => out.push(Request::Run {
                    query,
                    key,
                    confirmed,
                }),
                server::Event::Refused(why) => self.notice = Some((why, Instant::now())),
            }
        }
        out
    }

    /// Send each listening device what changed in its panels. Each panel's
    /// state is made at most once a frame, and only if someone listens.
    pub fn publish(&mut self, c: Ctx) {
        if self.connected.is_empty() {
            return;
        }
        self.publish_draw(c.s);
        let mut made: HashMap<&str, Option<(u64, serde_json::Value)>> = HashMap::new();
        for (id, (to, subscribed)) in &self.connected {
            for panel in panels::ALL {
                if !subscribed.contains(panel) || panel == panels::DRAW {
                    continue;
                }
                let Some((fingerprint, state)) =
                    made.entry(panel).or_insert_with(|| panels::state(panel, c))
                else {
                    continue;
                };
                let key = (id.clone(), panel.to_owned());
                if self.sent.get(&key) == Some(fingerprint) {
                    continue;
                }
                let message = serde_json::json!({
                    "kind": "snapshot",
                    "panel": panel,
                    "state": state,
                });
                if to.send(message.to_string()).is_ok() {
                    self.sent.insert(key, *fingerprint);
                }
            }
        }
    }

    /// The Draw panel: its state when it changes, with the frame's
    /// picture only when the device hasn't had it yet.
    fn publish_draw(&mut self, s: &Session) {
        let drawing = self
            .connected
            .values()
            .any(|(_, subscribed)| subscribed.contains(panels::DRAW));
        if !drawing {
            return;
        }
        if let Some(wake) = &self.wake {
            self.feed.update(s, wake);
        }
        let state = draw::state(s);
        let meta = panels::fingerprint(&state.to_string());
        let picture = self.feed.shown.clone();
        for (id, (to, subscribed)) in &self.connected {
            if !subscribed.contains(panels::DRAW) {
                continue;
            }
            let key = (id.clone(), panels::DRAW.to_owned());
            let image_key = (id.clone(), "draw-picture".to_owned());
            let new_picture = picture
                .as_ref()
                .filter(|(k, ..)| self.sent.get(&image_key) != Some(k));
            if self.sent.get(&key) == Some(&meta) && new_picture.is_none() {
                continue;
            }
            let mut state = state.clone();
            if let Some((_, rev, jpeg)) = new_picture {
                state["picture"] = serde_json::Value::String(jpeg.to_string());
                state["picture_rev"] = (*rev).into();
            }
            let message = serde_json::json!({
                "kind": "snapshot",
                "panel": panels::DRAW,
                "state": state,
            });
            if to.send(message.to_string()).is_ok() {
                self.sent.insert(key, meta);
                if let Some((k, ..)) = new_picture {
                    self.sent.insert(image_key, *k);
                }
            }
        }
    }

    /// Answer a device's search: `(title, kind, key, shortcut, confirm)`.
    pub fn results(&self, id: &str, query: &str, hits: &[(String, &str, String, String, bool)]) {
        let Some((to, _)) = self.connected.get(id) else {
            return;
        };
        let hits: Vec<serde_json::Value> = hits
            .iter()
            .map(|(title, kind, key, shortcut, confirm)| {
                serde_json::json!({
                    "title": title,
                    "kind": kind,
                    "key": key,
                    "shortcut": shortcut,
                    "confirm": confirm,
                })
            })
            .collect();
        let message = serde_json::json!({ "kind": "results", "query": query, "hits": hits });
        let _ = to.send(message.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Tool;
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

        /// Pair as the page does with typed digits (app.js pairByCode).
        fn pair_typed(addr: SocketAddr, digits: &str) -> Option<Phone> {
            let mut ws = Self::connect(addr, &format!("http://{addr}"))?;
            let (secret, public) = seal::key_pair();
            let opening = serde_json::json!({ "x": seal::to_b64(&public) }).to_string();
            ws.send(tungstenite::Message::text(opening)).ok()?;
            let answer = loop {
                match ws.read().ok()? {
                    tungstenite::Message::Text(t) => break t,
                    tungstenite::Message::Close(_) => return None,
                    _ => continue,
                }
            };
            let answer: serde_json::Value = serde_json::from_str(answer.as_str()).ok()?;
            let theirs: [u8; 32] = seal::from_b64(answer["x"].as_str()?)?.try_into().ok()?;
            let shared = secret.diffie_hellman(&x25519_dalek::PublicKey::from(theirs));
            let key = seal::derive(shared.as_bytes(), &public, &theirs);
            let mut phone = Phone {
                ws,
                key,
                id: None,
                seq: 1,
            };
            let hello = serde_json::json!({
                "kind": "hello", "seq": 1, "name": "Typed phone", "code": digits,
            });
            phone.send_with_code(None, &hello.to_string());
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
            let presets = Presets::default();
            r.poll(s, &presets);
            r.publish(Ctx {
                s,
                presets: &presets,
            });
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
        phone.send(serde_json::json!({"kind":"subscribe","panel":panels::TOOL_SIZE}));
        pump(&mut r, &mut s, |r, _| !r.sent.is_empty());
        let snap = phone.read().unwrap();
        assert_eq!(snap["panel"], panels::TOOL_SIZE);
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

    /// Typing the six digits pairs too: wrong digits don't, the right
    /// ones work once, and the agreed key is the device's from then on.
    #[test]
    fn typed_digits_pair_once() {
        let mut r = local();
        let mut s = Session::new_scene();
        let addr = r.address().unwrap();
        r.new_code().unwrap();
        let digits = r.digits().expect("digits show with the code");
        let wrong = if digits == "000000" {
            "000001"
        } else {
            "000000"
        };
        assert!(Phone::pair_typed(addr, wrong).is_none());
        let spaced = format!("{} {}", &digits[..3], &digits[3..]);
        let mut phone = Phone::pair_typed(addr, &spaced).expect("pairs");
        assert!(Phone::pair_typed(addr, &digits).is_none(), "works once");
        assert_eq!(r.digits(), None);
        pump(&mut r, &mut s, |r, _| {
            r.devices.len() == 1 && !r.connected.is_empty()
        });
        assert_eq!(r.devices.len(), 1);
        assert_eq!(r.devices[0].name, "Typed phone");
        // Back again with the agreed key, as a paired device.
        let ws = Phone::connect(addr, &format!("http://{addr}")).unwrap();
        let mut again = Phone {
            ws,
            key: phone.key,
            id: phone.id.clone(),
            seq: 10,
        };
        again.send_with_code(None, r#"{"kind":"hello","seq":11,"name":"Typed phone"}"#);
        assert_eq!(again.read().expect("welcomed")["kind"], "welcome");
        phone.send(serde_json::json!({"kind":"ping"}));
        r.stop();
    }

    /// The page can also come from the computer's local name, which
    /// stays when its address changes; the welcome says what it is.
    #[test]
    fn a_page_at_the_computers_name_connects_too() {
        let mut r = local();
        let mut s = Session::new_scene();
        let addr = r.address().unwrap();
        let start = Instant::now();
        while r.home().is_none() && start.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let Some(home) = r.home() else {
            // No local name on this machine (some CI runners): nothing to check.
            r.stop();
            return;
        };
        assert!(home.ends_with(&format!(".local:{}", addr.port())), "{home}");
        let link = r.new_code().unwrap();
        let mut phone = Phone::pair(addr, &link).expect("pairs");
        pump(&mut r, &mut s, |r, _| !r.connected.is_empty());
        let ws = Phone::connect(addr, &home).expect("the name's origin is let in");
        let mut again = Phone {
            ws,
            key: phone.key,
            id: phone.id.clone(),
            seq: 100,
        };
        again.send_with_code(None, r#"{"kind":"hello","seq":101,"name":"Test phone"}"#);
        let welcome = again.read().expect("welcomed");
        assert_eq!(welcome["home"].as_str(), Some(home.as_str()));
        phone.send(serde_json::json!({"kind":"ping"}));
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
            p.send(serde_json::json!({"kind":"subscribe","panel":panels::TOOL_SIZE}));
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
