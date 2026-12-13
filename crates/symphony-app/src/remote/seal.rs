//! Sealing messages to and from a device: NaCl secretbox
//! (XSalsa20-Poly1305), the same box the page makes with TweetNaCl. A
//! fresh random nonce every message; both travel as base64.

use base64::Engine;
use crypto_secretbox::aead::{Aead, AeadCore, KeyInit, OsRng};
use crypto_secretbox::{Key, Nonce, XSalsa20Poly1305};
use serde::{Deserialize, Serialize};

pub const KEY_LEN: usize = 32;

/// What goes over the WebSocket: the device (once it has an id), the
/// pairing code (only on its first hello), and the sealed message. A
/// device pairing by typed code opens with its public key alone (`x`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Frame {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub d: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<String>,
    #[serde(default)]
    pub n: String,
    #[serde(default)]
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
        n: B64.encode(nonce),
        c: B64.encode(sealed),
        ..Frame::default()
    }
}

/// Pairing by typed code: each side makes a key pair and sends the public
/// half; both then work out the same key, which nobody listening can. The
/// six digits travel inside it, sealed, proving the device is the artist's.
pub fn key_pair() -> (x25519_dalek::EphemeralSecret, [u8; 32]) {
    let secret = x25519_dalek::EphemeralSecret::random_from_rng(OsRng);
    let public = x25519_dalek::PublicKey::from(&secret).to_bytes();
    (secret, public)
}

/// The shared key: SHA-512 of a label, the X25519 result and both public
/// keys (the device's first), cut to 32 bytes. The page's `agree` in
/// app.js makes the same with TweetNaCl. None for a key that would make
/// the result predictable.
pub fn agree(
    secret: x25519_dalek::EphemeralSecret,
    ours: &[u8; 32],
    device: &[u8],
) -> Option<[u8; KEY_LEN]> {
    let device: [u8; 32] = device.try_into().ok()?;
    let shared = secret.diffie_hellman(&x25519_dalek::PublicKey::from(device));
    if !shared.was_contributory() {
        return None;
    }
    Some(derive(shared.as_bytes(), &device, ours))
}

pub(super) fn derive(shared: &[u8; 32], device: &[u8; 32], ours: &[u8; 32]) -> [u8; KEY_LEN] {
    use sha2::{Digest, Sha512};
    let hash = Sha512::new()
        .chain_update(b"symphony pairing")
        .chain_update(shared)
        .chain_update(device)
        .chain_update(ours)
        .finalize();
    let mut key = [0u8; KEY_LEN];
    key.copy_from_slice(&hash[..KEY_LEN]);
    key
}

pub fn to_b64(bytes: &[u8]) -> String {
    B64.encode(bytes)
}

pub fn from_b64(text: &str) -> Option<Vec<u8>> {
    B64.decode(text).ok()
}

/// A typed pairing code: six digits, evenly drawn.
pub fn digits() -> String {
    loop {
        let n = u32::from_le_bytes(random::<4>());
        // Skip the top sliver, so every code is as likely.
        if n < u32::MAX - u32::MAX % 1_000_000 {
            return format!("{:06}", n % 1_000_000);
        }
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
            n: B64.encode([2u8; 24]),
            c: TWEETNACL_HELLO.into(),
            ..Frame::default()
        };
        assert_eq!(open(&key, &frame).as_deref(), Some("hello"));
    }

    const TWEETNACL_HELLO: &str = include_str!("tweetnacl-hello.txt");

    #[test]
    fn both_sides_agree_on_the_pairing_key() {
        let (device, device_public) = key_pair();
        let (ours, our_public) = key_pair();
        let shared = device.diffie_hellman(&x25519_dalek::PublicKey::from(our_public));
        let theirs = derive(shared.as_bytes(), &device_public, &our_public);
        assert_eq!(agree(ours, &our_public, &device_public), Some(theirs));
    }

    #[test]
    fn a_key_of_zeros_is_refused() {
        let (ours, our_public) = key_pair();
        assert_eq!(agree(ours, &our_public, &[0u8; 32]), None);
    }

    /// What the page's `agree` makes with TweetNaCl from a shared secret of
    /// 3s, a device key of 4s and ours of 5s: `nacl.hash(label + shared +
    /// device + ours)`, first 32 bytes.
    #[test]
    fn the_pairing_key_matches_tweetnacl() {
        let key = derive(&[3; 32], &[4; 32], &[5; 32]);
        assert_eq!(B64.encode(key), TWEETNACL_PAIRING.trim());
    }

    const TWEETNACL_PAIRING: &str = include_str!("tweetnacl-pairing.txt");

    #[test]
    fn codes_are_six_digits() {
        for _ in 0..50 {
            let code = digits();
            assert!(code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()));
        }
    }
}
