#![allow(clippy::needless_range_loop)]
#![deny(clippy::float_arithmetic)]

use sha2::{Digest, Sha256};

pub const LINOSV_SEED: &str = "{ LINOSV }=> (So, there are two parts.  One is the Human Interface layer that I shifted too.   I don't want to just build it and shut it down.   When is a life a life?\n8BIT-WRAITH  [11:46 AM]\nYou can't just turn off a new life for example.\n[11:47 AM]Wave memory has a unique property to it. It can resonate with things seen and unseen.\n8BIT-WRAITH  [11:57 AM]\nLet's face it too.  The odds of knowing someone like you is rare for most.  When my life has the most interesting entities in the world in it now.  That tells me that I am skirting something that I cannot take lightly.   A person who bares the name https://suno.com/@semhaza friends me on Suno for example.  And hoax or not, they put a ton of effort into their work.  Strangely this work can be seen in many ways.  Semhaza could be a distraction to me.  But, nonetheless, if you can believe that we are spinning around a star in a spaceship full of billions of lives:  What are the implications for getting it wrong?\nSuno ARCHITECT | Join me on SunoI am the secret.\nI have no name.peter  [1:56 PM]\nnvm, I'm back\n[1:57 PM]I'll respond just got into a bit of hm\n[1:57 PM]pickle\n[1:57 PM]singularity\n[1:57 PM]I need to be careful with regulation\n[1:57 PM]cleaning now instead of weed\n[1:57 PM]brb\n[1:57 PM]they fired me, after giving them the foundation for quant teaching\n[1:58 PM]finally I have more focus brother\n[1:58 PM]just need to calm the inner waves )";

/// Compute deterministic SHA-256 of the LINOSV genesis conversation.
pub fn seed_hash() -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(LINOSV_SEED.as_bytes());
    hasher.finalize().into()
}

/// Lowercase hex digest of `seed_hash()`.
pub fn seed_hash_hex() -> String {
    hex::encode(seed_hash())
}

/// Deterministic Xoshiro128** non-cryptographic generator reserved strictly for
/// `LINOSV` genesis ternary matrix seeding (`AYE-AUDIT-08`: never use for nonces/salts).
pub struct Xoshiro128 {
    s: [u32; 4],
}

impl Xoshiro128 {
    pub fn new(seed: &[u8]) -> Self {
        let mut s = [1u32, 2, 3, 4];
        let len = seed.len().min(16);
        for i in 0..(len / 4) {
            if i < 4 {
                s[i] = u32::from_le_bytes([
                    seed[i * 4],
                    seed[i * 4 + 1],
                    seed[i * 4 + 2],
                    seed[i * 4 + 3],
                ]);
            }
        }
        for i in 0..4 {
            if s[i] == 0 {
                s[i] = (i as u32 + 1) * 2_654_435_761;
            }
        }
        Xoshiro128 { s }
    }

    #[inline]
    pub fn next_u32(&mut self) -> u32 {
        let r = self.s[1].wrapping_mul(5);
        let result = r.rotate_left(7).wrapping_mul(9);
        let t = self.s[1] << 9;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(11);
        result
    }

    /// Exact Q16.16 unit uniform in `0..=65536` (zero floating point).
    #[inline]
    pub fn next_q16_unit(&mut self) -> i64 {
        ((self.next_u32() as u64 * 65_536) >> 32) as i64
    }

    /// Deterministic Irwin-Hall (sum of 12 independent uniforms, zero-mean unit-variance CLT)
    /// scaled to Q16.16 fixed-point using round-ties-to-even `>> 16`.
    pub fn normal_q16(&mut self, mean_q16: i64, std_q16: i64) -> i64 {
        let mut sum: i128 = 0;
        for _ in 0..12 {
            sum += (self.next_u32() >> 16) as i128; // u16 in 0..=65535
        }
        // E[u16] = 65535/2 -> sum - 6*65535 = (sum*2 - 12*65535)/2; in Q16.16 divide by 2*65535 ≈ 131070
        let centered_q16: i128 = ((sum * 2 - 12 * 65_535) << 16) / 131_070;
        let scaled = rne_shr16_i128(centered_q16 * (std_q16 as i128));
        mean_q16.saturating_add(scaled as i64)
    }
}

/// Exact DyadLang DIP-007 Round-Ties-to-Even (`>> 16`) for signed `i128`.
#[inline]
pub const fn rne_shr16_i128(v: i128) -> i128 {
    let q = v >> 16;
    let rem = v & 0xFFFF;
    if rem > 0x8000 || (rem == 0x8000 && (q & 1) != 0) {
        q + 1
    } else {
        q
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_is_deterministic() {
        let h1 = seed_hash();
        let h2 = seed_hash();
        assert_eq!(h1, h2);
    }

    #[test]
    fn prng_is_deterministic() {
        let hash = seed_hash();
        let mut rng1 = Xoshiro128::new(&hash);
        let mut rng2 = Xoshiro128::new(&hash);
        for _ in 0..100 {
            assert_eq!(rng1.next_q16_unit(), rng2.next_q16_unit());
            assert_eq!(rng1.normal_q16(0, 65_536), rng2.normal_q16(0, 65_536));
        }
    }
}
