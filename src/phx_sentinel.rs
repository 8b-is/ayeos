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

use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

pub const PHX_BASE243_NEUTRAL: u8 = 121; // [0, 0, 0, 0, 0] -> 1 + 3 + 9 + 27 + 81
pub const PHX_MALA_LIMIT: u8 = 108;
pub const PHX_SENTINEL_MA: u8 = 243;
pub const PHX_SENTINEL_UNBOUND_POO: u8 = 251;
pub const PHX_SENTINEL_VERIFY_PCC: u8 = 254;

/// Zero-authority capability bits (`AYETLM01` bare-metal invariant: all four MUST be `0`).
pub const CAP_SHELL: u32 = 1 << 0;
pub const CAP_NET_EGRESS: u32 = 1 << 1;
pub const CAP_LEDGER_SIGN: u32 = 1 << 2;
pub const CAP_FIREWALL_MUTATE: u32 = 1 << 3;
pub const FORBIDDEN_AUTHORITY_MASK: u32 =
    CAP_SHELL | CAP_NET_EGRESS | CAP_LEDGER_SIGN | CAP_FIREWALL_MUTATE;

/// Magic header for signed bare-metal `.ospop` Base-243 distilled classifier manifests.
pub const PHX_OSPOP_MAGIC: [u8; 8] = *b"PHXOSPOP";
pub const PHX_OSPOP_VERSION: u16 = 1;
/// C64-static bare-metal budget: 4 verdict classes × 4 L1 lines (64B) = 1,024 B Base-243 weights (5,120 trits).
pub const PHX_C64_CLASSES: usize = 4;
pub const PHX_C64_LINES_PER_CLASS: usize = 4;
pub const PHX_C64_MAX_LINES: usize = PHX_C64_CLASSES * PHX_C64_LINES_PER_CLASS;
pub const PHX_C64_RAW_SLAB_BYTES: usize = PHX_C64_MAX_LINES * 64;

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

// ==============================================================================
// 🛡️ Signed Zero-Authority C64-Static `.ospop` Base-243 Distilled Head Loader
// ==============================================================================
// Bare-metal AyeFire / AyeOS invariants:
// 1. Zero-authority (`AYETLM01`): `CAP_SHELL | CAP_NET_EGRESS | CAP_LEDGER_SIGN | CAP_FIREWALL_MUTATE == 0`.
//    Classifier computes integer scores & BLAKE3 telemetry only; NEVER mutates firewall rules.
// 2. C64 static memory budget: `#![forbid(unsafe_code)]`, `#![deny(clippy::float_arithmetic)]`,
//    fixed static buffers (`<= 2 KiB` L1-resident Base-243 slab), zero heap allocations during scoring.
// 3. Signed weight manifest: strict Ed25519 signature + monotonic `seq` floor + BLAKE3 slab digest.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhxOspopError {
    BadMagicOrVersion,
    NonZeroAuthorityMask(u32),
    RollbackSeq { got: u64, floor: u64 },
    InvalidScaleDenominator,
    SlabDigestMismatch,
    InvalidEd25519Key,
    InvalidEd25519Signature,
    MalaLoopExitTriggered,
}

/// Signed `PHXOSPOP` v1 manifest gating any `.ospop` Base-243 distilled head entering the kernel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhxOspopManifestV1 {
    pub magic: [u8; 8],
    pub version: u16,
    pub authority_mask: u32,
    pub seq: u64,
    pub model_id_hash: [u8; 32],
    pub class_scale_p: [u16; PHX_C64_CLASSES],
    pub class_scale_q: [u16; PHX_C64_CLASSES],
    pub class_bias_i32: [i32; PHX_C64_CLASSES],
    pub slab_blake3: [u8; 32],
    pub ed25519_sig: [u8; 64],
}

impl PhxOspopManifestV1 {
    /// Canonical domain-separated signing digest (exact integer / byte serialization, zero floats).
    pub fn canonical_signing_digest(&self) -> [u8; 32] {
        let mut h = blake3::Hasher::new();
        h.update(b"ayeos::phx::ospop::manifest::v1\0");
        h.update(&self.magic);
        h.update(&self.version.to_le_bytes());
        h.update(&self.authority_mask.to_le_bytes());
        h.update(&self.seq.to_le_bytes());
        h.update(&self.model_id_hash);
        for p in self.class_scale_p {
            h.update(&p.to_le_bytes());
        }
        for q in self.class_scale_q {
            h.update(&q.to_le_bytes());
        }
        for b in self.class_bias_i32 {
            h.update(&b.to_le_bytes());
        }
        h.update(&self.slab_blake3);
        *h.finalize().as_bytes()
    }
}

/// Fixed-size C64-budget L1-resident Base-243 distilled classifier slab (`1,024 B` weights = `5,120` trits).
#[repr(C, align(64))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhxC64OspopSlab {
    pub lines: [PhxBase243Line64; PHX_C64_MAX_LINES],
    pub class_scale_p: [u16; PHX_C64_CLASSES],
    pub class_scale_q: [u16; PHX_C64_CLASSES],
    pub class_bias_i32: [i32; PHX_C64_CLASSES],
    pub seq: u64,
    pub model_id_hash: [u8; 32],
    pub slab_blake3: [u8; 32],
}

const _: () = assert!(core::mem::size_of::<PhxC64OspopSlab>() <= 2048);

/// Domain-separated BLAKE3 digest of a raw `1,024`-byte Base-243 `.ospop` C64 weight slab.
pub fn compute_ospop_slab_blake3(raw_slab: &[u8; PHX_C64_RAW_SLAB_BYTES]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"ayeos::phx::ospop::slab::v1\0");
    h.update(raw_slab);
    *h.finalize().as_bytes()
}

/// Immutable, BLAKE3-witnessed telemetry output from a zero-authority `PhxC64DistilledHead`.
/// Contains advisory scores only — zero capability to mutate firewall rules or open egress.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhxTelemetryScore {
    pub advisory_verdict: PhxFirewallVerdict,
    pub class_logits: [i64; PHX_C64_CLASSES],
    pub model_seq: u64,
    pub authority_bits: u32,
    pub fp_ops: u32,
    pub telemetry_blake3: [u8; 32],
}

/// Stateful, fail-closed bare-metal `.ospop` Base-243 verifier & L1-resident classifier slot.
#[derive(Clone, Copy, Debug)]
pub struct PhxC64OspopLoader {
    pub trusted_pubkey: [u8; 32],
    pub last_verified_seq: u64,
    pub active_slab: Option<PhxC64OspopSlab>,
}

impl PhxC64OspopLoader {
    pub const fn new(trusted_pubkey: [u8; 32]) -> Self {
        Self {
            trusted_pubkey,
            last_verified_seq: 0,
            active_slab: None,
        }
    }

    /// Fail-closed load of a signed `.ospop` Base-243 C64 distilled slab:
    /// 1. Magic/version check (`PHXOSPOP` v1)
    /// 2. Zero-authority enforcement (`authority_mask == 0`, all 4 `AYETLM01` bits zero)
    /// 3. Strict monotonic sequence floor (`seq > last_verified_seq`)
    /// 4. Exact rational scale guard (`class_scale_q[c] >= 1`)
    /// 5. Domain-separated BLAKE3 slab integrity match
    /// 6. Strict RFC 8032 Ed25519 signature verification (`verify_strict`, blocks malleable sigs)
    pub fn verify_and_load(
        &mut self,
        manifest: &PhxOspopManifestV1,
        raw_slab: &[u8; PHX_C64_RAW_SLAB_BYTES],
    ) -> Result<(), PhxOspopError> {
        if manifest.magic != PHX_OSPOP_MAGIC || manifest.version != PHX_OSPOP_VERSION {
            return Err(PhxOspopError::BadMagicOrVersion);
        }
        if manifest.authority_mask != 0
            || (manifest.authority_mask & FORBIDDEN_AUTHORITY_MASK) != 0
        {
            return Err(PhxOspopError::NonZeroAuthorityMask(manifest.authority_mask));
        }
        if manifest.seq <= self.last_verified_seq {
            return Err(PhxOspopError::RollbackSeq {
                got: manifest.seq,
                floor: self.last_verified_seq,
            });
        }
        for q in manifest.class_scale_q {
            if q == 0 {
                return Err(PhxOspopError::InvalidScaleDenominator);
            }
        }
        let actual_digest = compute_ospop_slab_blake3(raw_slab);
        if actual_digest != manifest.slab_blake3 {
            return Err(PhxOspopError::SlabDigestMismatch);
        }

        let vk = VerifyingKey::from_bytes(&self.trusted_pubkey)
            .map_err(|_| PhxOspopError::InvalidEd25519Key)?;
        let sig = Signature::from_bytes(&manifest.ed25519_sig);
        let digest = manifest.canonical_signing_digest();
        vk.verify_strict(&digest, &sig)
            .map_err(|_| PhxOspopError::InvalidEd25519Signature)?;

        let mut lines = [PhxBase243Line64::ZERO; PHX_C64_MAX_LINES];
        for (i, line) in lines.iter_mut().enumerate() {
            let start = i * 64;
            line.bytes.copy_from_slice(&raw_slab[start..start + 64]);
        }

        self.last_verified_seq = manifest.seq;
        self.active_slab = Some(PhxC64OspopSlab {
            lines,
            class_scale_p: manifest.class_scale_p,
            class_scale_q: manifest.class_scale_q,
            class_bias_i32: manifest.class_bias_i32,
            seq: manifest.seq,
            model_id_hash: manifest.model_id_hash,
            slab_blake3: actual_digest,
        });
        Ok(())
    }

    /// Score a `320`-feature `i8` flow vector strictly in L1 static memory (`0` heap allocs, `0` floats).
    /// Emits a BLAKE3-witnessed advisory telemetry struct (`authority_bits == 0`).
    pub fn score_flow_telemetry(
        &self,
        features320: &[i8; 320],
        mala_step: u8,
    ) -> Result<PhxTelemetryScore, PhxOspopError> {
        if mala_step >= PHX_MALA_LIMIT {
            return Err(PhxOspopError::MalaLoopExitTriggered);
        }
        let Some(slab) = self.active_slab else {
            return Err(PhxOspopError::SlabDigestMismatch);
        };

        let mut logits = [0i64; PHX_C64_CLASSES];
        for (cls, logit) in logits.iter_mut().enumerate() {
            let mut sum = 0i64;
            let row_base = cls * PHX_C64_LINES_PER_CLASS;
            for offset in 0..PHX_C64_LINES_PER_CLASS {
                sum += slab.lines[row_base + offset].dot_i8(features320) as i64;
            }
            let p = slab.class_scale_p[cls] as i64;
            let q = slab.class_scale_q[cls].max(1) as i64;
            let scaled = if sum * p >= 0 {
                (sum * p + q / 2) / q
            } else {
                (sum * p - q / 2) / q
            };
            *logit = scaled.saturating_add(slab.class_bias_i32[cls] as i64);
        }

        let mut best_idx = 0usize;
        for idx in 1..PHX_C64_CLASSES {
            if logits[idx] > logits[best_idx] {
                best_idx = idx;
            }
        }
        let advisory_verdict = match best_idx {
            0 => PhxFirewallVerdict::AllowFastpath,
            1 => PhxFirewallVerdict::CooldownWave,
            2 => PhxFirewallVerdict::TarpitSgaLabyrinth,
            _ => PhxFirewallVerdict::DropStrike3,
        };

        let mut h = blake3::Hasher::new();
        h.update(b"ayeos::phx::ospop::telemetry::v1\0");
        h.update(&slab.seq.to_le_bytes());
        h.update(&slab.slab_blake3);
        h.update(&[mala_step, best_idx as u8]);
        for l in logits {
            h.update(&l.to_le_bytes());
        }
        let telemetry_blake3 = *h.finalize().as_bytes();

        Ok(PhxTelemetryScore {
            advisory_verdict,
            class_logits: logits,
            model_seq: slab.seq,
            authority_bits: 0,
            fp_ops: 0,
            telemetry_blake3,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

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

    #[test]
    fn phx_ospop_c64_loader_enforces_ed25519_zero_authority_and_monotonic_seq() {
        let sk = SigningKey::from_bytes(&[0x42u8; 32]);
        let pk_bytes = sk.verifying_key().to_bytes();
        let mut loader = PhxC64OspopLoader::new(pk_bytes);

        // Build a 1,024-byte Base-243 slab: class 0 favours feature[0], class 3 favours feature[7]
        let mut raw_slab = [PHX_BASE243_NEUTRAL; PHX_C64_RAW_SLAB_BYTES];
        // Class 0, line 0 (byte 0..64): positive weight on feature 0
        raw_slab[0] = pack5_base243([1, 0, 0, 0, 0]);
        // Class 3 (DropStrike3), line 12 (byte 12*64 = 768): positive weights on features 5..10
        raw_slab[12 * 64 + 1] = pack5_base243([0, 0, 1, 0, 0]); // feature 7

        let slab_blake3 = compute_ospop_slab_blake3(&raw_slab);
        let mut manifest = PhxOspopManifestV1 {
            magic: PHX_OSPOP_MAGIC,
            version: PHX_OSPOP_VERSION,
            authority_mask: 0,
            seq: 1,
            model_id_hash: *blake3::hash(b"ternary-bonsai-2-4b-distilled-c64-v1").as_bytes(),
            class_scale_p: [1, 1, 1, 2],
            class_scale_q: [1, 1, 1, 1],
            class_bias_i32: [0, 0, 0, 0],
            slab_blake3,
            ed25519_sig: [0u8; 64],
        };

        // 1. Reject unsigned / bad signature
        assert_eq!(
            loader.verify_and_load(&manifest, &raw_slab),
            Err(PhxOspopError::InvalidEd25519Signature)
        );

        // 2. Reject non-zero authority mask (AYETLM01 zero-authority invariant!)
        let mut bad_auth = manifest;
        bad_auth.authority_mask = CAP_FIREWALL_MUTATE;
        let bad_sig = sk.sign(&bad_auth.canonical_signing_digest());
        bad_auth.ed25519_sig = bad_sig.to_bytes();
        assert_eq!(
            loader.verify_and_load(&bad_auth, &raw_slab),
            Err(PhxOspopError::NonZeroAuthorityMask(CAP_FIREWALL_MUTATE))
        );

        // 3. Valid Ed25519 signature + zero authority loads cleanly
        manifest.ed25519_sig = sk.sign(&manifest.canonical_signing_digest()).to_bytes();
        loader.verify_and_load(&manifest, &raw_slab).expect("signed slab loads");
        assert_eq!(loader.last_verified_seq, 1);

        // 4. Reject replay / rollback (seq == 1 <= floor 1)
        assert_eq!(
            loader.verify_and_load(&manifest, &raw_slab),
            Err(PhxOspopError::RollbackSeq { got: 1, floor: 1 })
        );

        // 5. Reject tampered slab byte even with seq == 2
        let mut seq2 = manifest;
        seq2.seq = 2;
        seq2.ed25519_sig = sk.sign(&seq2.canonical_signing_digest()).to_bytes();
        let mut tampered_slab = raw_slab;
        tampered_slab[10] ^= 0x01;
        assert_eq!(
            loader.verify_and_load(&seq2, &tampered_slab),
            Err(PhxOspopError::SlabDigestMismatch)
        );

        // 6. Score flows in L1 static memory -> BLAKE3 telemetry only, authority_bits == 0, fp_ops == 0
        let mut benign = [0i8; 320];
        benign[0] = 40;
        let s_ok = loader.score_flow_telemetry(&benign, 0).unwrap();
        assert_eq!(s_ok.advisory_verdict, PhxFirewallVerdict::AllowFastpath);
        assert_eq!(s_ok.authority_bits, 0);
        assert_eq!(s_ok.fp_ops, 0);

        let mut hostile = [0i8; 320];
        hostile[7] = 90;
        let s_drop = loader.score_flow_telemetry(&hostile, 7).unwrap();
        assert_eq!(s_drop.advisory_verdict, PhxFirewallVerdict::DropStrike3);
        assert_eq!(s_drop.authority_bits, 0);
        assert_eq!(s_drop.fp_ops, 0);
        assert_ne!(s_ok.telemetry_blake3, s_drop.telemetry_blake3);

        // 7. mala_108 bound enforced on telemetry scoring too
        assert_eq!(
            loader.score_flow_telemetry(&hostile, 108),
            Err(PhxOspopError::MalaLoopExitTriggered)
        );
    }
}
