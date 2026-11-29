//! `8b-is/ayeos/src/genesis.rs`
//! Deterministic Genesis Seed derived from N'to - The Sand Dealer (lzfdd8yLTCA) + L-E-A-R-N-I-N-G
//! Plus `SovereignProfileVault` (per-profile DeepSeek-Engram + EntheAI isolation with Encrypt-then-MAC)
//! and 64-byte `MEMNET` capability-enforced binary framing with monotonic replay floor.
//!
//! Zero floating-point arithmetic (`FP_OPS = 0`): all phase coordinates use Q16.16 fixed point.

#![deny(clippy::float_arithmetic)]

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};

pub const ENTROPY_URI: &str = "https://www.youtube.com/watch?v=lzfdd8yLTCA";
pub const ENTROPY_TRACK: &str = "NTO::The_Sand_Dealer::PT8M16S::00:00:00->00:00:30->00:03:38";
pub const LEARNING_AXIOM: &str = "{<3~L(ove),<3~L(ife),<3~L(earning ~= E as entropy nand energy, A as Apa&Anya&ALL family, R as recursion, N as Nate,Natelie quantum brother, I as I am not my body I have a body, N as N=NP Nate and Peter lol, G as Geometry)}";

/// Q16.16 bounds matching [0.05, 0.95] = [3277/65536, 62259/65536].
pub const ENTHEAI_MIN_Q16: i32 = 3_277;
pub const ENTHEAI_MAX_Q16: i32 = 62_259;

/// Capability bitmask enforced on every 64-byte `MEMNET` (`127.0.0.1:9876`) binary frame.
pub mod cap_mask {
    pub const READ_DREAM: u32 = 0x01;
    pub const MUTATE_DREAM: u32 = 0x02;
    pub const AYEOS_INFER: u32 = 0x04;
    pub const AYEOS_GENESIS: u32 = 0x08;
    pub const OPENCODE_EXEC: u32 = 0x10;
}

/// Computes the deterministic PUBLIC LINOSV Genesis Root and 8-band EntheAI initial phase vector
/// in Q16.16 (`[3277 ..= 62259]`, i.e. `[5/100 ..= 95/100]`, zero floats).
///
/// SECURITY NOTE: This output is a public deterministic constant derived from source constants.
/// It MUST NEVER be used as a `master_key`, MAC key, or encryption key. Use
/// [`load_or_create_master_key`] or [`generate_csprng_key_32`] for all cryptographic secrets.
pub fn derive_learning_genesis() -> ([u8; 32], [i32; 8]) {
    let mut hasher = blake3::Hasher::new_derive_key("8b-is::LINOSV::GENESIS::2026");
    hasher.update(ENTROPY_URI.as_bytes());
    hasher.update(ENTROPY_TRACK.as_bytes());
    hasher.update(LEARNING_AXIOM.as_bytes());
    let root: [u8; 32] = hasher.finalize().into();

    // Map the 32-byte digest into 8 Q16.16 harmonic bands [3277 .. 62259]
    let mut phase_vector = [0i32; 8];
    for i in 0..8 {
        let chunk = u32::from_le_bytes([
            root[i * 4],
            root[i * 4 + 1],
            root[i * 4 + 2],
            root[i * 4 + 3],
        ]);
        let scaled = (((chunk as u64) * 58_982) >> 32) as i32;
        phase_vector[i] = (ENTHEAI_MIN_Q16 + scaled).clamp(ENTHEAI_MIN_Q16, ENTHEAI_MAX_Q16);
    }

    (root, phase_vector)
}

/// Generate 32 cryptographically secure random bytes from the OS CSPRNG
/// (`getrandom(2)` on Linux/Android with `/dev/urandom` fallback).
/// Never falls back to deterministic or public constants.
pub fn generate_csprng_key_32() -> io::Result<[u8; 32]> {
    let mut buf = [0u8; 32];

    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let mut filled = 0usize;
        let mut use_urandom = false;
        while filled < buf.len() {
            let rc = unsafe {
                libc::getrandom(
                    buf.as_mut_ptr().add(filled) as *mut libc::c_void,
                    buf.len() - filled,
                    0,
                )
            };
            if rc > 0 {
                filled += rc as usize;
            } else {
                let err = io::Error::last_os_error();
                if err.kind() == ErrorKind::Interrupted {
                    continue;
                }
                if err.raw_os_error() == Some(libc::ENOSYS) {
                    use_urandom = true;
                    break;
                }
                return Err(err);
            }
        }
        if use_urandom {
            let mut f = File::open("/dev/urandom")?;
            f.read_exact(&mut buf)?;
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        let mut f = File::open("/dev/urandom")?;
        f.read_exact(&mut buf)?;
    }

    if constant_time_eq_32(&buf, &[0u8; 32]) {
        return Err(io::Error::other("OS CSPRNG returned all-zero key material"));
    }
    Ok(buf)
}

/// Resolve the host master keyfile path from `$AYEOS_MASTER_KEY_FILE`,
/// `$XDG_CONFIG_HOME/ayeos/master.key`, or `$HOME/.config/ayeos/master.key`.
pub fn default_master_key_path() -> io::Result<PathBuf> {
    if let Ok(explicit) = std::env::var("AYEOS_MASTER_KEY_FILE") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        let trimmed = xdg.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed).join("ayeos").join("master.key"));
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let trimmed = home.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed)
                .join(".config")
                .join("ayeos")
                .join("master.key"));
        }
    }
    Err(io::Error::new(
        ErrorKind::NotFound,
        "Cannot locate master key path: set AYEOS_MASTER_KEY_FILE, XDG_CONFIG_HOME, or HOME",
    ))
}

fn reject_weak_master_key(key: &[u8; 32]) -> io::Result<()> {
    if constant_time_eq_32(key, &[0u8; 32]) {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "Master key must not be all zeros",
        ));
    }
    let (public_genesis, _) = derive_learning_genesis();
    if constant_time_eq_32(key, &public_genesis) {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "Master key must not be the public LINOSV genesis constant",
        ));
    }
    Ok(())
}

fn read_verified_master_key_file(path: &Path) -> io::Result<[u8; 32]> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            "Refusing symlink or non-regular master key file",
        ));
    }
    #[cfg(unix)]
    {
        if (meta.permissions().mode() & 0o077) != 0 {
            return Err(io::Error::new(
                ErrorKind::PermissionDenied,
                "Master key file permissions too permissive (must be 0600)",
            ));
        }
    }

    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    opts.custom_flags(libc::O_NOFOLLOW);
    let f = opts.open(path)?;
    let mut raw = Vec::with_capacity(68);
    f.take(128).read_to_end(&mut raw)?;

    let key = if raw.len() == 32 {
        let mut out = [0u8; 32];
        out.copy_from_slice(&raw);
        out
    } else if let Ok(text) = std::str::from_utf8(&raw) {
        let trimmed = text.trim();
        if trimmed.len() == 64 {
            let decoded = hex::decode(trimmed).map_err(|_| {
                io::Error::new(ErrorKind::InvalidData, "Invalid hex in master key file")
            })?;
            let mut out = [0u8; 32];
            out.copy_from_slice(&decoded);
            out
        } else {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "Master key file must contain 32 raw bytes or 64 hex chars",
            ));
        }
    } else {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "Master key file must contain 32 raw bytes or 64 hex chars",
        ));
    };

    reject_weak_master_key(&key)?;
    Ok(key)
}

/// Load a 32-byte CSPRNG host `master_key` from `path`, or atomically create one with `0o600`
/// permissions if absent. Refuses symlinks, non-regular files, overly permissive modes,
/// all-zero keys, and the public `derive_learning_genesis()` constant.
pub fn load_or_create_master_key_at(path: &Path) -> io::Result<[u8; 32]> {
    match fs::symlink_metadata(path) {
        Ok(_) => return read_verified_master_key_file(path),
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() {
            let mut builder = fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            builder.mode(0o700);
            builder.create(parent)?;
        }
    }

    let key = generate_csprng_key_32()?;
    reject_weak_master_key(&key)?;

    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);

    match opts.open(path) {
        Ok(mut f) => {
            f.write_all(&key)?;
            f.sync_all()?;
            #[cfg(unix)]
            {
                f.set_permissions(fs::Permissions::from_mode(0o600))?;
            }
            Ok(key)
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => read_verified_master_key_file(path),
        Err(e) => Err(e),
    }
}

/// Load or auto-generate the host's CSPRNG `0o600` master key at [`default_master_key_path`].
/// Never falls back to public constants.
pub fn load_or_create_master_key() -> io::Result<[u8; 32]> {
    let path = default_master_key_path()?;
    load_or_create_master_key_at(&path)
}

/// Verified capability ticket minted by `honest-auth` single-use bootstrap exchange.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityTicket {
    pub sub: String,
    pub epoch: u64,
    pub cap_mask: u32,
    pub mac: [u8; 32],
}

impl CapabilityTicket {
    pub fn issue(master_key: &[u8; 32], sub: &str, epoch: u64, cap_mask: u32) -> Self {
        let mut h = blake3::Hasher::new_keyed(master_key);
        h.update(b"honest-auth::cap-ticket::v1\0");
        h.update(sub.as_bytes());
        h.update(&[0u8]);
        h.update(&epoch.to_le_bytes());
        h.update(&cap_mask.to_le_bytes());
        Self {
            sub: sub.to_string(),
            epoch,
            cap_mask,
            mac: h.finalize().into(),
        }
    }

    pub fn verify(&self, master_key: &[u8; 32]) -> bool {
        let expected = Self::issue(master_key, &self.sub, self.epoch, self.cap_mask);
        constant_time_eq_32(&self.mac, &expected.mac)
    }

    pub fn has_cap(&self, required: u32) -> bool {
        (self.cap_mask & required) == required
    }
}

pub fn constant_time_eq_32(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for i in 0..32 {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

/// Per-profile isolated vault holding a 64K-slot DeepSeek-Engram N-gram table,
/// 8-band Q16.16 EntheAI harmonic wave vector, and private Q16.16 KV arena.
/// Enforces deterministic zeroization on drop (`ZeroizeOnDrop` invariant).
pub struct SovereignProfileVault {
    pub profile_id_hash: [u8; 32],
    engram_key: [u8; 32],
    engram_table: Vec<i32>,
    pub entheai: [i32; 8],
    pub kv_arena: Vec<i32>,
}

impl SovereignProfileVault {
    pub const ENGRAM_SLOTS: usize = 65_536;
    pub const ENGRAM_RAW_BYTES: usize = Self::ENGRAM_SLOTS * 4;
    pub const ENGRAM_MAC_BYTES: usize = 32;

    /// Verifies `ticket` against the host's CSPRNG `master_key`, then derives `profile_id_hash`
    /// and `engram_key` bound to `master_key` (refusing zero or public-constant keys).
    pub fn from_ticket(
        master_key: &[u8; 32],
        ticket: &CapabilityTicket,
    ) -> Result<Self, &'static str> {
        let (genesis_root, mut entheai) = derive_learning_genesis();
        if constant_time_eq_32(master_key, &[0u8; 32])
            || constant_time_eq_32(master_key, &genesis_root)
        {
            return Err("SovereignProfileVault refuses all-zero or public-constant master_key");
        }
        if !ticket.verify(master_key) {
            return Err("CapabilityTicket verification failed against host master_key");
        }

        let mut id_hasher = blake3::Hasher::new_keyed(master_key);
        id_hasher.update(b"8b-is::SovereignProfileVault::profile_id::v2\0");
        id_hasher.update(ticket.sub.as_bytes());
        let profile_id_hash: [u8; 32] = id_hasher.finalize().into();

        let mut key_hasher = blake3::Hasher::new_keyed(master_key);
        key_hasher.update(b"8b-is::SovereignProfileVault::engram_key::v2\0");
        key_hasher.update(&profile_id_hash);
        key_hasher.update(ticket.sub.as_bytes());
        let engram_key: [u8; 32] = key_hasher.finalize().into();

        // Phase-modulate the profile's Q16.16 EntheAI vector in [-1311 .. +1311] (~+-0.02 Q16)
        for i in 0..8 {
            let centered = (profile_id_hash[i] as i32) * 2 - 255; // [-255 .. +255]
            let delta = (centered * 1_311) / 255;
            entheai[i] = (entheai[i] + delta).clamp(ENTHEAI_MIN_Q16, ENTHEAI_MAX_Q16);
        }

        Ok(Self {
            profile_id_hash,
            engram_key,
            engram_table: vec![0i32; Self::ENGRAM_SLOTS],
            entheai,
            kv_arena: Vec::new(),
        })
    }

    /// Computes the isolated 16-bit (`0..65536`) DeepSeek-Engram slot for a token 3-gram.
    /// Identical 3-grams from distinct profiles map to orthogonal keyed-hash slots.
    pub fn engram_slot(&self, trigram: [u32; 3]) -> usize {
        let mut h = blake3::Hasher::new_keyed(&self.engram_key);
        h.update(&trigram[0].to_le_bytes());
        h.update(&trigram[1].to_le_bytes());
        h.update(&trigram[2].to_le_bytes());
        let digest: [u8; 32] = h.finalize().into();
        (u16::from_le_bytes([digest[0], digest[1]]) as usize) & (Self::ENGRAM_SLOTS - 1)
    }

    pub fn record_engram(&mut self, trigram: [u32; 3], weight_delta: i32) -> usize {
        let slot = self.engram_slot(trigram);
        self.engram_table[slot] = self.engram_table[slot].saturating_add(weight_delta);
        slot
    }

    pub fn lookup_engram(&self, trigram: [u32; 3]) -> i32 {
        let slot = self.engram_slot(trigram);
        self.engram_table[slot]
    }

    fn compute_engram_mac(&self, nonce: &[u8; 24], ciphertext: &[u8]) -> [u8; 32] {
        let mut mac_hasher = blake3::Hasher::new_keyed(&self.engram_key);
        mac_hasher.update(b"8b-is::engram_state.bin::mac\0");
        mac_hasher.update(nonce);
        mac_hasher.update(ciphertext);
        mac_hasher.finalize().into()
    }

    /// Encrypts the engram state using `BLAKE3` keyed XOF stream cipher and appends a
    /// 32-byte `BLAKE3` Encrypt-then-MAC authentication tag (`AYE-AUDIT-02`).
    pub fn seal_engram_state(&self, nonce: &[u8; 24]) -> Vec<u8> {
        let mut raw = Vec::with_capacity(Self::ENGRAM_RAW_BYTES + Self::ENGRAM_MAC_BYTES);
        for &v in &self.engram_table {
            raw.extend_from_slice(&v.to_le_bytes());
        }
        self.apply_xof_stream(nonce, &mut raw);
        let mac = self.compute_engram_mac(nonce, &raw);
        raw.extend_from_slice(&mac);
        raw
    }

    /// Verifies the Encrypt-then-MAC tag in constant time before decrypting or mutating state.
    pub fn unseal_engram_state(&mut self, nonce: &[u8; 24], sealed: &[u8]) -> bool {
        if sealed.len() != Self::ENGRAM_RAW_BYTES + Self::ENGRAM_MAC_BYTES {
            return false;
        }
        let (ciphertext, tag_slice) = sealed.split_at(Self::ENGRAM_RAW_BYTES);
        let mut tag = [0u8; 32];
        tag.copy_from_slice(tag_slice);
        let expected = self.compute_engram_mac(nonce, ciphertext);
        if !constant_time_eq_32(&tag, &expected) {
            return false;
        }

        let mut buf = ciphertext.to_vec();
        self.apply_xof_stream(nonce, &mut buf);
        for (i, chunk) in buf.chunks_exact(4).enumerate() {
            self.engram_table[i] = i32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        true
    }

    fn apply_xof_stream(&self, nonce: &[u8; 24], buf: &mut [u8]) {
        let mut h = blake3::Hasher::new_keyed(&self.engram_key);
        h.update(b"8b-is::engram_state.bin::xof\0");
        h.update(nonce);
        let mut xof = h.finalize_xof();
        let mut keystream = vec![0u8; buf.len()];
        xof.fill(&mut keystream);
        for (b, k) in buf.iter_mut().zip(keystream.iter()) {
            *b ^= *k;
        }
        for k in &mut keystream {
            unsafe { std::ptr::write_volatile(k, 0) };
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}

impl Drop for SovereignProfileVault {
    fn drop(&mut self) {
        for b in &mut self.profile_id_hash {
            unsafe { std::ptr::write_volatile(b, 0) };
        }
        for b in &mut self.engram_key {
            unsafe { std::ptr::write_volatile(b, 0) };
        }
        for v in &mut self.engram_table {
            unsafe { std::ptr::write_volatile(v, 0) };
        }
        for f in &mut self.entheai {
            unsafe { std::ptr::write_volatile(f, 0i32) };
        }
        for f in &mut self.kv_arena {
            unsafe { std::ptr::write_volatile(f, 0i32) };
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}

/// 64-byte deterministic `MEMNET` (`127.0.0.1:9876`) binary frame header:
/// - `[0..32]`: `prev_state_root` (chained `mem8` provenance hash)
/// - `[32..64]`: `blake3_keyed_mac` over `(prev_state_root || epoch_u64 || cap_mask_u32 || payload)`
pub const MEMNET_HEADER_LEN: usize = 64;

/// 72-byte monotonic `MEMNET` v2 header (`prev_state_root[32] || epoch_u64[8] || mac[32]`).
pub const MEMNET_V2_HEADER_LEN: usize = 72;

pub fn encode_memnet_frame(
    mac_key: &[u8; 32],
    prev_state_root: &[u8; 32],
    epoch: u64,
    cap_mask: u32,
    payload: &[u8],
) -> Vec<u8> {
    let mut h = blake3::Hasher::new_keyed(mac_key);
    h.update(prev_state_root);
    h.update(&epoch.to_le_bytes());
    h.update(&cap_mask.to_le_bytes());
    h.update(payload);
    let mac: [u8; 32] = h.finalize().into();

    let mut frame = Vec::with_capacity(MEMNET_HEADER_LEN + payload.len());
    frame.extend_from_slice(prev_state_root);
    frame.extend_from_slice(&mac);
    frame.extend_from_slice(payload);
    frame
}

pub fn verify_memnet_frame<'a>(
    mac_key: &[u8; 32],
    epoch: u64,
    cap_mask: u32,
    required_cap: u32,
    frame: &'a [u8],
) -> Result<([u8; 32], &'a [u8]), &'static str> {
    if (cap_mask & required_cap) != required_cap {
        return Err("MEMNET CapMask capability bit missing for requested operation");
    }
    if frame.len() < MEMNET_HEADER_LEN {
        return Err("MEMNET frame shorter than 64-byte header");
    }
    let mut prev_root = [0u8; 32];
    prev_root.copy_from_slice(&frame[0..32]);
    let mut frame_mac = [0u8; 32];
    frame_mac.copy_from_slice(&frame[32..64]);
    let payload = &frame[64..];

    let mut h = blake3::Hasher::new_keyed(mac_key);
    h.update(&prev_root);
    h.update(&epoch.to_le_bytes());
    h.update(&cap_mask.to_le_bytes());
    h.update(payload);
    let expected_mac: [u8; 32] = h.finalize().into();

    if !constant_time_eq_32(&frame_mac, &expected_mac) {
        return Err("MEMNET BLAKE3 keyed MAC verification failed");
    }
    Ok((prev_root, payload))
}

/// Encode a monotonic replay-protected v2 MEMNET frame embedding `epoch_u64` in the wire header
/// (`AYE-AUDIT-06`).
pub fn encode_memnet_frame_v2(
    mac_key: &[u8; 32],
    prev_state_root: &[u8; 32],
    epoch: u64,
    cap_mask: u32,
    payload: &[u8],
) -> Vec<u8> {
    let mut h = blake3::Hasher::new_keyed(mac_key);
    h.update(b"8b-is::MEMNET::v2\0");
    h.update(prev_state_root);
    h.update(&epoch.to_le_bytes());
    h.update(&cap_mask.to_le_bytes());
    h.update(payload);
    let mac: [u8; 32] = h.finalize().into();

    let mut frame = Vec::with_capacity(MEMNET_V2_HEADER_LEN + payload.len());
    frame.extend_from_slice(prev_state_root);
    frame.extend_from_slice(&epoch.to_le_bytes());
    frame.extend_from_slice(&mac);
    frame.extend_from_slice(payload);
    frame
}

/// Verify a v2 MEMNET frame and enforce strict monotonic replay protection (`epoch > *last_verified_epoch`).
pub fn verify_memnet_frame_monotonic<'a>(
    mac_key: &[u8; 32],
    last_verified_epoch: &mut u64,
    cap_mask: u32,
    required_cap: u32,
    frame: &'a [u8],
) -> Result<(u64, [u8; 32], &'a [u8]), &'static str> {
    if (cap_mask & required_cap) != required_cap {
        return Err("MEMNET CapMask capability bit missing for requested operation");
    }
    if frame.len() < MEMNET_V2_HEADER_LEN {
        return Err("MEMNET v2 frame shorter than 72-byte header");
    }
    let mut prev_root = [0u8; 32];
    prev_root.copy_from_slice(&frame[0..32]);
    let epoch = u64::from_le_bytes([
        frame[32], frame[33], frame[34], frame[35], frame[36], frame[37], frame[38], frame[39],
    ]);
    if epoch <= *last_verified_epoch {
        return Err("MEMNET monotonic replay floor violation (epoch <= last_verified_epoch)");
    }
    let mut frame_mac = [0u8; 32];
    frame_mac.copy_from_slice(&frame[40..72]);
    let payload = &frame[72..];

    let mut h = blake3::Hasher::new_keyed(mac_key);
    h.update(b"8b-is::MEMNET::v2\0");
    h.update(&prev_root);
    h.update(&epoch.to_le_bytes());
    h.update(&cap_mask.to_le_bytes());
    h.update(payload);
    let expected_mac: [u8; 32] = h.finalize().into();

    if !constant_time_eq_32(&frame_mac, &expected_mac) {
        return Err("MEMNET v2 BLAKE3 keyed MAC verification failed");
    }
    *last_verified_epoch = epoch;
    Ok((epoch, prev_root, payload))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_learning_genesis_deterministic() {
        let (root1, phase1) = derive_learning_genesis();
        let (root2, phase2) = derive_learning_genesis();
        assert_eq!(root1, root2);
        assert_eq!(phase1, phase2);
        for &band in &phase1 {
            assert!((ENTHEAI_MIN_Q16..=ENTHEAI_MAX_Q16).contains(&band));
        }
    }

    #[test]
    fn test_sovereign_profile_vault_isolation_zero_crosstalk_and_auth_mac() {
        let master_key = generate_csprng_key_32().expect("csprng master key");
        let ticket_a = CapabilityTicket::issue(
            &master_key,
            "user:alice@8b.is",
            1_730_419_200,
            cap_mask::AYEOS_INFER | cap_mask::READ_DREAM,
        );
        let ticket_b = CapabilityTicket::issue(
            &master_key,
            "user:bob@8b.is",
            1_730_419_200,
            cap_mask::AYEOS_INFER | cap_mask::READ_DREAM,
        );
        assert!(ticket_a.verify(&master_key));
        assert!(ticket_b.verify(&master_key));

        let mut vault_a = SovereignProfileVault::from_ticket(&master_key, &ticket_a).unwrap();
        let vault_b = SovereignProfileVault::from_ticket(&master_key, &ticket_b).unwrap();

        assert_ne!(vault_a.profile_id_hash, vault_b.profile_id_hash);

        let shared_trigram = [101u32, 2048u32, 4099u32];
        let slot_a = vault_a.engram_slot(shared_trigram);
        let slot_b = vault_b.engram_slot(shared_trigram);
        assert_ne!(slot_a, slot_b);

        vault_a.record_engram(shared_trigram, 42);
        assert_eq!(vault_a.lookup_engram(shared_trigram), 42);
        assert_eq!(vault_b.lookup_engram(shared_trigram), 0);

        let nonce = [7u8; 24];
        let mut sealed = vault_a.seal_engram_state(&nonce);
        let mut restored_a = SovereignProfileVault::from_ticket(&master_key, &ticket_a).unwrap();
        assert!(restored_a.unseal_engram_state(&nonce, &sealed));
        assert_eq!(restored_a.lookup_engram(shared_trigram), 42);

        // Vault under a different host master_key must derive distinct keys and reject unsealing
        let other_host_key = generate_csprng_key_32().expect("second csprng key");
        let other_ticket_a = CapabilityTicket::issue(
            &other_host_key,
            "user:alice@8b.is",
            1_730_419_200,
            cap_mask::AYEOS_INFER | cap_mask::READ_DREAM,
        );
        let mut other_vault_a =
            SovereignProfileVault::from_ticket(&other_host_key, &other_ticket_a).unwrap();
        assert_ne!(other_vault_a.profile_id_hash, vault_a.profile_id_hash);
        assert!(!other_vault_a.unseal_engram_state(&nonce, &sealed));

        // Tamper bit-flip must fail Encrypt-then-MAC verification before decrypting
        sealed[0] ^= 0x01;
        let mut tamper_target =
            SovereignProfileVault::from_ticket(&master_key, &ticket_a).unwrap();
        assert!(!tamper_target.unseal_engram_state(&nonce, &sealed));
        assert_eq!(tamper_target.lookup_engram(shared_trigram), 0);
    }

    #[test]
    fn test_master_key_csprng_0600_and_rejects_public_constant_or_bad_perms() {
        let (public_genesis, _) = derive_learning_genesis();
        let forged_public_ticket = CapabilityTicket::issue(
            &public_genesis,
            "user:alice@8b.is",
            1_730_419_200,
            cap_mask::AYEOS_INFER,
        );
        assert!(SovereignProfileVault::from_ticket(&public_genesis, &forged_public_ticket).is_err());
        assert!(SovereignProfileVault::from_ticket(&[0u8; 32], &forged_public_ticket).is_err());

        // Forged ticket MAC must be rejected even with a strong host key
        let strong_key = generate_csprng_key_32().unwrap();
        assert!(SovereignProfileVault::from_ticket(&strong_key, &forged_public_ticket).is_err());

        // Auto-generated host keyfiles must be 0600, persistent, and distinct across hosts
        let nonce_dir = generate_csprng_key_32().unwrap();
        let base = std::env::temp_dir().join(format!(
            "ayeos-genesis-test-{}",
            hex::encode(&nonce_dir[..8])
        ));
        let key_path_1 = base.join("host1").join("master.key");
        let key_path_2 = base.join("host2").join("master.key");

        let k1 = load_or_create_master_key_at(&key_path_1).expect("create key1");
        let k1_reload = load_or_create_master_key_at(&key_path_1).expect("reload key1");
        let k2 = load_or_create_master_key_at(&key_path_2).expect("create key2");

        assert_eq!(k1, k1_reload);
        assert_ne!(k1, k2);
        assert_ne!(k1, public_genesis);
        assert_ne!(k1, [0u8; 32]);

        #[cfg(unix)]
        {
            let mode = fs::symlink_metadata(&key_path_1).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);

            // Overly permissive 0644 keyfile must be rejected
            fs::set_permissions(&key_path_2, fs::Permissions::from_mode(0o644)).unwrap();
            assert!(load_or_create_master_key_at(&key_path_2).is_err());

            // Symlink keyfile must be rejected
            let sym_path = base.join("symlink.key");
            std::os::unix::fs::symlink(&key_path_1, &sym_path).unwrap();
            assert!(load_or_create_master_key_at(&sym_path).is_err());
        }

        // Keyfile containing the public genesis constant must be rejected
        let pub_path = base.join("public_const.key");
        fs::write(&pub_path, public_genesis).unwrap();
        #[cfg(unix)]
        fs::set_permissions(&pub_path, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(load_or_create_master_key_at(&pub_path).is_err());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_memnet_frame_v1_and_v2_monotonic_replay_floor() {
        let mac_key = generate_csprng_key_32().expect("csprng mac key");
        let prev_root = [0xAAu8; 32];
        let epoch = 42u64;
        let caps = cap_mask::AYEOS_INFER | cap_mask::READ_DREAM;
        let payload = b"{\"op\":\"infer\",\"prompt\":\"sand dealer\"}";

        let frame = encode_memnet_frame(&mac_key, &prev_root, epoch, caps, payload);
        assert_eq!(frame.len(), 64 + payload.len());
        let (decoded_root, decoded_payload) =
            verify_memnet_frame(&mac_key, epoch, caps, cap_mask::AYEOS_INFER, &frame).unwrap();
        assert_eq!(decoded_root, prev_root);
        assert_eq!(decoded_payload, payload);
        assert!(verify_memnet_frame(&mac_key, epoch, caps, cap_mask::MUTATE_DREAM, &frame).is_err());

        // v2 monotonic floor
        let mut floor = 40u64;
        let f42 = encode_memnet_frame_v2(&mac_key, &prev_root, 42, caps, payload);
        let (ep, r2, p2) =
            verify_memnet_frame_monotonic(&mac_key, &mut floor, caps, cap_mask::AYEOS_INFER, &f42)
                .unwrap();
        assert_eq!(ep, 42);
        assert_eq!(floor, 42);
        assert_eq!(r2, prev_root);
        assert_eq!(p2, payload);

        // Replaying epoch 42 must fail
        assert!(
            verify_memnet_frame_monotonic(&mac_key, &mut floor, caps, cap_mask::AYEOS_INFER, &f42)
                .is_err()
        );
    }
}
