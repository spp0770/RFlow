//! Fetch one public RFlow archive into memory. Neither the release metadata
//! nor an HTTP redirect can supply the initial URL, credentials or a command.
use std::time::{Duration, Instant};

const LIMIT: usize = 16 * 1024 * 1024;
const MAX_URL: usize = 8192;
const MAX_REDIRECTS: usize = 3;
const TIMEOUT: Duration = Duration::from_secs(90);
const INVALID: &str = "Invalid RFlow package name or download address.";
const NETWORK: &str = "Couldn’t download RFlow. Check your connection and try again.";
const VERIFY: &str = "The download failed verification. Nothing was installed.";

pub(super) fn package(
    tag: &str,
    filename: &str,
    digest: &[u8; 32],
) -> Result<Vec<u8>, &'static str> {
    let url = release_url(tag, filename)?;
    let archive = follow(url, request)?;
    verify(&archive, digest)?;
    Ok(archive)
}

fn release_url(tag: &str, filename: &str) -> Result<String, &'static str> {
    let suffix = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "windows-x64.zip",
        ("linux", "x86_64") => "linux-x64.tar.gz",
        ("linux", "aarch64") => "linux-arm64.tar.gz",
        _ => return Err(INVALID),
    };
    if tag.strip_prefix('v').and_then(super::version).is_none()
        || filename != format!("RFlow-{tag}-{suffix}")
    {
        return Err(INVALID);
    }
    Ok(format!(
        "https://github.com/spp0770/RFlow/releases/download/{tag}/{filename}"
    ))
}

enum Reply {
    Redirect(String),
    Body(Vec<u8>),
}

// Each transport makes exactly one GET per call. Check every hop before
// passing anything to the network stack, including the first request.
fn follow(
    mut url: String,
    mut get: impl FnMut(&str, &str, Instant) -> Result<Reply, &'static str>,
) -> Result<Vec<u8>, &'static str> {
    let start = Instant::now();
    for _ in 0..=MAX_REDIRECTS {
        if start.elapsed() >= TIMEOUT {
            return Err(NETWORK);
        }
        let target = url.strip_prefix("https://").ok_or(INVALID)?;
        let (host, path) = target.split_at(target.find('/').ok_or(INVALID)?);
        if url.len() > MAX_URL
            || !matches!(host, "github.com" | "release-assets.githubusercontent.com")
            || path.starts_with("//")
            || !path
                .bytes()
                .all(|b| b.is_ascii_graphic() && !matches!(b, b'\\' | b'#' | b'"'))
        {
            return Err(INVALID);
        }
        match get(host, path, start)? {
            Reply::Redirect(next) => url = next,
            Reply::Body(bytes) => return Ok(bytes),
        }
    }
    Err(INVALID)
}

fn verify(data: &[u8], expected: &[u8; 32]) -> Result<(), &'static str> {
    if data.is_empty() || data.len() > LIMIT || sha256(data)? != *expected {
        return Err(VERIFY);
    }
    Ok(())
}

#[cfg(windows)]
fn sha256(data: &[u8]) -> Result<[u8; 32], &'static str> {
    use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    let mut digest = [0; 32];
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            std::ptr::null(),
            0,
            data.as_ptr(),
            data.len() as u32,
            digest.as_mut_ptr(),
            digest.len() as u32,
        )
    };
    (status == 0).then_some(digest).ok_or(VERIFY)
}

#[cfg(windows)]
fn request(host: &str, path: &str, start: Instant) -> Result<Reply, &'static str> {
    use std::{
        ffi::c_void,
        ptr::{null, null_mut},
    };
    use windows_sys::{Win32::Networking::WinHttp::*, core::w};

    struct Http(*mut c_void);
    impl Http {
        fn new(raw: *mut c_void) -> Result<Self, &'static str> {
            if raw.is_null() {
                Err(NETWORK)
            } else {
                Ok(Self(raw))
            }
        }
    }
    impl Drop for Http {
        fn drop(&mut self) {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
    let host: Vec<u16> = host.encode_utf16().chain([0]).collect();
    let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
    unsafe {
        let session = Http::new(WinHttpOpen(
            w!("RFlow"),
            WINHTTP_ACCESS_TYPE_NO_PROXY,
            null(),
            null(),
            0,
        ))?;
        if WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 10000) == 0 {
            return Err(NETWORK);
        }
        let conn = Http::new(WinHttpConnect(session.0, host.as_ptr(), 443, 0))?;
        let req = Http::new(WinHttpOpenRequest(
            conn.0,
            w!("GET"),
            path.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE | WINHTTP_FLAG_ESCAPE_DISABLE_QUERY,
        ))?;
        let disabled =
            WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS;
        if WinHttpSetOption(
            req.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            (&raw const disabled).cast(),
            4,
        ) == 0
            || WinHttpSendRequest(req.0, null(), 0, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(req.0, null_mut()) == 0
        {
            return Err(NETWORK);
        }
        let mut status = 0u32;
        let mut size = 4;
        if WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut status).cast(),
            &mut size,
            null_mut(),
        ) == 0
        {
            return Err(NETWORK);
        }
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let mut location = [0u16; MAX_URL + 1];
            size = size_of_val(&location) as u32;
            if WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_LOCATION,
                null(),
                location.as_mut_ptr().cast(),
                &mut size,
                null_mut(),
            ) == 0
            {
                return Err(INVALID);
            }
            let url = String::from_utf16(&location[..size as usize / 2]).map_err(|_| INVALID)?;
            return Ok(Reply::Redirect(url));
        }
        if status != 200 {
            return Err(NETWORK);
        }
        let mut data = Vec::new();
        let mut chunk = [0u8; 32768];
        loop {
            let mut n = 0;
            if start.elapsed() >= TIMEOUT
                || WinHttpReadData(req.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut n)
                    == 0
            {
                return Err(NETWORK);
            }
            if n == 0 {
                return Ok(Reply::Body(data));
            }
            if data.len() + n as usize > LIMIT {
                return Err(VERIFY);
            }
            data.extend_from_slice(&chunk[..n as usize]);
        }
    }
}

#[cfg(target_os = "linux")]
fn request(host: &str, path: &str, start: Instant) -> Result<Reply, &'static str> {
    use std::{
        io::Read,
        process::{Command, Stdio},
    };
    // Disable curlrc, proxies from the environment, globbing and automatic
    // redirects. Capture the next URL separately from the binary response.
    let seconds = TIMEOUT.saturating_sub(start.elapsed()).as_secs().max(1);
    let mut child = Command::new("/usr/bin/curl")
        .env_clear()
        .args([
            "-q",
            "--fail",
            "--silent",
            "--globoff",
            "--proto",
            "=https",
            "--connect-timeout",
            "5",
            "--max-time",
            &seconds.to_string(),
            "--max-filesize",
            &LIMIT.to_string(),
            "--user-agent",
            "RFlow",
            "--write-out",
            "\n%{http_code}\n%{redirect_url}",
            "--url",
            &format!("https://{host}{path}"),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Install curl to download RFlow.")?;
    // Older curl versions may not honor max-filesize for chunked bodies.
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or(NETWORK)?
        .take((LIMIT + MAX_URL + 6) as u64)
        .read_to_end(&mut bytes);
    if !child.wait().map_err(|_| NETWORK)?.success() || read.is_err() {
        return Err(NETWORK);
    }
    curl_reply(bytes)
}

#[cfg(any(test, target_os = "linux"))]
fn curl_reply(mut bytes: Vec<u8>) -> Result<Reply, &'static str> {
    let mut parts = bytes.rsplitn(3, |&b| b == b'\n');
    let redirect = parts.next().ok_or(NETWORK)?;
    let code = parts.next().ok_or(NETWORK)?;
    let len = parts.next().ok_or(NETWORK)?.len();
    if len > LIMIT || redirect.len() > MAX_URL {
        return Err(INVALID);
    }
    match code {
        b"200" if redirect.is_empty() => {
            bytes.truncate(len);
            Ok(Reply::Body(bytes))
        }
        b"301" | b"302" | b"303" | b"307" | b"308" => Ok(Reply::Redirect(
            std::str::from_utf8(redirect).map_err(|_| INVALID)?.into(),
        )),
        _ => Err(NETWORK),
    }
}

#[cfg(target_os = "linux")]
fn sha256(data: &[u8]) -> Result<[u8; 32], &'static str> {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let mut child = Command::new("/usr/bin/sha256sum")
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Install sha256sum to verify updates.")?;
    let written = child
        .stdin
        .take()
        .is_some_and(|mut pipe| pipe.write_all(data).is_ok());
    let out = child.wait_with_output().map_err(|_| VERIFY)?;
    if !written || !out.status.success() {
        return Err(VERIFY);
    }
    decode_hex(out.stdout.get(..64).ok_or(VERIFY)?)
}

pub(super) fn decode_hex(s: &[u8]) -> Result<[u8; 32], &'static str> {
    if s.len() != 64 || !s.iter().all(u8::is_ascii_hexdigit) {
        return Err(VERIFY);
    }
    let mut digest = [0; 32];
    for (byte, pair) in digest.iter_mut().zip(s.as_chunks::<2>().0) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).map_err(|_| VERIFY)?, 16)
            .map_err(|_| VERIFY)?;
    }
    Ok(digest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curl_preserves_binary_data_and_rejects_bad_status() {
        let body = b"PK\n302\nhttps://example.org/\xff\0\n";
        let bytes = [body.as_slice(), b"\n200\n"].concat();
        assert!(matches!(curl_reply(bytes), Ok(Reply::Body(data)) if data == body));
        let bytes = b"redirect notice\n302\nhttps://github.com/download".to_vec();
        assert!(
            matches!(curl_reply(bytes), Ok(Reply::Redirect(url)) if url == "https://github.com/download")
        );
        for raw in [
            "",
            "missing status",
            "\n206\n",
            "\n404\n",
            "\n200\nhttps://example.org/",
        ] {
            assert!(curl_reply(raw.as_bytes().to_vec()).is_err());
        }
    }

    #[test]
    fn only_canonical_release_packages() {
        let file = if cfg!(windows) {
            "RFlow-v0.8.2-windows-x64.zip"
        } else if cfg!(target_arch = "aarch64") {
            "RFlow-v0.8.2-linux-arm64.tar.gz"
        } else {
            "RFlow-v0.8.2-linux-x64.tar.gz"
        };
        assert_eq!(
            release_url("v0.8.2", file).unwrap(),
            format!("https://github.com/spp0770/RFlow/releases/download/v0.8.2/{file}")
        );
        for tag in [
            "v0.08.2",
            "0.8.2",
            "v0.8.2-beta",
            "v0.8.2/../v1.0.0",
            "v0.8.2?x",
        ] {
            assert!(release_url(tag, &file.replace("v0.8.2", tag)).is_err());
        }
        for name in [
            format!("../{file}"),
            format!("{file}?x"),
            file.replace("v0.8.2", "v0.8.3"),
        ] {
            assert!(release_url("v0.8.2", &name).is_err());
        }
    }

    #[test]
    fn checks_redirect_host_scheme_and_budget_before_connecting() {
        let start = "https://github.com/start";
        for next in [
            "http://github.com/file",
            "https://github.com.example.com/x",
            "https://github.com@evil.example/x",
            "https://github.com:443/x",
            "https://release-assets.githubusercontent.com.evil.example/a",
            "https://github.com//example.org/file",
            "https://github.com/x\\y",
            "https://github.com/x\r\nCookie: abc",
            "https://github.com/x#other",
            "/relative",
        ] {
            let mut calls = 0;
            let result = follow(start.into(), |_, _, _| {
                calls += 1;
                Ok(Reply::Redirect(next.into()))
            });
            assert_eq!(result, Err(INVALID));
            assert_eq!(calls, 1);
        }
        let result = follow(start.into(), |host, path, _| {
            if host == "github.com" {
                return Ok(Reply::Redirect(
                    "https://release-assets.githubusercontent.com/a?sig=x%2By%3D".into(),
                ));
            }
            assert_eq!(path, "/a?sig=x%2By%3D");
            Ok(Reply::Body(vec![1]))
        });
        assert_eq!(result, Ok(vec![1]));
        let mut calls = 0;
        assert_eq!(
            follow(start.into(), |_, _, _| {
                calls += 1;
                Ok(Reply::Redirect(start.into()))
            }),
            Err(INVALID)
        );
        assert_eq!(calls, MAX_REDIRECTS + 1);
    }

    #[test]
    fn rejects_empty_or_altered_archives() {
        let digest =
            decode_hex(b"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
                .unwrap();
        assert_eq!(verify(b"abc", &digest), Ok(()));
        assert_eq!(verify(b"abd", &digest), Err(VERIFY));
        assert_eq!(verify(b"", &digest), Err(VERIFY));
        assert_eq!(verify(&vec![0; LIMIT + 1], &digest), Err(VERIFY));
    }

    #[test]
    #[ignore = "set RFLOW_LIVE_DOWNLOAD=1 to fetch and verify the public v0.8.2 archive in memory"]
    #[cfg(target_arch = "x86_64")]
    fn live_download() {
        if std::env::var("RFLOW_LIVE_DOWNLOAD").as_deref() != Ok("1") {
            return;
        }
        let (file, hash) = if cfg!(windows) {
            (
                "RFlow-v0.8.2-windows-x64.zip",
                b"FAE5F3E588832B9EF4961DFC0A8C6EA7D490821AF243ED7CBF804C00A309D1AC",
            )
        } else {
            (
                "RFlow-v0.8.2-linux-x64.tar.gz",
                b"86298183842EBE958383CA8832631F0DE87DEB51BDE097E21C95348834C32456",
            )
        };
        let bytes = package("v0.8.2", file, &decode_hex(hash).unwrap()).unwrap();
        assert!(bytes.starts_with(if cfg!(windows) { b"PK" } else { b"\x1f\x8b" }));
        println!("Verified {file} ({} bytes)", bytes.len());
    }
}
