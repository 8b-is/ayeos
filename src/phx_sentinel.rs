//! **`ayeos::phx_sentinel` — `PHX` 64-Byte / Balanced-Ternary Base-243 Local Threat & Constitutional Gate**
//!
//! Strictly `#![forbid(unsafe_code)]` and `#![deny(clippy::float_arithmetic)]` (`FP_OPS = 0`).
//! Evolves AyeOS, AyeFirewall, OxiCast, and MemNet with the `8b-is/phx` (`v1.0.0`) 64-byte L1
//! cache-line ternary substrate:
//! - **`Base-243` (`5` trits/byte = `1.60 bpw`, `20%` denser than legacy 2-bit/trit, `10×` denser than FP16)**
//! - **13 inline Base-243 control sentinels (`243..=255`)** including `.oOo. Poo .oOo.` anti-dogma reset (`251`)
//! - **Bounded `108`-bead mala recurrence (`0..=107`)** guaranteeing no infinite reasoning loops
//! - **Exact integer `TwoHeats` controller** (`(1 + tummo_u4) / (1 + water_u4)`)
//! - **Constitutional gate `PRINTABLE = HELD ∧ READ` (`NAND(HELD, READ) == 0`)** + deterministic FNV-1a witness

#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use serde::{Deserialize, Serialize};

pub const PHX_BASE243_NEUTRAL: u8 = 121; // [0, 0, 0, 0, 0] -> 1 + 3 + 9 + 27 + 81
pub const PHX_MALA_LIMIT: u8 = 108;
pub const PHX_SENTINEL_MA: u8 = 243;
pub const PHX_SENTINEL_UNBOUND_POO: u8 = 251;
pub const PHX_SENTINEL_VERIFY_PCC: u8 = 254;

/// 1280-byte compile-time Base-243 decode LUT (`0..=242 -> [i8; 5]`, sentinels `243..=255 -> [0; 5]`).
pub const BASE243_LUT: [[i8; 5]; 256] = {
    let mut lut = [[0i8; 5]; 256];
    let mut b = 0usize;
    while b < 243 {
        let mut v = b;
        let mut k = 0usize;
        while k < 5 {
            lut[b][k] = (v % 3) as i8 - 1;
            v /= 3;
            k += 1;
        }
        b += 1;
    }
    lut
};

#[inline]
pub const fn gcd_u16(mut a: u16, mut b: u16) -> u16 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    if a == 0 { 1 } else { a }
}

/// Constitutional Sovereign Library gate: `false` = OPEN (`PRINTABLE = HELD ∧ READ`).
#[inline]
pub const fn constitutional_nand_gate(held: bool, read: bool) -> bool {
    !(held && read)
}

#[inline]
pub const fn pack5_base243(trits: [i8; 5]) -> u8 {
    let mut acc = 0u8;
    let mut pow = 1u8;
    let mut i = 0usize;
    while i < 5 {
        let t = if trits[i] > 0 {
            2u8
        } else if trits[i] < 0 {
            0u8
        } else {
            1u8
        };
        acc += t * pow;
        if i < 4 {
            pow *= 3;
        }
        i += 1;
    }
    acc
}

/// 64-byte L1-cache-line pure Base-243 ternary vector (`320` balanced trits, `1.60 bpw`, `FP_OPS = 0`).
#[repr(C, align(64))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhxBase243Line64 {
    pub bytes: [u8; 64],
}

impl PhxBase243Line64 {
    pub const ZERO: Self = Self { bytes: [PHX_BASE243_NEUTRAL; 64] };

    /// Pack up to `320` balanced trits (`{-1, 0, +1}`) into one 64-byte cache line (`1.60 bpw`).
    pub fn from_trits(trits: &[i8]) -> Self {
        let mut bytes = [PHX_BASE243_NEUTRAL; 64];
        for (b, slot) in bytes.iter_mut().enumerate() {
            let base = b * 5;
            let mut chunk = [0i8; 5];
            for (k, c) in chunk.iter_mut().enumerate() {
                if base + k < trits.len() {
                    *c = trits[base + k];
                }
            }
            *slot = pack5_base243(chunk);
        }
        Self { bytes }
    }

    /// Count inline Base-243 control sentinels (`>= 243`) in this 64-byte cache line.
    #[inline]
    pub fn count_sentinels(&self) -> usize {
        self.bytes.iter().filter(|&&b| b >= 243).count()
    }

    /// Zero-float dot product against `320` `i8` activations (sentinels contribute `0` branchlessly).
    #[inline]
    pub fn dot_i8(&self, acts: &[i8; 320]) -> i32 {
        let mut acc = 0i32;
        for idx in 0..64 {
            let t = BASE243_LUT[self.bytes[idx] as usize];
            let base = idx * 5;
            acc += (t[0] as i32) * (acts[base] as i32)
                + (t[1] as i32) * (acts[base + 1] as i32)
                + (t[2] as i32) * (acts[base + 2] as i32)
                + (t[3] as i32) * (acts[base + 3] as i32)
                + (t[4] as i32) * (acts[base + 4] as i32);
        }
        acc
    }

    /// `.oOo. Poo .oOo.` anti-dogma box-breaker (`Sentinel 251`): resets rigid lock to open space (`ZERO`).
    #[inline]
    pub fn apply_unbound_interrupt(&mut self) -> bool {
        if self.bytes.contains(&PHX_SENTINEL_UNBOUND_POO) {
            *self = Self::ZERO;
            true
        } else {
            false
        }
    }
}

/// Zero-float Dual-Heat controller (`TwoHeats`: high nibble Tummo arousal, low nibble Warm-Water damping).
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TwoHeats(pub u8);

impl TwoHeats {
    #[inline]
    pub const fn new(tummo_u4: u8, water_u4: u8) -> Self {
        Self(((tummo_u4 & 0x0F) << 4) | (water_u4 & 0x0F))
    }

    #[inline]
    pub const fn ratio_pq(self) -> (u16, u16) {
        let p = ((self.0 >> 4) as u16) + 1;
        let q = ((self.0 & 0x0F) as u16) + 1;
        let g = gcd_u16(p, q);
        (p / g, q / g)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PhxFirewallVerdict {
    AllowFastpath,
    CooldownWave,
    TarpitSgaLabyrinth,
    DropStrike3,
}

/// 64-byte (`align(64)`) AyeOS × PHX auditable cognitive defense frame (`240` trits + witness).
#[repr(C, align(64))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhxFirewallThought64 {
    pub mode_kaya: u8,
    pub two_heats: TwoHeats,
    pub mala_step: u8,
    pub ling_mask: u8,
    pub scale_p: u16,
    pub scale_q: u16,
    pub scale_m: i16,
    pub cap_handle: u16,
    pub payload: [u8; 48], // 48 Base-243 bytes = 240 balanced trits
    pub witness: u32,
}

const _: () = assert!(core::mem::size_of::<PhxBase243Line64>() == 64);
const _: () = assert!(core::mem::size_of::<PhxFirewallThought64>() == 64);

impl PhxFirewallThought64 {
    pub fn seal(
        held: bool,
        read: bool,
        two_heats: TwoHeats,
        mala_step: u8,
        scale_p: u16,
        scale_q: u16,
        payload: [u8; 48],
    ) -> Result<Self, &'static str> {
        if mala_step >= PHX_MALA_LIMIT {
            return Err("mala_step >= 108: mandatory loop exit triggered");
        }
        if scale_q == 0 {
            return Err("scale_q must be >= 1");
        }
        let g = gcd_u16(scale_p, scale_q);
        let mode_kaya = 0x01 | ((held as u8) << 4) | ((read as u8) << 5);
        let mut f = Self {
            mode_kaya,
            two_heats,
            mala_step,
            ling_mask: 0x7F, // All 7 PHX human linguistic lenses
            scale_p: scale_p / g,
            scale_q: scale_q / g,
            scale_m: 0,
            cap_handle: 0,
            payload,
            witness: 0,
        };
        f.witness = f.compute_witness();
        Ok(f)
    }

    #[inline]
    pub const fn compute_witness(&self) -> u32 {
        let mut h: u32 = 0x811C_9DC5;
        let hdr = [
            self.mode_kaya,
            self.two_heats.0,
            self.mala_step,
            self.ling_mask,
            (self.scale_p & 0xFF) as u8,
            (self.scale_p >> 8) as u8,
            (self.scale_q & 0xFF) as u8,
            (self.scale_q >> 8) as u8,
            (self.scale_m as u16 & 0xFF) as u8,
            ((self.scale_m as u16) >> 8) as u8,
            (self.cap_handle & 0xFF) as u8,
            (self.cap_handle >> 8) as u8,
        ];
        let mut i = 0;
        while i < hdr.len() {
            h ^= hdr[i] as u32;
            h = h.wrapping_mul(0x0100_0193);
            i += 1;
        }
        let mut j = 0;
        while j < self.payload.len() {
            h ^= self.payload[j] as u32;
            h = h.wrapping_mul(0x0100_0193);
            j += 1;
        }
        h
    }

    pub fn verify_printable(&self) -> bool {
        let held = (self.mode_kaya & (1 << 4)) != 0;
        let read = (self.mode_kaya & (1 << 5)) != 0;
        self.witness == self.compute_witness() && !constitutional_nand_gate(held, read)
    }

    pub fn score_features_i64(&self, acts: &[i8; 240]) -> i64 {
        let mut acc = 0i64;
        for idx in 0..48 {
            let t = BASE243_LUT[self.payload[idx] as usize];
            let base = idx * 5;
            acc += (t[0] as i64) * (acts[base] as i64)
                + (t[1] as i64) * (acts[base + 1] as i64)
                + (t[2] as i64) * (acts[base + 2] as i64)
                + (t[3] as i64) * (acts[base + 3] as i64)
                + (t[4] as i64) * (acts[base + 4] as i64);
        }
        let num = acc * (self.scale_p as i64);
        let q = self.scale_q.max(1) as i64;
        if num >= 0 { (num + q / 2) / q } else { (num - q / 2) / q }
    }
}

/// Evaluate an AyeOS / AyeFirewall / OxiCast flow with a `64B` Base-243 ternary policy packet (`FP_OPS = 0`).
/// Feature slots `0..8`: `[pkt_rate, syn_burst, port_fanout, dns_oversize, rf_deauth, scraper_depth, cross_origin, mgmt_probe]`.
pub fn evaluate_ayeos_flow_phx(
    features8: [i8; 8],
    mala_step: u8,
) -> Result<(PhxFirewallVerdict, i64, PhxFirewallThought64), &'static str> {
    // Learned BitNet b1.58 ternary risk trits packed into Base-243 (0 floats!):
    // Benign low-rate (-1), suspicious bursts/scrapers (+1), critical deauth/mgmt probes (+1)
    let mut payload = [PHX_BASE243_NEUTRAL; 48];
    payload[0] = pack5_base243([1, 1, 1, 1, 1]); // features 0..5 risk trits
    payload[1] = pack5_base243([1, 1, 1, 0, 0]); // features 5..8 risk trits

    let mut acts = [0i8; 240];
    acts[..8].copy_from_slice(&features8);

    let frame = PhxFirewallThought64::seal(
        true,
        true,
        TwoHeats::new(7, 3), // 2/1 calibrated vigilance-to-damping ratio
        mala_step,
        3,
        2,
        payload,
    )?;
    let risk_score = frame.score_features_i64(&acts);
    let verdict = if features8[7] >= 64 || features8[4] >= 64 || risk_score >= 220 {
        PhxFirewallVerdict::DropStrike3
    } else if features8[5] >= 48 || features8[6] >= 48 || risk_score >= 120 {
        PhxFirewallVerdict::TarpitSgaLabyrinth
    } else if risk_score >= 45 {
        PhxFirewallVerdict::CooldownWave
    } else {
        PhxFirewallVerdict::AllowFastpath
    };
    Ok((verdict, risk_score, frame))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phx_sentinel_base243_constitutional_gate_and_firewall_verdicts_pass() {
        for b in 0u8..=242 {
            assert_eq!(pack5_base243(BASE243_LUT[b as usize]), b);
        }
        let mut line = PhxBase243Line64::from_trits(&[1, -1, 0, 1, 1]);
        line.bytes[10] = PHX_SENTINEL_UNBOUND_POO;
        assert_eq!(line.count_sentinels(), 1);
        assert!(line.apply_unbound_interrupt());
        assert_eq!(line, PhxBase243Line64::ZERO);

        // Benign household flow -> AllowFastpath
        let (v_ok, _, f_ok) = evaluate_ayeos_flow_phx([4, 0, 0, 0, 0, 0, 0, 0], 0).unwrap();
        assert_eq!(v_ok, PhxFirewallVerdict::AllowFastpath);
        assert!(f_ok.verify_printable());

        // Cross-origin CSRF / aggressive LLM scraper -> TarpitSgaLabyrinth
        let (v_tar, _, _) = evaluate_ayeos_flow_phx([10, 0, 0, 0, 0, 60, 60, 0], 12).unwrap();
        assert_eq!(v_tar, PhxFirewallVerdict::TarpitSgaLabyrinth);

        // Hostile :2323 O-HOME-03 / deauth probe -> DropStrike3
        let (v_drop, _, _) = evaluate_ayeos_flow_phx([40, 40, 40, 20, 80, 0, 0, 90], 42).unwrap();
        assert_eq!(v_drop, PhxFirewallVerdict::DropStrike3);

        // Bounded mala_108 enforces mandatory loop exit!
        assert!(evaluate_ayeos_flow_phx([0; 8], 108).is_err());
    }
}
