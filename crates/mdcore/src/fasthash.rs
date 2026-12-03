//! A fast hash for the layout caches (block and paragraph contents, their keys). Not
//! cryptographic and not meant for input chosen to collide; 8 bytes per step and murmur3's final
//! mix. The standard library's SipHash took a third of a caret move's time in a long document
//! (every block's text is hashed into its cache key).

use std::hash::{BuildHasherDefault, Hasher};

const K: u64 = 0x9E37_79B9_7F4A_7C15;

#[derive(Default, Clone, Copy)]
pub struct FastHasher(u64);

impl FastHasher {
    #[inline]
    fn mix(&mut self, w: u64) {
        self.0 = (self.0 ^ w).wrapping_mul(K).rotate_left(31);
    }
}

impl Hasher for FastHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for c in &mut chunks {
            self.mix(u64::from_le_bytes(c.try_into().expect("8 bytes")));
        }
        let rest = chunks.remainder();
        let mut last = [0u8; 8];
        last[..rest.len()].copy_from_slice(rest);
        self.mix(u64::from_le_bytes(last) ^ ((bytes.len() as u64) << 56));
    }

    #[inline]
    fn write_u8(&mut self, n: u8) {
        self.mix(n as u64 | 0x100);
    }

    #[inline]
    fn write_u32(&mut self, n: u32) {
        self.mix(n as u64 | 0x1_0000_0000);
    }

    #[inline]
    fn write_u64(&mut self, n: u64) {
        self.mix(n);
    }

    #[inline]
    fn write_usize(&mut self, n: usize) {
        self.mix(n as u64);
    }

    #[inline]
    fn finish(&self) -> u64 {
        // murmur3 fmix64.
        let mut h = self.0;
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^= h >> 33;
        h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        h ^ (h >> 33)
    }
}

/// For hash maps keyed by such hashes.
pub type FastBuild = BuildHasherDefault<FastHasher>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::hash::Hash;

    fn h<T: Hash + ?Sized>(t: &T) -> u64 {
        let mut s = FastHasher::default();
        t.hash(&mut s);
        s.finish()
    }

    #[test]
    fn different_texts_hash_apart() {
        // Near misses: one character, one byte, trailing zeros, order.
        let mut seen = HashSet::new();
        let base = "第一段的文字，后面还有 English words 和数字 12345。";
        for i in 0..base.len() {
            if base.is_char_boundary(i) {
                assert!(seen.insert(h(&base[..i])), "prefix {i}");
            }
        }
        assert_ne!(h("ab"), h("ba"));
        assert_ne!(h("a\0"), h("a"));
        assert_ne!(h(&(1u32, 2u32)), h(&(2u32, 1u32)));
        assert_ne!(h("x"), h(&'x'));
    }
}
