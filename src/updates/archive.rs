//! Read the flat ZIP produced by Build.ps1. The caller checks the archive
//! digest first and authenticates the extracted executable before staging it.
use miniz_oxide::inflate::{
    TINFLStatus,
    core::{
        DecompressorOxide, decompress, inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF,
    },
};

const INVALID: &str = "The Windows update package is invalid. Nothing was installed.";
const MAX_FILE: usize = 16 * 1024 * 1024;
const FILES: [&[u8]; 4] = [b"RFlow.exe", b"README.md", b"LICENSE", b"THIRD-PARTY.txt"];

// Offsets below are constants within fixed-size ZIP headers.
fn word(header: &[u8], at: usize) -> usize {
    u16::from_le_bytes([header[at], header[at + 1]]) as usize
}
fn dword(header: &[u8], at: usize) -> usize {
    word(header, at) | word(header, at + 2) << 16
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

pub(super) fn windows_exe(zip: &[u8]) -> Result<Vec<u8>, &'static str> {
    // Single disk, no ZIP64, extra fields, comments or data descriptors.
    let (body, end) = zip.split_last_chunk::<22>().ok_or(INVALID)?;
    let count = word(end, 10);
    if zip.len() > 2 * MAX_FILE
        || &end[..4] != b"PK\x05\x06"
        || dword(end, 4) != 0
        || word(end, 8) != count
        || !(1..=FILES.len()).contains(&count)
        || word(end, 20) != 0
    {
        return Err(INVALID);
    }
    let (mut local, mut directory) = body.split_at_checked(dword(end, 16)).ok_or(INVALID)?;
    if directory.len() != dword(end, 12) {
        return Err(INVALID);
    }

    // Consume both lists in lockstep. Each local header and payload must be
    // referenced exactly once, with no gaps, aliasing or overlapping entries.
    let mut seen = [false; FILES.len()];
    let mut exe = None;
    for _ in 0..count {
        let offset = dword(end, 16) - local.len();
        let (entry, rest) = directory.split_first_chunk::<46>().ok_or(INVALID)?;
        let (header, data) = local.split_first_chunk::<30>().ok_or(INVALID)?;
        let method = word(entry, 10);
        let size = dword(entry, 24);
        let attrs = dword(entry, 38);
        if &entry[..4] != b"PK\x01\x02"
            || &header[..4] != b"PK\x03\x04"
            || entry[6..32] != header[4..]
            || !matches!(word(entry, 8), 0 | 0x800)
            || !matches!(method, 0 | 8)
            || size > MAX_FILE
            || entry[30..36] != [0; 6]
            || attrs & 0x410 != 0
            || !matches!(attrs >> 28, 0 | 8)
            || dword(entry, 42) != offset
        {
            return Err(INVALID);
        }
        let (name, next) = rest.split_at_checked(word(entry, 28)).ok_or(INVALID)?;
        directory = next;
        let i = FILES.iter().position(|&n| n == name).ok_or(INVALID)?;
        if seen[i] {
            return Err(INVALID);
        }
        seen[i] = true;
        let data = data.strip_prefix(name).ok_or(INVALID)?;
        let (payload, next) = data.split_at_checked(dword(entry, 20)).ok_or(INVALID)?;
        local = next;
        if method == 0 && payload.len() != size {
            return Err(INVALID);
        }
        if i == 0 {
            exe = Some((payload, method, size, dword(entry, 16)));
        }
    }
    let (payload, method, size, crc) = exe.ok_or(INVALID)?;
    if !local.is_empty() || !directory.is_empty() || size == 0 {
        return Err(INVALID);
    }
    let bytes = if method == 0 {
        payload.to_vec()
    } else {
        let mut bytes = vec![0; size];
        let result = decompress(
            &mut DecompressorOxide::default(),
            payload,
            &mut bytes,
            0,
            TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF,
        );
        if result != (TINFLStatus::Done, payload.len(), size) {
            return Err(INVALID);
        }
        bytes
    };
    if crc32(&bytes) as usize != crc {
        return Err(INVALID);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &[u8] = b"MZ RFlow test executable";

    fn archive(names: &[&[u8]], deflate: bool) -> Vec<u8> {
        let mut zip = Vec::new();
        let mut directory = Vec::new();
        for &name in names {
            let data = if name == FILES[0] { FILE } else { b"notes" };
            let payload = if deflate {
                miniz_oxide::deflate::compress_to_vec(data, 6)
            } else {
                data.to_vec()
            };
            let mut fields = [0; 26];
            fields[0] = 20;
            fields[4] = if deflate { 8 } else { 0 };
            fields[10..14].copy_from_slice(&crc32(data).to_le_bytes());
            fields[14..18].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            fields[18..22].copy_from_slice(&(data.len() as u32).to_le_bytes());
            fields[22..24].copy_from_slice(&(name.len() as u16).to_le_bytes());
            directory.extend(b"PK\x01\x02\x14\0");
            directory.extend(fields);
            directory.extend([0; 10]);
            directory.extend((zip.len() as u32).to_le_bytes());
            directory.extend(name);
            zip.extend(b"PK\x03\x04");
            zip.extend(fields);
            zip.extend(name);
            zip.extend(payload);
        }
        let offset = zip.len() as u32;
        zip.extend(&directory);
        zip.extend(b"PK\x05\x06\0\0\0\0");
        zip.extend((names.len() as u16).to_le_bytes().repeat(2));
        zip.extend((directory.len() as u32).to_le_bytes());
        zip.extend(offset.to_le_bytes());
        zip.extend([0; 2]);
        zip
    }

    #[test]
    fn accepts_stored_and_raw_deflate() {
        for compressed in [true, false] {
            let zip = archive(&[FILES[1], FILES[0], FILES[2], FILES[3]], compressed);
            assert_eq!(windows_exe(&zip).unwrap(), FILE);
        }
    }

    #[test]
    fn requires_a_single_exact_root_name() {
        for wrong in [
            b"rflow.exe".as_slice(),
            b"../RFlow.exe",
            b"x\\RFlow.exe",
            b"RFlow.exe\0",
        ] {
            assert!(windows_exe(&archive(&[wrong], false)).is_err());
            assert!(windows_exe(&archive(&[FILES[0], wrong], false)).is_err());
        }
        assert!(windows_exe(&archive(&[FILES[1]], false)).is_err());
        assert!(windows_exe(&archive(&[FILES[0], FILES[0]], false)).is_err());
    }

    #[test]
    fn rejects_truncation_corruption_and_inconsistent_headers() {
        let zip = archive(&[FILES[0]], false);
        for end in 0..zip.len() {
            assert!(windows_exe(&zip[..end]).is_err());
        }
        let central = 30 + FILES[0].len() + FILE.len();
        for at in [
            0,
            30,
            39,
            central,
            central + 42,
            central + 46,
            zip.len() - 6,
        ] {
            let mut bad = zip.clone();
            bad[at] ^= 1;
            assert!(windows_exe(&bad).is_err());
        }
    }

    #[test]
    fn bounds_inflation_even_when_both_headers_lie() {
        let zip = archive(&[FILES[0]], true);
        let central = zip.len() - 22 - 46 - FILES[0].len();
        for n in [0, 1, FILE.len() + 1, MAX_FILE + 1, u32::MAX as usize] {
            let mut bad = zip.clone();
            for at in [22, central + 24] {
                bad[at..at + 4].copy_from_slice(&(n as u32).to_le_bytes());
            }
            assert!(windows_exe(&bad).is_err());
        }
    }

    #[test]
    fn published_windows_archive() {
        let Some(path) = std::env::var_os("RFLOW_TEST_ZIP") else {
            return;
        };
        let bytes = windows_exe(&std::fs::read(path).unwrap()).unwrap();
        assert!(bytes.starts_with(b"MZ"));
        if let Some(expected) = std::env::var_os("RFLOW_UPDATE_TO") {
            assert!(bytes == std::fs::read(expected).unwrap());
        }
    }
}
