//! Tier 3 Security: Canonical Mod Archive SHA-256 Fingerprinting & Server-Pushed Consent Flow.
//!
//! Implements the security model from `sunrise-lua-sandbox.md` §5E & `SERVER_FINGERPRINT.md`:
//! - Pure-Rust SHA-256 over canonical sorted archive entries (`path_len || path || bytes_len || bytes`)
//! - Per-server trust store persisted at `<instance_dir>/config/Lumen/_trusted_servers.json`
//! - Automatic re-approval prompt (`Pending`) whenever a server's mod bundle fingerprint changes
//! - `/lumen fingerprint`, `/lumen trust <server>`, `/lumen revoke <server>` commands and `Lumen.security.*` API.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::vfs::ModArchive;

// ============================================================================
// Pure-Rust SHA-256 (FIPS 180-4) — zero external dependencies
// ============================================================================

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_bits: u64,
}

impl Sha256 {
    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
                0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_bits: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_bits = self.total_bits.wrapping_add((data.len() as u64) * 8);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        let next = [a, b, c, d, e, f, g, h];
        for i in 0..8 {
            self.state[i] = self.state[i].wrapping_add(next[i]);
        }
    }

    fn finalize_hex(mut self) -> String {
        let bits = self.total_bits;
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            for b in &mut self.buf[self.buf_len..64] {
                *b = 0;
            }
            let block = self.buf;
            self.compress(&block);
            self.buf = [0u8; 64];
            self.buf_len = 0;
        } else {
            for b in &mut self.buf[self.buf_len..56] {
                *b = 0;
            }
        }
        self.buf[56..64].copy_from_slice(&bits.to_be_bytes());
        let block = self.buf;
        self.compress(&block);

        let mut out = String::with_capacity(64);
        for word in self.state {
            out.push_str(&format!("{:08x}", word));
        }
        out
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize_hex()
}

/// Compute a deterministic canonical SHA-256 fingerprint of a mod archive.
/// Sorts all relative file paths lexicographically with explicit length framing so
/// iteration order never affects the hash and two files can never collide across boundaries.
pub fn fingerprint_archive(archive: &ModArchive) -> String {
    let mut entries: Vec<(&String, &Vec<u8>)> = archive.files.iter().collect();
    entries.sort_by(|(a, _), (b, _)| a.cmp(b));

    let mut h = Sha256::new();
    h.update(b"lumen-archive-v1\0");
    for (path, bytes) in entries {
        let p = path.as_bytes();
        h.update(&(p.len() as u64).to_be_bytes());
        h.update(p);
        h.update(&(bytes.len() as u64).to_be_bytes());
        h.update(bytes);
    }
    h.finalize_hex()
}

/// Compute an aggregate bundle SHA-256 over a sorted map of `mod_id -> sha256`.
pub fn bundle_fingerprint(mods: &BTreeMap<String, String>) -> String {
    let mut h = Sha256::new();
    h.update(b"lumen-bundle-v1\0");
    for (id, fp) in mods {
        h.update(&(id.len() as u64).to_be_bytes());
        h.update(id.as_bytes());
        h.update(&(fp.len() as u64).to_be_bytes());
        h.update(fp.as_bytes());
    }
    h.finalize_hex()
}

// ============================================================================
// Runtime Local Fingerprint Registry & Per-Server Consent Store
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModFingerprintRecord {
    pub mod_id: String,
    pub sha256: String,
    pub file_count: usize,
    pub total_bytes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrustDecision {
    Pending,
    Approved,
    Denied,
}

impl TrustDecision {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Denied => "denied",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrustedServerEntry {
    pub server_id: String,
    pub bundle_sha256: String,
    pub mods: BTreeMap<String, String>,
    pub decision: TrustDecision,
    pub updated_at_secs: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct TrustStoreDisk {
    servers: BTreeMap<String, TrustedServerEntry>,
}

static INSTANCE_DIR: LazyLock<Mutex<Option<PathBuf>>> = LazyLock::new(|| Mutex::new(None));
static LOCAL_FINGERPRINTS: LazyLock<Mutex<BTreeMap<String, ModFingerprintRecord>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));
static TRUST_STORE: LazyLock<Mutex<TrustStoreDisk>> =
    LazyLock::new(|| Mutex::new(TrustStoreDisk::default()));

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn trust_store_path() -> Option<PathBuf> {
    let dir = INSTANCE_DIR.lock().ok()?.clone()?;
    Some(dir.join("config").join("Lumen").join("_trusted_servers.json"))
}

pub fn set_instance_dir(dir: &Path) {
    if let Ok(mut g) = INSTANCE_DIR.lock() {
        *g = Some(dir.to_path_buf());
    }
    load_trust_store();
}

pub fn load_trust_store() {
    let Some(path) = trust_store_path() else {
        return;
    };
    if let Ok(bytes) = fs::read(&path) {
        if let Ok(disk) = serde_json::from_slice::<TrustStoreDisk>(&bytes) {
            if let Ok(mut g) = TRUST_STORE.lock() {
                *g = disk;
            }
        }
    }
}

pub fn save_trust_store() {
    let Some(path) = trust_store_path() else {
        return;
    };
    let snapshot = TRUST_STORE
        .lock()
        .ok()
        .and_then(|g| serde_json::to_vec_pretty(&*g).ok());
    let Some(bytes) = snapshot else { return };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(path, bytes);
}

/// Record a loaded mod archive's SHA-256 fingerprint.
pub fn record_local_mod(mod_id: &str, archive: &ModArchive) -> ModFingerprintRecord {
    let total_bytes: usize = archive.files.values().map(|v| v.len()).sum();
    let rec = ModFingerprintRecord {
        mod_id: mod_id.to_string(),
        sha256: fingerprint_archive(archive),
        file_count: archive.files.len(),
        total_bytes,
    };
    if let Ok(mut g) = LOCAL_FINGERPRINTS.lock() {
        g.insert(mod_id.to_string(), rec.clone());
    }
    rec
}

pub fn get_local_fingerprint(mod_id: &str) -> Option<ModFingerprintRecord> {
    LOCAL_FINGERPRINTS
        .lock()
        .ok()
        .and_then(|g| g.get(mod_id).cloned())
}

pub fn list_local_fingerprints() -> Vec<ModFingerprintRecord> {
    LOCAL_FINGERPRINTS
        .lock()
        .map(|g| g.values().cloned().collect())
        .unwrap_or_default()
}

/// Evaluate an incoming server-pushed mod bundle against the per-server trust store.
/// If the server was previously approved for the EXACT same bundle SHA-256, returns `Approved`.
/// If the bundle changed or the server is new, stages it as `Pending` so the player must approve
/// via `/lumen trust <server_id>` before any server-pushed script executes.
pub fn stage_server_bundle(
    server_id: &str,
    mods: BTreeMap<String, String>,
) -> (TrustDecision, String) {
    let bundle = bundle_fingerprint(&mods);
    let decision = {
        let Ok(mut store) = TRUST_STORE.lock() else {
            return (TrustDecision::Pending, bundle);
        };
        if let Some(existing) = store.servers.get(server_id) {
            if existing.bundle_sha256 == bundle {
                return (existing.decision, bundle);
            }
        }
        store.servers.insert(
            server_id.to_string(),
            TrustedServerEntry {
                server_id: server_id.to_string(),
                bundle_sha256: bundle.clone(),
                mods,
                decision: TrustDecision::Pending,
                updated_at_secs: now_secs(),
            },
        );
        TrustDecision::Pending
    };
    save_trust_store();
    (decision, bundle)
}

pub fn approve_server(server_id: &str) -> Option<TrustedServerEntry> {
    let updated = {
        let mut store = TRUST_STORE.lock().ok()?;
        let entry = store.servers.get_mut(server_id)?;
        entry.decision = TrustDecision::Approved;
        entry.updated_at_secs = now_secs();
        entry.clone()
    };
    save_trust_store();
    Some(updated)
}

pub fn revoke_server(server_id: &str) -> bool {
    let removed = TRUST_STORE
        .lock()
        .ok()
        .and_then(|mut s| s.servers.remove(server_id))
        .is_some();
    if removed {
        save_trust_store();
    }
    removed
}

pub fn server_status(server_id: &str) -> Option<TrustDecision> {
    TRUST_STORE
        .lock()
        .ok()
        .and_then(|s| s.servers.get(server_id).map(|e| e.decision))
}

pub fn list_servers() -> Vec<TrustedServerEntry> {
    TRUST_STORE
        .lock()
        .map(|s| s.servers.values().cloned().collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_nist_test_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn archive_fingerprint_is_deterministic_and_invalidates_on_change() {
        let tmp = std::env::temp_dir().join(format!("lumen_consent_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        set_instance_dir(&tmp);

        let mut a1 = ModArchive::new("demo");
        a1.insert("init.ts", b"print('hi')".to_vec());
        a1.insert("mod.toml", b"id = \"demo\"".to_vec());

        let mut a2 = ModArchive::new("demo");
        a2.insert("mod.toml", b"id = \"demo\"".to_vec());
        a2.insert("init.ts", b"print('hi')".to_vec());

        let fp1 = fingerprint_archive(&a1);
        let fp2 = fingerprint_archive(&a2);
        assert_eq!(fp1, fp2);

        let mut bundle = BTreeMap::new();
        bundle.insert("demo".into(), fp1.clone());

        let (dec, _) = stage_server_bundle("play.example.com:25565", bundle.clone());
        assert_eq!(dec, TrustDecision::Pending);

        assert!(approve_server("play.example.com:25565").is_some());
        let (dec2, _) = stage_server_bundle("play.example.com:25565", bundle);
        assert_eq!(dec2, TrustDecision::Approved);

        // Server modifies script -> trust MUST reset to Pending!
        a2.insert("init.ts", b"print('changed')".to_vec());
        let mut bundle_v2 = BTreeMap::new();
        bundle_v2.insert("demo".into(), fingerprint_archive(&a2));
        let (dec3, _) = stage_server_bundle("play.example.com:25565", bundle_v2);
        assert_eq!(dec3, TrustDecision::Pending);

        assert!(revoke_server("play.example.com:25565"));
        assert_eq!(server_status("play.example.com:25565"), None);

        let _ = fs::remove_dir_all(&tmp);
    }
}
