//! Authenticate the exact bytes that will be staged for elevated startup.
use std::ptr::{null, null_mut};
use windows_sys::Win32::Security::Cryptography::*;

const DOMAIN: &[u8] = b"RFlow Windows release v1\0";
const RELEASE_KEY: &[u8; 64] = include_bytes!("../../packaging/windows/release.pub");

pub(super) fn verified_version(executable: &[u8], signature: &[u8]) -> Option<[u16; 3]> {
    verify(RELEASE_KEY, executable, signature)
}

fn digest(version: &[u8], executable: &[u8]) -> Option<[u8; 32]> {
    let len = u32::try_from(executable.len()).ok()?;
    if len == 0 {
        return None;
    }
    let mut hash = null_mut();
    let mut out = [0; 32];
    // Let CNG own the hash state. Feed the file directly without copying it.
    unsafe {
        if BCryptCreateHash(
            BCRYPT_SHA256_ALG_HANDLE,
            &mut hash,
            null_mut(),
            0,
            null(),
            0,
            0,
        ) != 0
        {
            return None;
        }
        let ok = BCryptHashData(hash, DOMAIN.as_ptr(), DOMAIN.len() as u32, 0) == 0
            && BCryptHashData(hash, version.as_ptr(), version.len() as u32, 0) == 0
            && BCryptHashData(hash, executable.as_ptr(), len, 0) == 0
            && BCryptFinishHash(hash, out.as_mut_ptr(), out.len() as u32, 0) == 0;
        BCryptDestroyHash(hash);
        ok.then_some(out)
    }
}

fn verify(public: &[u8; 64], executable: &[u8], signature: &[u8]) -> Option<[u16; 3]> {
    // Three little-endian u16s followed by an IEEE P1363 signature (r || s).
    let record: &[u8; 70] = signature.try_into().ok()?;
    let (version, sig) = record.split_at(6);
    let hash = digest(version, executable)?;

    // BCRYPT_ECCKEY_BLOB header followed by big-endian X and Y coordinates.
    let mut blob = [0; 72];
    blob[..4].copy_from_slice(&BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
    blob[4..8].copy_from_slice(&32u32.to_le_bytes());
    blob[8..].copy_from_slice(public);
    let mut key = null_mut();
    unsafe {
        if BCryptImportKeyPair(
            BCRYPT_ECDSA_P256_ALG_HANDLE,
            null_mut(),
            BCRYPT_ECCPUBLIC_BLOB,
            &mut key,
            blob.as_ptr(),
            blob.len() as u32,
            0,
        ) != 0
        {
            return None;
        }
        let status = BCryptVerifySignature(
            key,
            null(),
            hash.as_ptr(),
            hash.len() as u32,
            sig.as_ptr(),
            sig.len() as u32,
            0,
        );
        BCryptDestroyKey(key);
        if status != 0 {
            return None;
        }
    }
    Some(std::array::from_fn(|i| {
        u16::from_le_bytes([version[2 * i], version[2 * i + 1]])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Independent .NET ECDsa.SignData fixture with a disposable test key.
    const FILE: &[u8] = b"RFlow verification fixture";
    const TEST_KEY: &[u8; 64] = &[
        0x9a, 0x19, 0xfc, 0x42, 0x22, 0x32, 0x40, 0xd4, 0x53, 0x4c, 0x6d, 0xbc, 0xf5, 0xee, 0x1d,
        0x0b, 0xe7, 0x2f, 0x0a, 0x41, 0x1f, 0xa7, 0xce, 0xbe, 0x76, 0x22, 0x9b, 0x6e, 0xa2, 0x5f,
        0x70, 0xff, 0xeb, 0xe2, 0x66, 0x4f, 0x16, 0x54, 0x6c, 0xa3, 0x7d, 0x2a, 0x61, 0x96, 0xad,
        0x6e, 0x04, 0xf7, 0x2b, 0x2a, 0xae, 0x8b, 0x68, 0x39, 0x98, 0x4d, 0x9c, 0xf9, 0xa9, 0x63,
        0xa7, 0x50, 0x5f, 0xe8,
    ];
    const RECORD: [u8; 70] = [
        0x03, 0x00, 0x02, 0x01, 0x01, 0x00, 0x18, 0xdd, 0xe3, 0x2c, 0x92, 0x43, 0xbd, 0x0c, 0xba,
        0xa1, 0xff, 0x30, 0x61, 0xbc, 0x21, 0x55, 0x08, 0x9b, 0x8a, 0x80, 0xe4, 0x0f, 0xf4, 0x98,
        0x6a, 0x71, 0x15, 0x54, 0x0b, 0xda, 0x54, 0xb6, 0x96, 0xd1, 0xc7, 0x1f, 0x48, 0x67, 0x03,
        0x5b, 0x63, 0xca, 0xe0, 0xcc, 0x15, 0x46, 0x94, 0x34, 0x4d, 0x93, 0x36, 0xcc, 0x8d, 0x2b,
        0x1d, 0x08, 0x6a, 0xca, 0xa2, 0x11, 0x5c, 0x54, 0x3f, 0x5c,
    ];

    #[test]
    fn only_the_pinned_key_can_authorize_an_update() {
        assert_eq!(verify(TEST_KEY, FILE, &RECORD), Some([3, 258, 1]));
        assert_eq!(verified_version(FILE, &RECORD), None);
    }

    #[test]
    fn rejects_tampered_files_versions_and_signatures() {
        assert_eq!(verify(TEST_KEY, b"", &RECORD), None);
        assert_eq!(verify(TEST_KEY, &FILE[..FILE.len() - 1], &RECORD), None);
        let mut modified = FILE.to_vec();
        modified[0] ^= 1;
        assert_eq!(verify(TEST_KEY, &modified, &RECORD), None);
        assert_eq!(verify(TEST_KEY, FILE, &RECORD[..69]), None);
        let mut extended = RECORD.to_vec();
        extended.push(0);
        assert_eq!(verify(TEST_KEY, FILE, &extended), None);
        for i in 0..RECORD.len() {
            let mut altered = RECORD;
            altered[i] ^= 1;
            assert_eq!(verify(TEST_KEY, FILE, &altered), None);
        }
    }
}
