use super::md5::md5_hex;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

const SAMPLE_BYTES: u64 = 256 * 1024;
const BUFFER_BYTES: usize = 64 * 1024;

/// Hashes the file size and its first and last 256 KiB for candidate lookup.
pub fn quick_hash(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut hasher = Sha256::new();
    hasher.update(size.to_string().as_bytes());

    let sample_size = size.min(SAMPLE_BYTES);
    hash_range(&mut file, &mut hasher, 0, sample_size)?;
    if size > SAMPLE_BYTES * 2 {
        hash_range(&mut file, &mut hasher, size - SAMPLE_BYTES, SAMPLE_BYTES)?;
    }

    Ok(to_hex(&hasher.finalize()[..12]))
}

/// KOReader's `util.partialMD5`: MD5 of 1 KiB samples at offsets 0, 1K, 4K, ... 1G.
/// Offset 0 first because LuaJIT's `lshift(1024, -2)` wraps to 0 (as in the legacy port).
pub fn koreader_partial_md5(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut sampled = Vec::new();
    for i in -1i32..=10 {
        let offset = if i < 0 { 0 } else { 1024u64 << (2 * i) };
        file.seek(SeekFrom::Start(offset))?;
        let before = sampled.len();
        (&mut file).take(1024).read_to_end(&mut sampled)?;
        if sampled.len() == before {
            break;
        }
    }
    Ok(md5_hex(&sampled))
}

/// Confirms matching quick hashes by comparing the complete SHA-256 digest.
#[cfg(test)]
pub fn same_content(left: &Path, right: &Path) -> io::Result<bool> {
    if quick_hash(left)? != quick_hash(right)? {
        return Ok(false);
    }
    Ok(full_hash(left)? == full_hash(right)?)
}

pub(crate) fn full_hash(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0; BUFFER_BYTES];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(to_hex(&hasher.finalize()))
}

fn hash_range(file: &mut File, hasher: &mut Sha256, start: u64, length: u64) -> io::Result<()> {
    file.seek(SeekFrom::Start(start))?;
    let mut remaining = length;
    let mut buffer = [0; BUFFER_BYTES];
    while remaining > 0 {
        let limit = remaining.min(buffer.len() as u64) as usize;
        let count = file.read(&mut buffer[..limit])?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
        remaining -= count as u64;
    }
    Ok(())
}

fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(HEX[(byte >> 4) as usize] as char);
        output.push(HEX[(byte & 0x0f) as usize] as char);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::{koreader_partial_md5, quick_hash};
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_TEMP_ID: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn quick_hash_matches_legacy_sampling_layout() {
        let nonce = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("libris-quick-hash-{nonce}"));
        fs::create_dir_all(&dir).unwrap();
        let small = dir.join("small.bin");
        let medium = dir.join("medium.bin");
        let large = dir.join("large.bin");
        fs::write(&small, b"small file").unwrap();
        fs::write(
            &medium,
            (0..400 * 1024)
                .map(|index| (index % 251) as u8)
                .collect::<Vec<_>>(),
        )
        .unwrap();
        fs::write(
            &large,
            (0..768 * 1024)
                .map(|index| (index % 251) as u8)
                .collect::<Vec<_>>(),
        )
        .unwrap();

        assert_eq!(quick_hash(&small).unwrap(), "159a3a865a08e0efca5e2822");
        assert_eq!(quick_hash(&medium).unwrap(), "cd64fdb363ebbd85b8c4fc9d");
        assert_eq!(quick_hash(&large).unwrap(), "9ae2ffaa1d0fcbed41fb15ab");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn partial_md5_samples_known_offsets() {
        let dir = std::env::temp_dir().join("libris-partial-md5");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("book.bin");
        let data: Vec<u8> = (0..10_000).map(|i| (i % 251) as u8).collect();
        fs::write(&path, &data).unwrap();
        // Offsets 0, 1024, 4096 (clipped at EOF); 16384 is past the end.
        let mut expected = data[0..1024].to_vec();
        expected.extend_from_slice(&data[1024..2048]);
        expected.extend_from_slice(&data[4096..5120]);
        assert_eq!(
            koreader_partial_md5(&path).unwrap(),
            crate::library::md5::md5_hex(&expected)
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
