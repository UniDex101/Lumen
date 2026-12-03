use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use zip::CompressionMethod;
use zip::write::SimpleFileOptions;

pub struct BuildArtifact {
    pub output_path: PathBuf,
    pub file_count: usize,
    pub bytes: u64,
    pub sha256: String,
}

/// Pack a validated mod directory into a flat Sunrise `.smod` zip archive.
///
/// Only includes Sunrise runtime files (`sunrise-mod.toml`, optional `icon.png`,
/// `data/`, and `assets/`) — never developer sources (`src/`, `tsconfig.json`,
/// `lumen.d.ts`, `node_modules/`, `target/`).
pub fn build_smod(
    project_dir: &Path,
    mod_id: &str,
    explicit_out: Option<&Path>,
) -> Result<BuildArtifact, String> {
    let out_path = match explicit_out {
        Some(p) => p.to_path_buf(),
        None => project_dir
            .join("target")
            .join("lumen")
            .join(format!("{}.smod", mod_id)),
    };
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let mut entries: BTreeMap<String, Vec<u8>> = BTreeMap::new();

    for top_file in ["sunrise-mod.toml", "icon.png"] {
        let p = project_dir.join(top_file);
        if p.is_file() {
            let bytes = fs::read(&p).map_err(|e| format!("read {}: {}", p.display(), e))?;
            entries.insert(top_file.to_string(), bytes);
        }
    }

    for folder in ["data", "assets"] {
        let dir = project_dir.join(folder);
        if dir.is_dir() {
            collect_pack_entries(&dir, folder, &mut entries)?;
        }
    }

    if !entries.contains_key("sunrise-mod.toml") {
        return Err("missing sunrise-mod.toml at project root".into());
    }

    let tmp_path = out_path.with_extension("smod.tmp");
    {
        let file = File::create(&tmp_path)
            .map_err(|e| format!("cannot create '{}': {}", tmp_path.display(), e))?;
        let mut zip = zip::ZipWriter::new(file);
        let opts = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .unix_permissions(0o644);

        for (rel_path, bytes) in &entries {
            zip.start_file(rel_path, opts)
                .map_err(|e| format!("zip entry '{}': {}", rel_path, e))?;
            zip.write_all(bytes)
                .map_err(|e| format!("write '{}': {}", rel_path, e))?;
        }
        zip.finish().map_err(|e| format!("finalize zip: {}", e))?;
    }

    fs::rename(&tmp_path, &out_path).map_err(|e| e.to_string())?;
    let archive_bytes = fs::read(&out_path).map_err(|e| e.to_string())?;
    let sha256 = sha256_hex(&archive_bytes);

    Ok(BuildArtifact {
        output_path: out_path,
        file_count: entries.len(),
        bytes: archive_bytes.len() as u64,
        sha256,
    })
}

fn collect_pack_entries(
    dir: &Path,
    prefix: &str,
    entries: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name == ".gitkeep" || name == ".DS_Store" {
            continue;
        }
        let rel = format!("{}/{}", prefix, name);
        if path.is_dir() {
            collect_pack_entries(&path, &rel, entries)?;
        } else if path.is_file() {
            let bytes = fs::read(&path).map_err(|e| format!("read {}: {}", path.display(), e))?;
            entries.insert(rel, bytes);
        }
    }
    Ok(())
}

/// Pure-Rust FIPS 180-4 SHA-256 hex digest.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 64);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for block in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(block[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }

    let mut hex = String::with_capacity(64);
    for word in h {
        hex.push_str(&format!("{:08x}", word));
    }
    hex
}
