//! Fetching a file over HTTP, with the library the browser engine itself uses. Blocking: call it
//! from a worker thread.

use gtk::gio;
use gtk::gio::prelude::*;
use soup::prelude::*;

const AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) Drift";

/// GETs `url`, following redirects, with no more than `limit` bytes back.
pub fn get(url: &str, limit: usize) -> Result<Vec<u8>, String> {
    get_telling(url, limit, |_| {})
}

/// The same, telling `so_far` how many bytes have come each time more do.
pub fn get_telling(url: &str, limit: usize, so_far: impl FnMut(usize)) -> Result<Vec<u8>, String> {
    let offline = "Couldn't reach the server. Check your connection.";
    let message = asked("GET", url)?;
    // Something asked for securely isn't taken from a server that isn't.
    let secure = url.starts_with("https://");
    let stream = session(AGENT, 30).send(&message, gio::Cancellable::NONE).map_err(|_| offline.to_string())?;
    if secure && message.uri().is_none_or(|uri| uri.scheme() != "https") {
        return Err("The server sent us somewhere that isn't secure.".into());
    }
    let status = message.status_code();
    if status != 200 {
        return Err(format!("The server answered {status}."));
    }
    read(&stream, limit, "The download stopped.", so_far)
}

fn session(agent: &str, patience: u32) -> soup::Session {
    // It keeps no cookies unless it's given somewhere to keep them.
    soup::Session::builder().user_agent(agent).timeout(patience).build()
}

fn asked(verb: &str, url: &str) -> Result<soup::Message, String> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("Not a web address.".into());
    }
    soup::Message::new(verb, url).map_err(|_| "Not a web address.".to_string())
}

fn read(stream: &gio::InputStream, limit: usize, broken: &str, mut so_far: impl FnMut(usize)) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let read = stream.read(&mut chunk, gio::Cancellable::NONE).map_err(|_| broken.to_string())?;
        if read == 0 {
            return Ok(body);
        }
        body.extend_from_slice(&chunk[..read]);
        if body.len() > limit {
            return Err("The file is larger than expected.".into());
        }
        so_far(body.len());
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
    /// Which version of a synced document it is, from the sync service.
    pub revision: Option<u64>,
    pub body: Vec<u8>,
}

/// GETs `url` once, with `headers` of the caller's own, or POSTs `body` to it if there is one.
/// Redirects are handed back rather than followed, and no cookies are kept: what's sent is what's
/// in `headers`.
pub fn exchange(url: &str, agent: Option<&str>, headers: &[(&str, String)], body: Option<&[u8]>, limit: usize) -> Result<Reply, String> {
    request(if body.is_some() { "POST" } else { "GET" }, url, agent, headers, body, limit)
}

/// The same, with a `verb` of the caller's.
pub fn request(verb: &str, url: &str, agent: Option<&str>, headers: &[(&str, String)], body: Option<&[u8]>, limit: usize) -> Result<Reply, String> {
    let offline = "Couldn't reach the server.";
    let message = asked(verb, url.split('#').next().unwrap_or(url))?;
    if let Some(body) = body {
        // What kind of thing it is, is among the headers.
        message.set_request_body_from_bytes(None, Some(&gtk::glib::Bytes::from(body)));
    }
    message.set_flags(soup::MessageFlags::NO_REDIRECT);
    if let Some(asking) = message.request_headers() {
        for (name, value) in headers {
            asking.replace(name, value);
        }
    }
    let stream = session(agent.unwrap_or(AGENT), 20).send(&message, gio::Cancellable::NONE).map_err(|_| offline.to_string())?;
    let said = message.response_headers();
    let header = |name: &str| said.as_ref().and_then(|said| said.one(name)).map(|value| value.to_string()).unwrap_or_default();
    Ok(Reply {
        status: message.status_code(),
        kind: header("Content-Type"),
        location: header("Location"),
        etag: header("ETag"),
        modified: header("Last-Modified"),
        revision: header("Sync-Revision").parse().ok(),
        body: read(&stream, limit, offline, |_| {})?,
    })
}
