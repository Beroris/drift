//! What Drift says to a website when it goes for a file itself, and how it reads the answer: plain
//! HTTP/1.1, one question to a connection. See fetch.rs, which decides where to go, and line.rs, which
//! makes the connection.
//!
//! What a site says is taken strictly. An answer that can't be read, or that says two things at once, is
//! an error, and a file that ends early never passes for a whole one.

use std::io::{BufRead, Error, ErrorKind, Read, Result};

/// The most the start of an answer may take up.
const MOST_HEAD: u64 = 256 * 1024;

fn wrong(why: &str) -> Error {
    Error::new(ErrorKind::InvalidData, why)
}

/// The question: `GET` for an address on `host`, with these headers. None if any of it isn't fit to send,
/// so that nothing in an address or a sign-in can pass for another header.
pub fn question(address: &str, host: &str, headers: &[(&str, &str)]) -> Option<Vec<u8>> {
    let rest = address.split_once("://")?.1;
    let path = rest.find(['/', '?']).map_or("", |at| &rest[at..]).split('#').next().unwrap_or("");
    let path = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
    let plain = |text: &str| text.bytes().all(|each| (0x21..0x7f).contains(&each));
    if !plain(&path) || !plain(host) || host.is_empty() || headers.iter().any(|(_, value)| value.chars().any(char::is_control)) {
        return None;
    }
    let mut asked = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    for (name, value) in headers.iter().filter(|(_, value)| !value.is_empty()) {
        asked.push_str(&format!("{name}: {value}\r\n"));
    }
    asked.push_str("\r\n");
    Some(asked.into_bytes())
}

/// How much of a file there is to come.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Extent {
    /// The site has said how many bytes.
    Bytes(u64),
    /// In pieces, the last of which says that it is.
    Pieces,
    /// Until the site closes the connection, which looks the same when it breaks.
    Unsaid,
}

/// The start of an answer.
#[derive(Debug)]
pub struct Head {
    pub status: u32,
    headers: Vec<(String, String)>,
}

impl Head {
    /// Reads it, passing over any that only say the real one is coming.
    pub fn read(from: &mut impl BufRead) -> Result<Head> {
        let mut left = MOST_HEAD;
        loop {
            let first = line(from, &mut left)?;
            let mut parts = first.splitn(3, ' ');
            let (kind, status) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            if !matches!(kind, "HTTP/1.1" | "HTTP/1.0") || status.len() != 3 {
                return Err(wrong("not an answer"));
            }
            let status: u32 = status.parse().map_err(|_| wrong("not an answer"))?;
            let mut headers = Vec::new();
            loop {
                let each = line(from, &mut left)?;
                if each.is_empty() {
                    break;
                }
                let (name, value) = each.split_once(':').filter(|(name, _)| !name.is_empty() && !name.contains([' ', '\t'])).ok_or_else(|| wrong("a header that can't be read"))?;
                headers.push((name.to_ascii_lowercase(), value.trim().to_string()));
            }
            // It would go on in another language.
            if status == 101 {
                return Err(wrong("not an answer"));
            }
            if status >= 200 {
                return Ok(Head { status, headers });
            }
        }
    }

    /// The first header by this name, which is in small letters.
    pub fn one(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(each, _)| each == name).map(|(_, value)| value.as_str())
    }

    /// How much is to come after it.
    pub fn extent(&self) -> Result<Extent> {
        let all = |name: &str| self.headers.iter().filter(|(each, _)| each == name).flat_map(|(_, value)| value.split(',')).map(|each| each.trim().to_ascii_lowercase()).collect::<Vec<_>>();
        let ways = all("transfer-encoding");
        if !ways.is_empty() {
            return if ways == ["chunked"] { Ok(Extent::Pieces) } else { Err(wrong("sent in a way that isn't known")) };
        }
        let lengths = all("content-length");
        let Some(first) = lengths.first() else { return Ok(Extent::Unsaid) };
        if lengths.iter().any(|each| each != first) || !first.bytes().all(|each| each.is_ascii_digit()) {
            return Err(wrong("two lengths"));
        }
        first.parse().map(Extent::Bytes).map_err(|_| wrong("a length that can't be read"))
    }
}

/// One line, without its end.
fn line(from: &mut impl BufRead, left: &mut u64) -> Result<String> {
    let mut bytes = Vec::new();
    let read = from.by_ref().take(*left).read_until(b'\n', &mut bytes)? as u64;
    *left -= read;
    if bytes.pop() != Some(b'\n') {
        return Err(if *left == 0 { wrong("too much before the file") } else { ErrorKind::UnexpectedEof.into() });
    }
    if bytes.last() == Some(&b'\r') {
        bytes.pop();
    }
    // Names of files come as they are, in whatever letters.
    Ok(String::from_utf8(bytes).unwrap_or_else(|bytes| bytes.into_bytes().into_iter().map(char::from).collect()))
}

/// The file itself, after the [`Head`]. Reading it to its end without an error means that all of it came,
/// unless its extent was [`Extent::Unsaid`].
pub struct Body<R> {
    from: R,
    extent: Extent,
    /// What's left of the piece that's being read, and whether one has been.
    piece: u64,
    begun: bool,
    over: bool,
}

impl<R: BufRead> Body<R> {
    pub fn new(from: R, extent: Extent) -> Self {
        Body { from, extent, piece: if let Extent::Bytes(length) = extent { length } else { 0 }, begun: false, over: false }
    }

    /// Reads up to the next piece.
    fn next(&mut self) -> Result<()> {
        if self.begun && !line(&mut self.from, &mut 2)?.is_empty() {
            return Err(wrong("a piece that's longer than it says"));
        }
        self.begun = true;
        let size = line(&mut self.from, &mut 4096)?;
        let size = size.split(';').next().unwrap_or("").trim();
        if size.is_empty() || size.len() > 15 || !size.bytes().all(|each| each.is_ascii_hexdigit()) {
            return Err(wrong("a piece that can't be read"));
        }
        self.piece = u64::from_str_radix(size, 16).map_err(|_| wrong("a piece that can't be read"))?;
        if self.piece == 0 {
            // Anything it adds at the end is of no use here.
            let mut left = MOST_HEAD;
            while !line(&mut self.from, &mut left)?.is_empty() {}
            self.over = true;
        }
        Ok(())
    }
}

impl<R: BufRead> Read for Body<R> {
    fn read(&mut self, into: &mut [u8]) -> Result<usize> {
        if self.over || into.is_empty() {
            return Ok(0);
        }
        if self.extent == Extent::Unsaid {
            return self.from.read(into);
        }
        if self.piece == 0 {
            if self.extent == Extent::Pieces {
                self.next()?;
            } else {
                self.over = true;
            }
            if self.over {
                return Ok(0);
            }
        }
        let most = into.len().min(usize::try_from(self.piece).unwrap_or(usize::MAX));
        let read = self.from.read(&mut into[..most])?;
        if read == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        self.piece -= read as u64;
        Ok(read)
    }
}

/// A sign-in as WebKit keeps it.
#[derive(Clone, Default)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    /// With a dot first if it goes to the names under it as well.
    pub domain: String,
    pub path: String,
    /// Only for what the site's own pages ask for.
    pub strict: bool,
}

/// The sign-ins that go along to `address` on `host`, as a browser going there from a link would send
/// them. `alike` is whether it's all within the page's own site.
pub fn theirs(mut found: Vec<Cookie>, address: &str, host: &str, alike: bool) -> String {
    let path = address.split_once("://").map_or("", |(_, rest)| rest.find('/').map_or("/", |at| &rest[at..])).split(['?', '#']).next().unwrap_or("/");
    let fits = |cookie: &Cookie| {
        let domain = cookie.domain.to_ascii_lowercase();
        let named = match domain.strip_prefix('.') {
            Some(domain) => !domain.is_empty() && (host == domain || host.strip_suffix(domain).is_some_and(|rest| rest.ends_with('.'))),
            None => host == domain,
        };
        let under = path.strip_prefix(cookie.path.as_str()).is_some_and(|rest| rest.is_empty() || cookie.path.ends_with('/') || rest.starts_with('/'));
        let plain = |text: &str| !text.contains(';') && !text.chars().any(char::is_control);
        named && under && !cookie.path.is_empty() && address.starts_with("https://") && (alike || !cookie.strict) && plain(&cookie.name) && plain(&cookie.value)
    };
    found.retain(fits);
    // The ones for a deeper place come first.
    found.sort_by_key(|cookie| std::cmp::Reverse(cookie.path.len()));
    found.iter().map(|cookie| if cookie.name.is_empty() { cookie.value.clone() } else { format!("{}={}", cookie.name, cookie.value) }).collect::<Vec<_>>().join("; ")
}

/// Whether two hosts are surely of the same site, as sign-ins go by: the one is the other, or is under it.
/// Two beside each other, such as `cdn.` and `www.`, mostly are as well, but nothing here says so, and the
/// strictest sign-ins stay at home then.
pub fn related(one: &str, other: &str) -> bool {
    let under = |one: &str, other: &str| one.strip_suffix(other).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'));
    let bare = |host: &str| host.trim_end_matches('.').trim_start_matches("www.").to_ascii_lowercase();
    let (one, other) = (bare(one), bare(other));
    one.contains('.') && other.contains('.') && (under(&one, &other) || under(&other, &one))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(answer: &[u8]) -> Result<(Head, Vec<u8>)> {
        // A few bytes at a time, as they come over a network.
        let mut from = std::io::BufReader::with_capacity(3, answer);
        let head = Head::read(&mut from)?;
        let mut file = Vec::new();
        Body::new(from, head.extent()?).read_to_end(&mut file)?;
        Ok((head, file))
    }

    #[test]
    fn questions() {
        let asked = question("https://example.com/a%20b?c=/d#e", "example.com", &[("Accept", "*/*"), ("Cookie", "")]).unwrap();
        assert_eq!(asked, b"GET /a%20b?c=/d HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\nAccept: */*\r\n\r\n");
        assert!(question("https://example.com?q", "example.com", &[]).unwrap().starts_with(b"GET /?q HTTP/1.1\r\n"));
        assert!(question("https://example.com", "example.com", &[]).unwrap().starts_with(b"GET / HTTP/1.1\r\n"));
        assert_eq!(question("https://example.com/a b", "example.com", &[]), None);
        assert_eq!(question("https://example.com/", "example.com", &[("Cookie", "a=b\r\nX: y")]), None);
        assert_eq!(question("https://example.com/", "example.com\r\nX: y", &[]), None);
    }

    #[test]
    fn whole_files() {
        let (head, file) = all(b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Type: model/stl\r\n\r\nsolid and more").unwrap();
        assert_eq!((head.status, head.one("content-type"), file.as_slice()), (200, Some("model/stl"), &b"solid"[..]));
        assert_eq!(all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4;a=b\r\nsoli\r\n1\r\nd\r\n0\r\nX: y\r\n\r\n").unwrap().1, b"solid");
        assert_eq!(all(b"HTTP/1.0 200\r\n\r\nsolid").unwrap().1, b"solid");
        assert_eq!(all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").unwrap().1, b"");
        assert_eq!(all("HTTP/1.1 200 OK\r\nContent-Disposition: attachment; filename=\"mod\u{e8}le\"\r\n\r\n".as_bytes()).unwrap().0.one("content-disposition"), Some("attachment; filename=\"mod\u{e8}le\""));
    }

    #[test]
    fn broken_ones() {
        for cut in [&b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nsolid"[..], b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nsolid\r\n", b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n9\r\nsolid", b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nsolid\r\n0\r\n", b"HTTP/1.1 200 OK\r\nA: b\r\n", b""] {
            assert_eq!(all(cut).unwrap_err().kind(), ErrorKind::UnexpectedEof, "{}", String::from_utf8_lossy(cut));
        }
        for odd in [
            &b"SSH-2.0-hello\r\n\r\n"[..],
            b"HTTP/2 200\r\n\r\n",
            b"HTTP/1.1 101 Switching\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Length: 6\r\n\r\nsolid!",
            b"HTTP/1.1 200 OK\r\nContent-Length: +5\r\n\r\nsolid",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nno header\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nsolid!\r\n0\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n-1\r\nsolid",
        ] {
            assert_eq!(all(odd).unwrap_err().kind(), ErrorKind::InvalidData, "{}", String::from_utf8_lossy(odd));
        }
        let long = [b"HTTP/1.1 200 OK\r\nX: ".as_slice(), &vec![b'a'; MOST_HEAD as usize]].concat();
        assert_eq!(all(&long).unwrap_err().kind(), ErrorKind::InvalidData);
    }

    #[test]
    fn sign_ins_go_only_where_they_belong() {
        let one = |name: &str, domain: &str, path: &str, strict: bool| Cookie { name: name.into(), value: "1".into(), domain: domain.into(), path: path.into(), strict };
        let all = || {
            vec![
                one("own", "files.example.com", "/", false),
                one("wide", ".example.com", "/", false),
                one("deep", "files.example.com", "/private", false),
                one("strict", "files.example.com", "/", true),
                one("other", "example.net", "/", false),
                one("sibling", ".www.example.com", "/", false),
                one("near", ".xample.com", "/", false),
                Cookie { value: "1\r\nX: y".into(), ..one("bad", "files.example.com", "/", false) },
            ]
        };
        let at = |address: &str, host: &str, alike| theirs(all(), address, host, alike);
        assert_eq!(at("https://files.example.com/a", "files.example.com", true), "own=1; wide=1; strict=1");
        assert_eq!(at("https://files.example.com", "files.example.com", false), "own=1; wide=1");
        assert_eq!(at("https://files.example.com/private/a?b", "files.example.com", false), "deep=1; own=1; wide=1");
        assert_eq!(at("https://files.example.com/privately", "files.example.com", false), "own=1; wide=1");
        assert_eq!(at("https://files.example.com/a?b=/private", "files.example.com", false), "own=1; wide=1");
        assert_eq!(at("https://example.com/", "example.com", false), "wide=1");
        assert_eq!(at("https://evil.org/", "evil.org", false), "");
        assert_eq!(at("http://files.example.com/a", "files.example.com", true), "");
    }

    #[test]
    fn sites_are_told_apart() {
        for (one, other) in [("example.com", "www.example.com"), ("files.example.com", "example.com"), ("example.com", "Example.com.")] {
            assert!(related(one, other), "{one} {other}");
        }
        for (one, other) in [("example.com", "example.net"), ("example.com", "badexample.com"), ("one.co.uk", "two.co.uk"), ("com", "example.com"), ("example.com", "example.com.evil.org")] {
            assert!(!related(one, other), "{one} {other}");
        }
    }
}
