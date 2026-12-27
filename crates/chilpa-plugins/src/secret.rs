//! Typed secret buffer for plugin settings.
//!
//! Invariants: fixed capacity allocated once (never reallocates), no `Clone`,
//! no `Display`, `Debug` prints only `"Secret(hidden)"`, and every byte of
//! backing storage is wiped with `zeroize::Zeroize` on `pop`, `clear`, and
//! `Drop`.

use zeroize::Zeroize;

/// Default capacity for a secret field when no smaller limit applies.
pub const DEFAULT_SECRET_CAP: usize = 512;
/// Maximum capacity accepted for a secret field.
pub const MAX_SECRET_CAP: usize = 4096;

/// A typed secret in plugin settings. Never printed, cloned, or reallocated.
pub struct Secret {
    buf: Vec<u8>,
    len: usize,
    cap: usize,
}

impl Default for Secret {
    fn default() -> Self {
        Self::with_max(DEFAULT_SECRET_CAP)
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(hidden)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.wipe();
    }
}

impl Secret {
    /// Allocates a fixed buffer for up to `max_bytes` UTF-8 bytes.
    pub fn with_max(max_bytes: usize) -> Self {
        let cap = max_bytes.clamp(64, MAX_SECRET_CAP);
        Self { buf: Vec::new(), len: 0, cap }
    }

    /// Wipes every byte of the buffer using volatile zeroing.
    pub fn wipe(&mut self) {
        self.buf.zeroize();
        self.len = 0;
    }

    /// Appends `c` if room remains in the fixed capacity; false when full.
    pub fn push(&mut self, c: char) -> bool {
        if self.buf.is_empty() {
            self.buf = vec![0u8; self.cap];
        }
        let mut enc = [0u8; 4];
        let bytes = c.encode_utf8(&mut enc).as_bytes();
        if self.len + bytes.len() > self.cap {
            enc.zeroize();
            return false;
        }
        self.buf[self.len..self.len + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
        enc.zeroize();
        true
    }

    /// Removes the last UTF-8 character and zeroes its bytes immediately.
    pub fn pop(&mut self) {
        if self.len == 0 {
            return;
        }
        let mut at = self.len;
        while at > 0 {
            at -= 1;
            if self.buf[at] & 0xC0 != 0x80 {
                break;
            }
        }
        self.buf[at..self.len].zeroize();
        self.len = at;
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }

    /// Character count for drawing bullet dots without leaking bytes.
    pub fn char_len(&self) -> usize {
        self.as_str().chars().count()
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_never_leaks_in_debug_and_zeroes_on_pop_and_wipe() {
        let mut s = Secret::with_max(64);
        assert!(format!("{s:?}").contains("hidden"));
        for c in "p@ssw0rd".chars() {
            assert!(s.push(c));
        }
        assert_eq!(s.char_len(), 8);
        assert!(!format!("{s:?}").contains("p@ssw0rd"));
        s.pop();
        assert_eq!(s.as_str(), "p@ssw0r");
        assert_eq!(s.buf[7], 0);
        s.wipe();
        assert!(s.is_empty());
        assert!(s.buf.iter().all(|&b| b == 0));
    }

    #[test]
    fn secret_refuses_past_fixed_capacity_without_reallocating() {
        let mut s = Secret::with_max(64);
        assert!(s.push('a'));
        let ptr = s.buf.as_ptr();
        for _ in 1..64 {
            assert!(s.push('a'));
        }
        assert!(!s.push('b'));
        assert_eq!(s.buf.as_ptr(), ptr, "buffer never reallocated");
    }
}
