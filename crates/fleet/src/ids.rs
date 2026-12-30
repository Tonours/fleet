//! Random bytes, ULIDs and UUIDs.

use std::collections::hash_map::RandomState;
use std::fs::File;
use std::hash::{BuildHasher, Hasher};
use std::io::Read;

const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// 16 random bytes from the OS.
pub fn random_bytes() -> [u8; 16] {
    let mut bytes = [0u8; 16];
    if File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .is_ok()
    {
        return bytes;
    }
    // No /dev/urandom: RandomState is seeded from the OS per instance.
    for chunk in bytes.chunks_mut(8) {
        let hash = RandomState::new().build_hasher().finish().to_le_bytes();
        chunk.copy_from_slice(&hash[..chunk.len()]);
    }
    bytes
}

/// Whether `text` can be an identifier that another service gave: up to `longest` printable ASCII characters without a
/// space, so that it goes as it is in a line, a header or an address.
pub(crate) fn is_opaque(text: &str, longest: usize) -> bool {
    (1..=longest).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_graphic())
}

/// A ULID for the instant `now` (ms since the epoch): 10 time characters,
/// 16 random ones.
pub fn ulid(now: i64) -> String {
    let mut time = [b'0'; 10];
    let mut rest = now.max(0);
    for slot in time.iter_mut().rev() {
        *slot = CROCKFORD[(rest % 32) as usize];
        rest /= 32;
    }
    let mut text = String::from_utf8_lossy(&time).into_owned();
    for byte in random_bytes() {
        text.push(CROCKFORD[(byte % 32) as usize] as char);
    }
    text
}

/// `crypto.randomUUID()`: a version 4 UUID in lowercase hex.
pub fn uuid_v4() -> String {
    let mut bytes = random_bytes();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}
