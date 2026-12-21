//! Fetching a file over HTTP, with Windows' own client. Blocking: call it from a worker thread.

use crate::util::wide;
use std::ffi::c_void;
use windows::Win32::Networking::WinHttp::*;
use windows::core::PCWSTR;

/// Closes a WinHTTP handle when it goes.
struct Net(*mut c_void);

impl Drop for Net {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// GETs `url`, following redirects, with no more than `limit` bytes back.
pub fn get(url: &str, limit: usize) -> Result<Vec<u8>, String> {
    get_telling(url, limit, |_| {})
}

/// The same, telling `so_far` how many bytes have come each time more do.
pub fn get_telling(url: &str, limit: usize, mut so_far: impl FnMut(usize)) -> Result<Vec<u8>, String> {
    let (secure, rest) = match url.strip_prefix("https://") {
        Some(rest) => (true, rest),
        None => (false, url.strip_prefix("http://").ok_or("Not a web address.")?),
    };
    let (host, path) = match rest.split_once('/') {
        Some((host, path)) => (host, format!("/{path}")),
        None => (rest, "/".to_string()),
    };
    let (host, port) = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|byte| byte.is_ascii_digit()) => (name, port.parse().unwrap_or(443)),
        _ => (host, if secure { 443 } else { 80 }),
    };
    let offline = || "Couldn't reach the server. Check your connection.".to_string();
    unsafe {
        let agent = wide("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Drift");
        let session = Net(WinHttpOpen(PCWSTR(agent.as_ptr()), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0));
        if session.0.is_null() {
            return Err(offline());
        }
        // Each step gives up rather than wait for ever: resolving, connecting, sending, each read.
        let _ = WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 30_000);
        let host = wide(host);
        let connection = Net(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), port, 0));
        if connection.0.is_null() {
            return Err(offline());
        }
        let (verb, path) = (wide("GET"), wide(&path));
        let flags = if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let request = Net(WinHttpOpenRequest(connection.0, PCWSTR(verb.as_ptr()), PCWSTR(path.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags));
        if request.0.is_null() {
            return Err(offline());
        }
        // Let the server send it compressed.
        let unpack = (WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE).to_ne_bytes();
        let _ = WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DECOMPRESSION, Some(&unpack));
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(|_| offline())?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|_| offline())?;
        let (mut status, mut size) = (0u32, 4u32);
        WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut status as *mut u32 as *mut c_void), &mut size, std::ptr::null_mut()).map_err(|_| offline())?;
        if status != 200 {
            return Err(format!("The server answered {status}."));
        }
        let mut body = Vec::new();
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            let mut read = 0u32;
            WinHttpReadData(request.0, chunk.as_mut_ptr() as *mut c_void, chunk.len() as u32, &mut read).map_err(|_| "The download stopped.".to_string())?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > limit {
                return Err("The file is larger than expected.".into());
            }
            so_far(body.len());
        }
        Ok(body)
    }
}

/// What a server answered, whatever it answered.
pub struct Reply {
    pub status: u32,
    /// The kind of thing it says the body is.
    pub kind: String,
    /// Where it sends the asker instead, for a redirect.
    pub location: String,
    pub etag: String,
    pub modified: String,
    /// The headers asked for by name, in the order they were asked for: empty where there was none.
    pub named: Vec<String>,
    pub body: Vec<u8>,
}

/// Asks for `url` once, with `headers` of the caller's own: a GET or, with a `body`, a POST. Redirects are handed back rather than
/// followed, and no cookies are kept: what's sent is what's in `headers`.
pub fn exchange(url: &str, agent: Option<&str>, headers: &[(&str, String)], body: Option<&[u8]>, limit: usize) -> Result<Reply, String> {
    request(if body.is_some() { "POST" } else { "GET" }, url, agent, headers, body, limit, &[])
}

/// The same, with the `verb` given, and the headers named in `read` brought back in `named`.
pub fn request(verb: &str, url: &str, agent: Option<&str>, headers: &[(&str, String)], body: Option<&[u8]>, limit: usize, read: &[&str]) -> Result<Reply, String> {
    let (secure, rest) = match url.strip_prefix("https://") {
        Some(rest) => (true, rest),
        None => (false, url.strip_prefix("http://").ok_or("Not a web address.")?),
    };
    let rest = rest.split('#').next().unwrap_or(rest);
    let cut = rest.find(['/', '?']).unwrap_or(rest.len());
    let (host, path) = (&rest[..cut], &rest[cut..]);
    let path = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
    let usual = if secure { 443 } else { 80 };
    let (host, port) = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|byte| byte.is_ascii_digit()) => (name, port.parse().unwrap_or(usual)),
        _ => (host, usual),
    };
    let offline = || "Couldn't reach the server.".to_string();
    unsafe {
        let agent = wide(agent.unwrap_or("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Drift"));
        let session = Net(WinHttpOpen(PCWSTR(agent.as_ptr()), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0));
        if session.0.is_null() {
            return Err(offline());
        }
        let _ = WinHttpSetTimeouts(session.0, 8_000, 8_000, 10_000, 20_000);
        let host = wide(host);
        let connection = Net(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), port, 0));
        if connection.0.is_null() {
            return Err(offline());
        }
        let (verb, path) = (wide(verb), wide(&path));
        let flags = if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let request = Net(WinHttpOpenRequest(connection.0, PCWSTR(verb.as_ptr()), PCWSTR(path.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags));
        if request.0.is_null() {
            return Err(offline());
        }
        let unpack = (WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE).to_ne_bytes();
        let _ = WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DECOMPRESSION, Some(&unpack));
        // A redirect followed here would take the headers along, whoever it led to.
        let without = (WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES).to_ne_bytes();
        WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&without)).map_err(|_| offline())?;
        for (name, value) in headers {
            let line: Vec<u16> = format!("{name}: {value}").encode_utf16().collect();
            WinHttpAddRequestHeaders(request.0, &line, WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE).map_err(|_| offline())?;
        }
        let size = body.map_or(0, |body| body.len() as u32);
        WinHttpSendRequest(request.0, None, body.map(|body| body.as_ptr() as *const c_void), size, size, 0).map_err(|_| offline())?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|_| offline())?;
        let (mut status, mut size) = (0u32, 4u32);
        WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut status as *mut u32 as *mut c_void), &mut size, std::ptr::null_mut()).map_err(|_| offline())?;
        let header = |which: u32| {
            let mut text = vec![0u16; 4096];
            let mut size = (text.len() * 2) as u32;
            match WinHttpQueryHeaders(request.0, which, PCWSTR::null(), Some(text.as_mut_ptr() as *mut c_void), &mut size, std::ptr::null_mut()) {
                Ok(()) => String::from_utf16_lossy(&text[..(size as usize / 2).min(text.len())]).trim_end_matches('\0').to_string(),
                Err(_) => String::new(),
            }
        };
        let named = read
            .iter()
            .map(|name| {
                let name = wide(name);
                let mut text = vec![0u16; 1024];
                let mut size = (text.len() * 2) as u32;
                match WinHttpQueryHeaders(request.0, WINHTTP_QUERY_CUSTOM, PCWSTR(name.as_ptr()), Some(text.as_mut_ptr() as *mut c_void), &mut size, std::ptr::null_mut()) {
                    Ok(()) => String::from_utf16_lossy(&text[..(size as usize / 2).min(text.len())]).trim_end_matches('\0').to_string(),
                    Err(_) => String::new(),
                }
            })
            .collect();
        let mut reply = Reply {
            named,
            status,
            kind: header(WINHTTP_QUERY_CONTENT_TYPE),
            location: header(WINHTTP_QUERY_LOCATION),
            etag: header(WINHTTP_QUERY_ETAG),
            modified: header(WINHTTP_QUERY_LAST_MODIFIED),
            body: Vec::new(),
        };
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            let mut read = 0u32;
            WinHttpReadData(request.0, chunk.as_mut_ptr() as *mut c_void, chunk.len() as u32, &mut read).map_err(|_| offline())?;
            if read == 0 {
                break;
            }
            reply.body.extend_from_slice(&chunk[..read as usize]);
            if reply.body.len() > limit {
                return Err("The answer is larger than expected.".into());
            }
        }
        Ok(reply)
    }
}
