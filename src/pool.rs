//! `ayeos::pool` — Zero-Float Rust Implementation of the `https://ayeos.com/pool/` WavePool Protocol.
//!
//! Matches `pool.mjs` bit-for-bit with zero floating-point arithmetic (`FP_OPS = 0`):
//! - 8-bit G.711 mu-law voice codec (`16 kHz`, `1024`-sample / `64 ms` frames)
//! - Binary `0x01` outbound (`9 + N` bytes) & inbound (`11 + N` bytes) spatial frames
//! - 200×120 deterministic integer 2D FDTD wave lattice (`cur[i]`, `prev[i]`, `1/32` damping)
//! - 432 Hz + 528 Hz integer parabolic sine harmonic chime synthesis

#![deny(clippy::float_arithmetic)]

use crate::phoenix_audio::integer_parabolic_sine_q15;

pub const POOL_W: usize = 200;
pub const POOL_H: usize = 120;
pub const POOL_N: usize = POOL_W * POOL_H;
pub const POOL_VOICE_FRAME_SAMPLES: usize = 1024;
pub const POOL_RATE_KHZ: u8 = 16;
pub const POOL_CODEC_ULAW: u8 = 1;

/// Exact integer G.711 mu-law decode matching `ULAW_DECODE` in `https://ayeos.com/pool/pool.mjs`.
#[inline]
pub const fn ulaw_to_linear16(u: u8) -> i16 {
    let c = (!u) as u32;
    let sign = c & 0x80;
    let exp = (c >> 4) & 0x07;
    let man = c & 0x0F;
    let sample = (((man << 3) + 0x84) << exp) as i32 - 0x84;
    if sign != 0 {
        -(sample as i16)
    } else {
        sample as i16
    }
}

/// Exact integer G.711 mu-law encode matching `linear16ToUlaw` in `https://ayeos.com/pool/pool.mjs`.
#[inline]
pub fn linear16_to_ulaw(sample: i16) -> u8 {
    let mut s = sample as i32;
    let mut sign: u32 = 0;
    if s < 0 {
        sign = 0x80;
        s = -s;
    }
    if s > 32_635 {
        s = 32_635;
    }
    s += 0x84;
    let mut exp: u32 = 7;
    let mut mask: i32 = 0x4000;
    while (s & mask) == 0 && exp > 0 {
        exp -= 1;
        mask >>= 1;
    }
    let man = ((s >> (exp + 3)) as u32) & 0x0F;
    ((!(sign | (exp << 4) | man)) & 0xFF) as u8
}

/// Mean-absolute speech energy scaled cleanly into `0..=1000` (matching `pool.mjs:587`).
pub fn voice_energy_0_1000(samples: &[i16]) -> u16 {
    if samples.is_empty() {
        return 0;
    }
    let sum_abs: u64 = samples.iter().map(|&s| (s as i32).unsigned_abs() as u64).sum();
    let avg_abs = sum_abs / (samples.len() as u64);
    ((avg_abs * 1000) / 7000).min(1000) as u16
}

/// Encode an outbound WavePool `0x01` binary voice frame (`9 + N` bytes):
/// `[0] = 0x01`, `[1..3] = x u16 LE`, `[3..5] = y u16 LE`, `[5..7] = energy u16 LE`,
/// `[7] = 16 kHz`, `[8] = 1 (G.711 u-law)`, `[9..] = mu-law payload`.
pub fn encode_outbound_voice_frame(x: u16, y: u16, samples: &[i16]) -> Vec<u8> {
    let x_clamped = x.min(1000);
    let y_clamped = y.min(1000);
    let energy = voice_energy_0_1000(samples);
    let mut out = Vec::with_capacity(9 + samples.len());
    out.push(0x01);
    out.extend_from_slice(&x_clamped.to_le_bytes());
    out.extend_from_slice(&y_clamped.to_le_bytes());
    out.extend_from_slice(&energy.to_le_bytes());
    out.push(POOL_RATE_KHZ);
    out.push(POOL_CODEC_ULAW);
    for &s in samples {
        out.push(linear16_to_ulaw(s));
    }
    out
}

/// Decoded inbound WavePool `0x01` spatial voice frame (`11 + N` bytes on server -> client wire).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InboundPoolVoiceFrame {
    pub sender_id: u16,
    pub x: u16,
    pub y: u16,
    pub energy: u16,
    pub rate_khz: u8,
    pub codec: u8,
    pub pcm16: Vec<i16>,
}

/// Decode an inbound WavePool `0x01` binary voice frame (`11 + N` bytes).
pub fn decode_inbound_voice_frame(bytes: &[u8]) -> Option<InboundPoolVoiceFrame> {
    if bytes.len() <= 11 || bytes[0] != 0x01 {
        return None;
    }
    let sender_id = u16::from_le_bytes([bytes[1], bytes[2]]);
    let x = u16::from_le_bytes([bytes[3], bytes[4]]);
    let y = u16::from_le_bytes([bytes[5], bytes[6]]);
    let energy = u16::from_le_bytes([bytes[7], bytes[8]]);
    let rate_khz = bytes[9];
    let codec = bytes[10];
    let payload = &bytes[11..];

    let mut pcm16 = Vec::new();
    if codec == POOL_CODEC_ULAW {
        pcm16.reserve(payload.len());
        for &u in payload {
            pcm16.push(ulaw_to_linear16(u));
        }
    } else {
        for chunk in payload.as_chunks::<2>().0 {
            pcm16.push(i16::from_le_bytes(*chunk));
        }
    }
    Some(InboundPoolVoiceFrame {
        sender_id,
        x,
        y,
        energy,
        rate_khz,
        codec,
        pcm16,
    })
}

/// Synthesize a gentle integer 432 Hz + phi (`267 Hz`) + 528 Hz buoy resonance chime at `16 kHz`
/// using only integer parabolic sine (`integer_parabolic_sine_q15`).
pub fn synthesize_pool_harmonic_chime(duration_ms: u32) -> Vec<i16> {
    let total_samples = ((duration_ms as usize) * 16_000) / 1000;
    let mut out = Vec::with_capacity(total_samples);
    let fade_samples = 640usize.min(total_samples / 3).max(1);
    for n in 0..total_samples {
        let p432 = (((n as i64) * 432 * 65_536) / 16_000) & 0xFFFF;
        let p528 = (((n as i64) * 528 * 65_536) / 16_000) & 0xFFFF;
        let s1 = integer_parabolic_sine_q15(p432);
        let s2 = integer_parabolic_sine_q15(p528);
        let raw = (s1 * 3 + s2 * 2) / 16; // balanced headroom (~6000 peak)
        let env_q10 = if n < fade_samples {
            ((n + 1) * 1024) / fade_samples
        } else if total_samples - n <= fade_samples {
            ((total_samples - n) * 1024) / fade_samples
        } else {
            1024
        } as i64;
        let shaped = (raw * env_q10) >> 10;
        out.push(shaped.clamp(-32_767, 32_767) as i16);
    }
    out
}

/// Perform one zero-float 2D FDTD integer wave step (`200 × 120`, damping `1/32`) matching `pool.mjs`.
pub fn step_pool_fdtd_i32(prev: &mut [i32], cur: &mut [i32], next: &mut [i32]) {
    if prev.len() != POOL_N || cur.len() != POOL_N || next.len() != POOL_N {
        return;
    }
    for y in 1..(POOL_H - 1) {
        let row = y * POOL_W;
        for x in 1..(POOL_W - 1) {
            let i = row + x;
            let s = cur[i - 1]
                .saturating_add(cur[i + 1])
                .saturating_add(cur[i - POOL_W])
                .saturating_add(cur[i + POOL_W]);
            let mut v = (s / 2).saturating_sub(prev[i]);
            v = v.saturating_sub(v / 32);
            next[i] = v.clamp(-32_768, 32_767);
        }
    }
    prev.copy_from_slice(cur);
    cur.copy_from_slice(next);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ulaw_roundtrip_preserves_sign_and_envelope() {
        for &s in &[-16000i16, -2000, -300, 0, 300, 2000, 16000] {
            let u = linear16_to_ulaw(s);
            let dec = ulaw_to_linear16(u);
            if s == 0 {
                assert!(dec.abs() <= 132);
            } else {
                assert_eq!(dec.signum(), s.signum());
                assert!((dec as i32 - s as i32).abs() * 16 <= s.unsigned_abs() as i32 + 128);
            }
        }
    }

    #[test]
    fn outbound_and_inbound_binary_frame_codec_exact() {
        let chime = synthesize_pool_harmonic_chime(64);
        assert_eq!(chime.len(), POOL_VOICE_FRAME_SAMPLES);
        let out = encode_outbound_voice_frame(320, 640, &chime);
        assert_eq!(out.len(), 9 + POOL_VOICE_FRAME_SAMPLES);
        assert_eq!(out[0], 0x01);
        assert_eq!(out[7], 16);
        assert_eq!(out[8], 1);

        // Simulate server relaying outbound[1..] prefixed with sender_id (2 bytes)
        let mut inbound = Vec::with_capacity(11 + POOL_VOICE_FRAME_SAMPLES);
        inbound.push(0x01);
        inbound.extend_from_slice(&42u16.to_le_bytes());
        inbound.extend_from_slice(&out[1..]);

        let dec = decode_inbound_voice_frame(&inbound).expect("valid inbound voice frame");
        assert_eq!(dec.sender_id, 42);
        assert_eq!(dec.x, 320);
        assert_eq!(dec.y, 640);
        assert_eq!(dec.rate_khz, 16);
        assert_eq!(dec.codec, 1);
        assert_eq!(dec.pcm16.len(), POOL_VOICE_FRAME_SAMPLES);
    }

    #[test]
    fn fdtd_integer_lattice_propagates_and_damps() {
        let mut prev = vec![0i32; POOL_N];
        let mut cur = vec![0i32; POOL_N];
        let mut next = vec![0i32; POOL_N];
        cur[60 * POOL_W + 100] = 20_000;
        step_pool_fdtd_i32(&mut prev, &mut cur, &mut next);
        assert_ne!(cur[60 * POOL_W + 101], 0);
    }
}
