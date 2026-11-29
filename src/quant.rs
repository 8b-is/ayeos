#![allow(clippy::needless_range_loop)]
#![deny(clippy::float_arithmetic)]

use serde::{Deserialize, Serialize};

use crate::prng::{rne_shr16_i128, seed_hash, Xoshiro128};

/// Exact reduced rational `p/q` (`q > 0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RationalPq {
    pub p: u64,
    pub q: u64,
}

impl RationalPq {
    pub const fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
        while b != 0 {
            let r = a % b;
            a = b;
            b = r;
        }
        a
    }

    pub const fn reduced(p: u64, q: u64) -> Self {
        if q == 0 || p == 0 {
            return Self { p: 0, q: 1 };
        }
        let g = Self::gcd_u64(p, q);
        Self { p: p / g, q: q / g }
    }

    /// Format as decimal string with 2 decimal digits using integer math.
    pub fn format_2dp(&self) -> String {
        let scaled = ((self.p as u128 * 100) + (self.q as u128 / 2)) / (self.q as u128);
        format!("{}.{:02}", scaled / 100, scaled % 100)
    }
}

/// Parse a JSON numeric literal string (e.g. `"0.5"`, `"-1.25"`, `"2"`, `"1e-3"`) directly
/// into signed Q16.16 integer (`i32`) using pure integer math (zero `f64`).
/// Rejects out-of-range magnitudes (`> 32767`, e.g. `1e100`) and non-numeric tokens.
pub fn parse_decimal_token_to_q16(tok: &str) -> Result<i32, String> {
    let s = tok.trim();
    if s.is_empty() {
        return Err("empty numeric token".into());
    }
    // Disallow JSON strings or booleans passed through
    let (neg, body) = if let Some(rest) = s.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = s.strip_prefix('+') {
        (false, rest)
    } else {
        (false, s)
    };
    if body.is_empty() {
        return Err("bare sign in numeric token".into());
    }
    let (mant, exp10): (&str, i32) = if let Some((m, e)) = body.split_once(['e', 'E']) {
        let exp: i32 = e.parse().map_err(|_| "invalid exponent".to_string())?;
        if !(-12..=5).contains(&exp) {
            return Err("exponent out of Q16.16 representable range".into());
        }
        (m, exp)
    } else {
        (body, 0)
    };

    let (int_part, frac_part) = if let Some((a, b)) = mant.split_once('.') {
        if a.is_empty() && b.is_empty() {
            return Err("malformed decimal".into());
        }
        (a, b)
    } else {
        (mant, "")
    };

    if !int_part.bytes().all(|b| b.is_ascii_digit())
        || !frac_part.bytes().all(|b| b.is_ascii_digit())
    {
        return Err("non-digit in numeric token".into());
    }

    // Build scaled decimal integer: digits * 10^(-frac_digits + exp10)
    let mut digits_u128: u128 = 0;
    let mut kept_frac = 0i32;
    for b in int_part.bytes() {
        digits_u128 = digits_u128
            .checked_mul(10)
            .and_then(|v| v.checked_add((b - b'0') as u128))
            .ok_or_else(|| "integer overflow".to_string())?;
        if digits_u128 > 1_000_000_000 {
            return Err("number exceeds Q16.16 range".into());
        }
    }
    for b in frac_part.bytes().take(9) {
        digits_u128 = digits_u128
            .checked_mul(10)
            .and_then(|v| v.checked_add((b - b'0') as u128))
            .ok_or_else(|| "fraction overflow".to_string())?;
        kept_frac += 1;
    }

    let net_shift = exp10 - kept_frac;
    let mut num = digits_u128 << 16;
    let mut den: u128 = 1;
    if net_shift >= 0 {
        for _ in 0..net_shift {
            num = num
                .checked_mul(10)
                .ok_or_else(|| "scaled Q16.16 overflow".to_string())?;
        }
    } else {
        for _ in 0..(-net_shift) {
            den = den
                .checked_mul(10)
                .ok_or_else(|| "denominator overflow".to_string())?;
        }
    }

    let mag = (num + den / 2) / den;
    if mag > i32::MAX as u128 {
        return Err("value overflows i32 Q16.16".into());
    }
    let val = mag as i32;
    Ok(if neg { val.saturating_neg() } else { val })
}

/// The ternary matrix — `{n+-1-<△>}` in zero-float Q16.16 fixed-point representation.
/// `n = weight count`, `-1/0/+1 = ternary states`, `scales_q16 = group scales in Q16.16`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TernaryMatrix {
    pub dim: usize,
    pub group_size: usize,
    pub weights_q16: Vec<i32>,
    pub codes: Vec<u8>,
    pub scales_q16: Vec<i32>,
    pub seed_hash: String,
}

impl TernaryMatrix {
    /// Compression ratio relative to dense 32-bit storage as exact reduced `p/q`.
    pub fn compression_ratio_pq(&self) -> RationalPq {
        let raw_bytes = (self.weights_q16.len() as u64).saturating_mul(4);
        let packed_bytes =
            (self.codes.len() as u64).saturating_add((self.scales_q16.len() as u64) * 4);
        RationalPq::reduced(raw_bytes, packed_bytes.max(1))
    }

    /// Zero-code sparsity in basis points (`0..=10000`, where `10000 = 100.00%`).
    /// Counts all 4 packed 2-bit trits per byte (`code == 1` represents trit `0`) (`AYE-AUDIT-16`).
    pub fn sparsity_bps(&self) -> u64 {
        let total = (self.dim as u64).saturating_mul(self.dim as u64).max(1);
        let mut zeros: u64 = 0;
        let mut remaining = total;
        for &c in &self.codes {
            for lane in 0..4u8 {
                if remaining == 0 {
                    break;
                }
                if ((c >> (lane * 2)) & 0x03) == 1 {
                    zeros += 1;
                }
                remaining -= 1;
            }
        }
        zeros.saturating_mul(10_000) / total
    }

    /// Load a capsule from JSON (`dim`, `in_features`, `group_size`, `codes`, `scales`)
    /// using zero-float decimal-to-Q16.16 parsing.
    pub fn from_capsule_json(json_str: &str) -> Result<Self, String> {
        let v: serde_json::Value =
            serde_json::from_str(json_str).map_err(|e| format!("JSON parse: {e}"))?;
        let matrices = v["matrices"]
            .as_array()
            .ok_or("no matrices array in capsule")?;
        let first = matrices.first().ok_or("empty matrices array")?;

        let dimension = |key: &str| -> Result<usize, String> {
            first[key]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|&n| n > 0)
                .ok_or_else(|| format!("{key} must be a positive dimension"))
        };
        let dim = dimension("dim")?;
        if dim > 16_384 {
            return Err("capsule dimension exceeds AYE-AUDIT-15 safety ceiling (16384)".into());
        }
        let in_features = dimension("in_features")?;
        if dim != in_features {
            return Err(
                "rectangular capsules are not supported by the square matrix backend".into(),
            );
        }
        let group_size = dimension("group_size")?;
        let count = dim.checked_mul(dim).ok_or("matrix dimensions overflow")?;
        if count % group_size != 0 {
            return Err("group_size must divide the weight count".into());
        }
        let byte_count = count
            .div_ceil(16)
            .checked_mul(4)
            .ok_or("packed byte count overflow")?;
        let codes_arr = first["codes"].as_array().ok_or("missing codes array")?;
        let scales_arr = first["scales"].as_array().ok_or("missing scales array")?;
        if codes_arr.len() != byte_count || scales_arr.len() != count / group_size {
            return Err("codes or scales length does not match matrix dimensions".into());
        }
        let codes: Vec<u8> = codes_arr
            .iter()
            .map(|v| {
                v.as_u64()
                    .and_then(|n| u8::try_from(n).ok())
                    .ok_or_else(|| "codes must contain integer bytes in 0..=255".to_string())
            })
            .collect::<Result<_, _>>()?;
        let scales_q16: Vec<i32> = scales_arr
            .iter()
            .map(|v| {
                if !v.is_number() {
                    return Err("scales must contain numeric values".to_string());
                }
                parse_decimal_token_to_q16(&v.to_string())
            })
            .collect::<Result<_, _>>()?;
        for i in 0..count {
            if (codes[i / 4] >> (2 * (i % 4))) & 3 == 3 {
                return Err("reserved ternary code 3 is invalid".into());
            }
        }
        let weights_q16 = dequantize_q16(&codes, &scales_q16, dim, group_size);

        Ok(TernaryMatrix {
            dim,
            group_size,
            weights_q16,
            codes,
            scales_q16,
            seed_hash: "quantal-trained".into(),
        })
    }
}

/// Quantize Q16.16 weights into packed 2-bit ternary `{-1, 0, +1}` codes + Q16.16 group scales.
/// `scale_g = max(1, sum(|w|) / group_size)`, `code = clamp(round_ties_even(w / scale_g), -1, 1) + 1`.
pub fn quantize_q16(weights_q16: &[i32], group_size: usize) -> (Vec<u8>, Vec<i32>) {
    let n = weights_q16.len();
    let groups = n / group_size;
    let packed_words = n.div_ceil(16);
    let mut codes = vec![0u8; packed_words * 4];
    let mut scales_q16 = vec![0i32; groups];

    for g in 0..groups {
        let base = g * group_size;
        let mut abs_sum: i128 = 0;
        for j in 0..group_size {
            abs_sum += (weights_q16[base + j] as i128).abs();
        }
        let scale = ((abs_sum / (group_size as i128)).max(1)) as i32;
        scales_q16[g] = scale;
        let half_scale = (scale as i128) / 2;

        for j in (0..group_size).step_by(16) {
            let word_idx = (base + j) / 16;
            let mut word: u32 = 0;
            for k in 0..16 {
                if j + k >= group_size {
                    break;
                }
                let w = weights_q16[base + j + k] as i128;
                let s = scale as i128;
                let code: u32 = if w >= half_scale {
                    2 // +1
                } else if w <= -half_scale {
                    0 // -1
                } else {
                    let _ = s;
                    1 // 0
                };
                word |= code << (2 * k);
            }
            let bytes = word.to_le_bytes();
            let offset = word_idx * 4;
            if offset + 4 <= codes.len() {
                codes[offset..offset + 4].copy_from_slice(&bytes);
            }
        }
    }

    (codes, scales_q16)
}

/// Dequantize from packed 2-bit ternary codes back into Q16.16 weights.
pub fn dequantize_q16(
    codes: &[u8],
    scales_q16: &[i32],
    dim: usize,
    group_size: usize,
) -> Vec<i32> {
    let n = dim * dim;
    let mut weights = vec![0i32; n];
    for i in 0..n {
        let word_idx = i / 16;
        let bit_offset = 2 * (i % 16);
        let word_bytes = &codes[word_idx * 4..word_idx * 4 + 4];
        let word = u32::from_le_bytes([word_bytes[0], word_bytes[1], word_bytes[2], word_bytes[3]]);
        let code = ((word >> bit_offset) & 0x03) as i32 - 1; // {-1, 0, +1}
        let g = i / group_size;
        weights[i] = code.saturating_mul(scales_q16[g]);
    }
    weights
}

/// Backward-compatible symbol alias (`dequantize` = `dequantize_q16`).
pub fn dequantize(codes: &[u8], scales_q16: &[i32], dim: usize, group_size: usize) -> Vec<i32> {
    dequantize_q16(codes, scales_q16, dim, group_size)
}

/// Backward-compatible symbol alias (`quantize` = `quantize_q16`).
pub fn quantize(weights_q16: &[i32], group_size: usize) -> (Vec<u8>, Vec<i32>) {
    quantize_q16(weights_q16, group_size)
}

/// Generate the deterministic zero-float LINOSV genesis ternary matrix in Q16.16.
pub fn genesis(dim: usize, group_size: usize) -> TernaryMatrix {
    let hash = seed_hash();
    let hash_hex = hex::encode(&hash[..8]);
    let mut rng = Xoshiro128::new(&hash);
    let n = dim * dim;

    let mut weights_q16 = Vec::with_capacity(n);
    for _ in 0..n {
        weights_q16.push(rng.normal_q16(0, 65_536).clamp(i32::MIN as i64, i32::MAX as i64) as i32);
    }

    let (codes, scales_q16) = quantize_q16(&weights_q16, group_size);

    TernaryMatrix {
        dim,
        group_size,
        weights_q16,
        codes,
        scales_q16,
        seed_hash: hash_hex,
    }
}

/// Zero-float Q16.16 matrix multiplication `y = x @ W` with `i128` accumulation and RNE `>> 16`.
pub fn ternary_matmul(
    x_q16: &[i32],
    codes: &[u8],
    scales_q16: &[i32],
    dim: usize,
    group_size: usize,
) -> Vec<i32> {
    let n = dim * dim;
    let mut y = vec![0i32; n];
    let words_per_row = dim.div_ceil(16);

    for i in 0..dim {
        let x_row_base = i * dim;
        for j in 0..dim {
            let mut acc_q32: i128 = 0;
            for w in 0..words_per_row {
                let k = w * 16;
                let word_offset = ((j * dim) / 16 + w) * 4;
                if word_offset + 4 > codes.len() {
                    break;
                }
                let word_bytes = &codes[word_offset..word_offset + 4];
                let word = u32::from_le_bytes([
                    word_bytes[0],
                    word_bytes[1],
                    word_bytes[2],
                    word_bytes[3],
                ]);

                let flat_idx = j * dim + k;
                let g = flat_idx / group_size;
                let scale = scales_q16[g] as i128;

                let limit = 16.min(dim - k);
                let mut block_sum: i128 = 0;
                for t in 0..limit {
                    let code = (((word >> (2 * t)) & 0x03) as i128) - 1;
                    block_sum += code * (x_q16[x_row_base + k + t] as i128);
                }
                acc_q32 += block_sum * scale;
            }
            y[i * dim + j] =
                rne_shr16_i128(acc_q32).clamp(i32::MIN as i128, i32::MAX as i128) as i32;
        }
    }
    y
}

/// Zero-float Q16.16 matrix-vector product `y = x @ W` (add/subtract-only ternary accumulation
/// per group before multiplying by `scale_q16`, matching `DIP-007` exact RNE `>> 16`).
pub fn ternary_matvec(
    x_q16: &[i32],
    codes: &[u8],
    scales_q16: &[i32],
    dim: usize,
    group_size: usize,
) -> Vec<i32> {
    let mut y = vec![0i32; dim];
    let words_per_row = dim.div_ceil(16);

    for j in 0..dim {
        let mut acc_q32: i128 = 0;
        let row_offset = j * dim;

        for w in 0..words_per_row {
            let k = w * 16;
            let word_offset = (row_offset / 16 + w) * 4;
            if word_offset + 4 > codes.len() {
                break;
            }
            let word_bytes = &codes[word_offset..word_offset + 4];
            let word = u32::from_le_bytes([
                word_bytes[0],
                word_bytes[1],
                word_bytes[2],
                word_bytes[3],
            ]);

            let g = (row_offset + k) / group_size;
            let scale = scales_q16[g] as i128;
            let limit = 16.min(dim - k).min(x_q16.len().saturating_sub(k));
            let mut block_sum: i128 = 0;
            for t in 0..limit {
                let code = (((word >> (2 * t)) & 0x03) as i128) - 1;
                block_sum += code * (x_q16[k + t] as i128);
            }
            acc_q32 += block_sum * scale;
        }
        y[j] = rne_shr16_i128(acc_q32).clamp(i32::MIN as i128, i32::MAX as i128) as i32;
    }
    y
}

/// Optional integer Metal/MLX-QUANT offload passing integer Q16.16 tensors and scales
/// and receiving integer Q16.16 outputs back (zero floats inside Rust).
pub fn ternary_matvec_metal(
    x_q16: &[i32],
    codes: &[u8],
    scales_q16: &[i32],
    _dim: usize,
    group_size: usize,
) -> Option<Vec<i32>> {
    let mlx_check = std::process::Command::new("python3")
        .args(["-c", "import mlx.core; print('ok')"])
        .output()
        .ok()?;
    if !mlx_check.status.success() {
        return None;
    }

    let codes_json = serde_json::to_string(codes).ok()?;
    let scales_json = serde_json::to_string(scales_q16).ok()?;
    let x_json = serde_json::to_string(x_q16).ok()?;

    let script = format!(
        r#"import json, mlx.core as mx
codes = mx.array(json.loads('{codes_json}'), mx.uint8).reshape(-1, 4)
scales = mx.array(json.loads('{scales_json}'), mx.int32).astype(mx.float32) / 65536
x = mx.array(json.loads('{x_json}'), mx.int32).astype(mx.float32) / 65536
W = mx.dequantize(codes, scales, group_size={group_size}, bits=2, mode='ternary')
y = ((x @ W) * 65536).astype(mx.int32)
print(json.dumps(y.tolist()))
"#
    );

    let output = std::process::Command::new("python3")
        .args(["-c", &script])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8(output.stdout).ok()?;
    serde_json::from_str(&stdout).ok()
}

/// Auto-select integer backend: CPU integer ternary for small dims, Metal offload for dim > 512.
pub fn ternary_matvec_auto(
    x_q16: &[i32],
    codes: &[u8],
    scales_q16: &[i32],
    dim: usize,
    group_size: usize,
) -> Vec<i32> {
    if dim > 512 && x_q16.len() == dim {
        let x_vec = x_q16.to_vec();
        let codes_vec = codes.to_vec();
        let scales_vec = scales_q16.to_vec();
        if let Ok(Some(y)) = std::thread::spawn(move || {
            ternary_matvec_metal(&x_vec, &codes_vec, &scales_vec, dim, group_size)
        })
        .join()
        {
            return y;
        }
    }
    ternary_matvec(x_q16, codes, scales_q16, dim, group_size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genesis_is_deterministic_zero_float() {
        let m1 = genesis(128, 64);
        let m2 = genesis(128, 64);
        assert_eq!(m1.weights_q16, m2.weights_q16);
        assert_eq!(m1.codes, m2.codes);
        assert_eq!(m1.scales_q16, m2.scales_q16);
        assert_eq!(m1.compression_ratio_pq().p / m1.compression_ratio_pq().q, 12);
    }

    #[test]
    fn ternary_matmul_small_is_deterministic() {
        let m = genesis(16, 4);
        let x = vec![65_536i32; 16 * 16]; // 1.0 in Q16.16
        let y1 = ternary_matmul(&x, &m.codes, &m.scales_q16, m.dim, m.group_size);
        let y2 = ternary_matmul(&x, &m.codes, &m.scales_q16, m.dim, m.group_size);
        assert_eq!(y1, y2);
        assert_eq!(y1.len(), 16 * 16);
    }

    #[test]
    fn ternary_matmul_different_inputs_produce_different_results() {
        let m = genesis(16, 4);
        let x1 = vec![65_536i32; 16 * 16];
        let x2 = vec![32_768i32; 16 * 16];
        let y1 = ternary_matmul(&x1, &m.codes, &m.scales_q16, m.dim, m.group_size);
        let y2 = ternary_matmul(&x2, &m.codes, &m.scales_q16, m.dim, m.group_size);
        assert_ne!(y1, y2);
    }

    #[test]
    fn ternary_matmul_larger_dim() {
        let m = genesis(64, 32);
        let x = vec![32_768i32; 64 * 64];
        let y = ternary_matmul(&x, &m.codes, &m.scales_q16, m.dim, m.group_size);
        assert_eq!(y.len(), 64 * 64);
        let max_val = y.iter().copied().max().unwrap_or(0);
        assert!(max_val > 0, "output should have positive Q16.16 values");
    }

    #[test]
    fn from_capsule_json_loads_codes_and_q16_scales() {
        let codes = vec![0u8; 64];
        let json_str = format!(
            r#"{{
            "matrices": [{{
                "name": "test",
                "dim": 16,
                "in_features": 16,
                "group_size": 64,
                "codes": {codes:?},
                "scales": [0.5, 0.3, 0.7, 0.2]
            }}]
        }}"#
        );
        let m = TernaryMatrix::from_capsule_json(&json_str).unwrap();
        assert_eq!(m.dim, 16);
        assert_eq!(m.group_size, 64);
        assert_eq!(m.codes.len(), 64);
        assert_eq!(m.scales_q16.len(), 4);
        assert_eq!(m.scales_q16[0], 32_768);
        for (group, scale) in m.scales_q16.iter().enumerate() {
            assert!(m.weights_q16[group * 64..(group + 1) * 64]
                .iter()
                .all(|w| *w == -*scale));
        }
    }

    #[test]
    fn from_capsule_json_rejects_bad_json() {
        let r = TernaryMatrix::from_capsule_json("not json");
        assert!(r.is_err());
    }

    #[test]
    fn quantize_dequantize_roundtrip() {
        let m = genesis(128, 64);
        let recovered = dequantize_q16(&m.codes, &m.scales_q16, m.dim, m.group_size);
        let gs = m.group_size;
        for i in 0..m.weights_q16.len() {
            let g = i / gs;
            let scale = m.scales_q16[g];
            assert!(
                recovered[i] == -scale || recovered[i] == 0 || recovered[i] == scale,
                "weight[{}] = {} not in {{{}, 0, {}}}",
                i,
                recovered[i],
                -scale,
                scale
            );
        }
    }

    #[test]
    fn ternary_matvec_matches_matmul_row_exact() {
        let m = genesis(32, 16);
        let x = vec![45_875i32; 32]; // ~0.7 in Q16.16
        let y_vec = ternary_matvec(&x, &m.codes, &m.scales_q16, m.dim, m.group_size);
        assert_eq!(y_vec.len(), 32);
        let x_mat = x.repeat(32);
        let y_mat = ternary_matmul(&x_mat, &m.codes, &m.scales_q16, m.dim, m.group_size);
        for j in 0..32 {
            assert_eq!(y_vec[j], y_mat[j], "exact bit equality expected at j={j}");
        }
    }

    #[test]
    fn capsule_rejects_invalid_data_without_panicking() {
        let valid = serde_json::json!({"matrices": [{"dim": 16, "in_features": 16,
            "group_size": 64, "codes": vec![0;64], "scales": [0.5,0.5,0.5,0.5]}]});
        let cases = vec![
            ("dim", serde_json::json!(0)),
            ("dim", serde_json::json!(u64::MAX)),
            ("in_features", serde_json::json!(32)),
            ("group_size", serde_json::json!(0)),
            ("group_size", serde_json::json!(63)),
            ("codes", serde_json::json!([])),
            ("codes", serde_json::json!(vec![256; 64])),
            ("codes", serde_json::json!(vec![-1; 64])),
            ("codes", serde_json::json!(vec!["bad"; 64])),
            ("codes", serde_json::json!(vec![255; 64])),
            ("scales", serde_json::json!([])),
            ("scales", serde_json::json!(["bad", 0.5, 0.5, 0.5])),
            ("scales", serde_json::json!([1e100, 0.5, 0.5, 0.5])),
        ];
        let mut failures = Vec::new();
        for (key, value) in cases {
            let mut capsule = valid.clone();
            capsule["matrices"][0][key] = value.clone();
            let result =
                std::panic::catch_unwind(|| TernaryMatrix::from_capsule_json(&capsule.to_string()));
            if !matches!(result, Ok(Err(_))) {
                failures.push(format!("{key}: {value}"));
            }
        }
        assert!(
            failures.is_empty(),
            "must reject without panic: {failures:?}"
        );
    }
}
