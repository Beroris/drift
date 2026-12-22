//! Which addresses an AI tool may send a tab to, and which site an address is on.
//!
//! A tool may only go to web pages: `http`, `https` and the empty page. Everything else
//! (`file:`, `javascript:`, `data:`, the browser's own pages, extensions' pages) is turned away,
//! however the tool asks for it. The host checks every address a tool's tab sets off for against
//! this as well, redirects included, so nothing gets in by the back door.

/// The address a tool asked for, made whole: a bare `example.com` becomes `https://example.com/`.
/// `Err` says why it can't be gone to.
pub fn allowed(asked: &str) -> Result<String, &'static str> {
    let asked = asked.trim();
    if asked.is_empty() {
        return Err("no address given");
    }
    if asked.chars().any(|each| each.is_control() || each == ' ') {
        return Err("an address can't have spaces or control characters in it");
    }
    if asked == "about:blank" {
        return Ok(asked.to_string());
    }
    let whole = match scheme(asked) {
        Some(_) => asked.to_string(),
        // A bare host, as people type them. `localhost:3000` reads as a scheme, so it's
        // looked at before that.
        None => format!("https://{asked}"),
    };
    let whole = if bare_host_and_port(asked) { format!("http://{asked}") } else { whole };
    match scheme(&whole).as_deref() {
        Some("http") | Some("https") => {}
        _ => return Err("only http and https addresses can be opened"),
    }
    if host(&whole).is_empty() {
        return Err("that address has no host");
    }
    Ok(whole)
}

/// Whether a tool's tab may be at `address` at all: a web page, or the empty page. This is what
/// the host holds every navigation of a tool's tab to, wherever it came from.
pub fn web(address: &str) -> bool {
    let address = address.trim();
    let plain = !address.chars().any(|each| each.is_control() || each == ' ');
    address == "about:blank" || (plain && matches!(scheme(address).as_deref(), Some("http") | Some("https")) && !host(address).is_empty())
}

/// `localhost:3000`, `127.0.0.1:8080/x`: a host and a port with no scheme, which would otherwise
/// read as the scheme `localhost`.
fn bare_host_and_port(asked: &str) -> bool {
    let Some((before, after)) = asked.split_once(':') else { return false };
    let port: String = after.chars().take_while(char::is_ascii_digit).collect();
    !before.is_empty() && !port.is_empty() && after[port.len()..].chars().next().is_none_or(|next| next == '/' || next == '?' || next == '#') && !asked.contains("://")
}

/// The scheme of an address, in lower case, if it has one.
pub fn scheme(address: &str) -> Option<String> {
    let (scheme, _) = address.split_once(':')?;
    let plain = !scheme.is_empty() && scheme.chars().next().is_some_and(|first| first.is_ascii_alphabetic()) && scheme.chars().all(|each| each.is_ascii_alphanumeric() || "+-.".contains(each));
    plain.then(|| scheme.to_ascii_lowercase())
}

/// The host of a web address, in lower case, without user name or port.
pub fn host(address: &str) -> String {
    let Some((_, rest)) = address.split_once("://") else { return String::new() };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let host = if authority.starts_with('[') { authority.split(']').next().map(|inside| format!("{inside}]")).unwrap_or_default() } else { authority.split(':').next().unwrap_or("").to_string() };
    host.to_ascii_lowercase()
}

/// The site an address is on, as a shared tab is held to: its scheme, host and port, such as
/// `https://example.com` or `http://localhost:3000`. For any other kind of address, what it is
/// up to its path, so a `file:` page is held to that one file.
pub fn site(address: &str) -> String {
    let address = address.trim();
    match scheme(address).as_deref() {
        Some("http") | Some("https") => {
            let start = address.find("://").map_or(0, |at| at + 3);
            let end = address[start..].find(['/', '?', '#']).map_or(address.len(), |at| start + at);
            let authority = &address[start..end];
            let authority = authority.rsplit('@').next().unwrap_or(authority).to_ascii_lowercase();
            let scheme = scheme(address).unwrap_or_default();
            let usual = if scheme == "https" { ":443" } else { ":80" };
            format!("{scheme}://{}", authority.strip_suffix(usual).unwrap_or(&authority))
        }
        _ => address.split(['?', '#']).next().unwrap_or(address).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_pages_only() {
        assert_eq!(allowed("example.com").unwrap(), "https://example.com");
        assert_eq!(allowed("http://127.0.0.1:8765/a").unwrap(), "http://127.0.0.1:8765/a");
        assert_eq!(allowed("localhost:3000").unwrap(), "http://localhost:3000");
        assert_eq!(allowed("localhost:3000/x?y").unwrap(), "http://localhost:3000/x?y");
        assert_eq!(allowed("about:blank").unwrap(), "about:blank");
        for refused in [
            "file:///C:/Windows/win.ini",
            "FILE:///c:/x",
            "javascript:alert(1)",
            " javascript:alert(1)",
            "drift://settings",
            "drift://app/pages/settings.html",
            "data:text/html,hi",
            "chrome-extension://abc/x.html",
            "edge://settings",
            "about:settings",
            "view-source:https://example.com",
            "blob:https://example.com/x",
            "http://",
            "",
            "https://exa mple.com",
            "https://example.com/\na",
        ] {
            assert!(allowed(refused).is_err(), "{refused}");
            assert!(!web(refused), "{refused}");
        }
        assert!(web("https://example.com/x") && web("about:blank") && web("http://[::1]:8080/"));
    }

    #[test]
    fn sites() {
        assert_eq!(site("https://Mail.Example.com/inbox?x#y"), "https://mail.example.com");
        assert_eq!(site("https://example.com:443/x"), "https://example.com");
        assert_eq!(site("http://localhost:3000/a"), "http://localhost:3000");
        assert_eq!(site("http://user:pw@localhost:3000/a"), "http://localhost:3000");
        assert_ne!(site("http://example.com/"), site("https://example.com/"));
        assert_eq!(site("file:///C:/site/index.html?x"), "file:///C:/site/index.html");
        assert_eq!(host("http://[::1]:8080/"), "[::1]");
        assert_eq!(host("https://a@b.example.com:9/"), "b.example.com");
    }
}
