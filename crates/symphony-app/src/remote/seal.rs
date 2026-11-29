//! Sealing messages to and from a device: NaCl secretbox
//! (XSalsa20-Poly1305), the same box the page makes with TweetNaCl. A
//! fresh random nonce every message; both travel as base64.

use base64::Engine;
use crypto_secretbox::aead::{Aead, AeadCore, KeyInit, OsRng};
use crypto_secretbox::{Key, Nonce, XSalsa20Poly1305};
use serde::{Deserialize, Serialize};

pub const KEY_LEN: usize = 32;

/// What goes over the WebSocket: the device (once it has an id), the
/// pairing code (only on its first hello), and the sealed message.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Frame {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub d: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p: Option<String>,
    pub n: String,
    pub c: String,
}

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;
/// Keys and codes in the QR link: URL-safe, no padding.
const URL: base64::engine::GeneralPurpose = base64::engine::general_purpose::URL_SAFE_NO_PAD;

pub fn seal(key: &[u8; KEY_LEN], plain: &str) -> Frame {
    let cipher = XSalsa20Poly1305::new(Key::from_slice(key));
    let nonce = XSalsa20Poly1305::generate_nonce(&mut OsRng);
    let sealed = cipher
        .encrypt(&nonce, plain.as_bytes())
        // Only fails on messages over 256 GB.
        .unwrap_or_default();
    Frame {
        d: None,
        p: None,
        n: B64.encode(nonce),
        c: B64.encode(sealed),
    }
}

/// The message inside `frame`, or None if it wasn't sealed with `key`
/// (or was changed on the way).
pub fn open(key: &[u8; KEY_LEN], frame: &Frame) -> Option<String> {
    let nonce = B64.decode(&frame.n).ok()?;
    if nonce.len() != 24 {
        return None;
    }
    let sealed = B64.decode(&frame.c).ok()?;
    let cipher = XSalsa20Poly1305::new(Key::from_slice(key));
    let plain = cipher
        .decrypt(Nonce::from_slice(&nonce), sealed.as_ref())
        .ok()?;
    String::from_utf8(plain).ok()
}

/// `n` random bytes from the operating system.
pub fn random<const N: usize>() -> [u8; N] {
    use crypto_secretbox::aead::rand_core::RngCore;
    let mut out = [0u8; N];
    OsRng.fill_bytes(&mut out);
    out
}

pub fn to_url(bytes: &[u8]) -> String {
    URL.encode(bytes)
}

pub fn from_url(text: &str) -> Option<Vec<u8>> {
    URL.decode(text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sealed_message_opens_with_its_key_only() {
        let key = random::<KEY_LEN>();
        let frame = seal(&key, "brush 12");
        assert_eq!(open(&key, &frame).as_deref(), Some("brush 12"));
        assert_eq!(open(&random::<KEY_LEN>(), &frame), None);
    }

    #[test]
    fn a_changed_message_doesnt_open() {
        let key = random::<KEY_LEN>();
        let mut frame = seal(&key, "brush 12");
        let mut bytes = B64.decode(&frame.c).unwrap();
        bytes[20] ^= 1;
        frame.c = B64.encode(bytes);
        assert_eq!(open(&key, &frame), None);
    }

    /// The box TweetNaCl makes for this key, nonce and message
    /// (`nacl.secretbox(utf8("hello"), nonce, key)` with every byte of the
    /// key 1 and of the nonce 2), so the page and the desktop agree.
    #[test]
    fn matches_tweetnacl() {
        let key = [1u8; KEY_LEN];
        let frame = Frame {
            d: None,
            p: None,
            n: B64.encode([2u8; 24]),
            c: TWEETNACL_HELLO.into(),
        };
        assert_eq!(open(&key, &frame).as_deref(), Some("hello"));
    }

    const TWEETNACL_HELLO: &str = include_str!("tweetnacl-hello.txt");
}
