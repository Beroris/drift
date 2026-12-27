//! What a tool may download, and from where: the rules, apart from any one system.
//!
//! The owner lists the sites. A file may come from the site itself, or from another address of its
//! that the owner has allowed as well. Each host puts every address on the way to a file to
//! [`Site::step`] before it goes there, redirects included, and looks up where the name leads with
//! [`public`]. Nothing here trusts what a page or a tool says.

use crate::address;
use serde_json::{Value, json};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// The largest file a tool may download, in bytes.
pub const MOST: u64 = 1_000_000_000;

/// A site on the owner's list, and the other addresses its files may come from.
#[derive(Clone, Debug, PartialEq)]
pub struct Site {
    pub host: String,
    pub files: Vec<String>,
}

/// What to do about an address on the way to a file.
#[derive(Debug, PartialEq)]
pub enum Step {
    Go,
    /// It's somewhere the owner hasn't allowed for this site, and could.
    Ask(String),
    /// It's never gone to, and this is why.
    Never(&'static str),
}

/// The list as it's kept: `[{ "site": "example.com", "files": ["cdn.example.net"] }]`. What isn't
/// right in it is left out, so a damaged list allows less and never more.
pub fn list(kept: &Value) -> Vec<Site> {
    let mut sites: Vec<Site> = Vec::new();
    for each in kept.as_array().into_iter().flatten() {
        let Some(host) = each.get("site").and_then(Value::as_str).and_then(|text| host(text).ok()) else { continue };
        let files = each.get("files").and_then(Value::as_array).into_iter().flatten().filter_map(|text| self::host(text.as_str()?).ok());
        match sites.iter_mut().find(|site| site.host == host) {
            Some(site) => site.files.extend(files),
            None => sites.push(Site { host, files: files.collect() }),
        }
    }
    sites
}

/// The list, to be kept.
pub fn kept(sites: &[Site]) -> Value {
    json!(sites.iter().map(|site| json!({ "site": site.host, "files": site.files })).collect::<Vec<_>>())
}

/// The site on the list that a page is on, if it's on one.
pub fn on<'a>(sites: &'a [Site], page: &str) -> Option<&'a Site> {
    let at = secure(page).ok()?;
    sites.iter().find(|site| site.host == at)
}

impl Site {
    /// Whether to go to `address`, which is on the way to a file from this site.
    pub fn step(&self, address: &str) -> Step {
        match secure(address) {
            Ok(at) if at == self.host || self.files.contains(&at) => Step::Go,
            Ok(at) => Step::Ask(at),
            Err(why) => Step::Never(why),
        }
    }
}

/// The host in what the owner typed or a list holds: `example.com`, or a whole address on it. `www.`
/// is left off, since nobody means to leave out the one or the other. `Err` says what's wrong.
pub fn host(typed: &str) -> Result<String, &'static str> {
    let typed = typed.trim();
    match address::scheme(typed).as_deref() {
        _ if !typed.contains("://") => secure(&format!("https://{typed}")),
        Some("https") => secure(typed),
        // What's typed says which site is meant. It's still only ever gone to over https.
        Some("http") => secure(&format!("https://{}", &typed[7..])),
        _ => Err("That isn't a website."),
    }
}

/// The host of an address a file may be fetched from: https, on the usual port, with a public name.
fn secure(address: &str) -> Result<String, &'static str> {
    // Engines read a backslash as a slash, and leave out what isn't printed.
    if address.chars().any(|each| each == '\\' || each.is_whitespace() || each.is_control()) {
        return Err("The address isn't written properly.");
    }
    if address::scheme(address).as_deref() != Some("https") {
        return Err("The connection isn't secure.");
    }
    let site = address::site(address);
    let authority = address.split_once("://").map_or("", |(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(""));
    if authority.contains('@') {
        return Err("The address has a user name in it.");
    }
    let host = site.strip_prefix("https://").unwrap_or("");
    let host = host.strip_suffix('.').unwrap_or(host);
    let host = host.strip_prefix("www.").filter(|rest| rest.contains('.')).unwrap_or(host);
    let label = |label: &str| !label.is_empty() && label.len() <= 63 && !label.starts_with('-') && !label.ends_with('-') && label.bytes().all(|each| each.is_ascii_alphanumeric() || each == b'-' || each == b'_');
    if host.contains(':') {
        return Err("Only websites on the usual port can be used.");
    }
    if host.len() > 253 || !host.split('.').all(label) {
        return Err("That isn't a website.");
    }
    // The last part of a public name is never a number. In an IP address it always is, however
    // that's written: engines take 0x7f.1 for 127.0.0.1.
    let last = host.rsplit('.').next().unwrap_or("");
    if last.starts_with(|first: char| first.is_ascii_digit()) {
        return Err("A site needs a name, not a number.");
    }
    const HOME: &[&str] = &["localhost", "local", "lan", "home", "internal", "intranet", "private", "corp", "arpa", "test", "invalid", "onion"];
    if !host.contains('.') || HOME.contains(&last) {
        return Err("That's on the home network or this computer.");
    }
    Ok(host.to_string())
}

/// Whether an address that a name leads to is out on the internet, and not on this computer, the home
/// network, or a private one such as a VPN's.
pub fn public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => public4(v4),
        IpAddr::V6(v6) => public6(v6),
    }
}

fn public4(v4: Ipv4Addr) -> bool {
    let [a, b, c, _] = v4.octets();
    !(a == 0
        || v4.is_private()
        || v4.is_loopback()
        || v4.is_link_local()
        || v4.is_documentation()
        // Networks inside networks, which VPNs use.
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 88 && c == 99)
        || (a == 198 && (b == 18 || b == 19))
        // Groups, and what's kept for later.
        || a >= 224)
}

fn public6(v6: Ipv6Addr) -> bool {
    let [a, b, c, d, e, f, g, h] = v6.segments();
    let inside = |high: u16, low: u16| public4(Ipv4Addr::new((high >> 8) as u8, high as u8, (low >> 8) as u8, low as u8));
    // A network that has only IPv6 reaches the rest through these, with the IPv4 address inside.
    if (a, b, c, d, e, f) == (0x64, 0xff9b, 0, 0, 0, 0) {
        return inside(g, h);
    }
    // 2000::/3 is all of the internet there is. In it are 6to4, with an IPv4 address inside, and
    // blocks for tunnels, tests and examples.
    match a {
        0x2002 => inside(b, c),
        0x2001 => b >= 0x200 && b != 0xdb8,
        0x3fff => b >= 0x1000,
        _ => (a & 0xe000) == 0x2000,
    }
}

/// Files a system may act on when their folder is only shown, or that stand for something else:
/// shortcuts, and what sets up a folder.
const SHORTCUTS: &[&str] = &[
    "lnk", "url", "scf", "pif", "website", "library-ms", "search-ms", "searchconnector-ms", "appref-ms", "settingcontent-ms", "desktop", "directory", "webloc", "inetloc", "fileloc",
];
const FOLDER_FILES: &[&str] = &["desktop.ini", "autorun.inf"];

/// The name a file is saved under, from the one the site gives it: one part, that every system can
/// have, with nothing in it that hides what it is. `Err` says why it can't be saved.
pub fn name(suggested: &str) -> Result<String, &'static str> {
    let last = suggested.rsplit(['/', '\\']).next().unwrap_or("");
    let hidden = |each: char| matches!(each, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{061c}');
    let plain: String = last.chars().filter(|each| !each.is_control() && !hidden(*each)).map(|each| if "<>:\"|?*".contains(each) { '_' } else { each }).collect();
    // Windows leaves off dots and spaces at the end, which would show another ending.
    let ends = |text: &str| text.trim().trim_start_matches('.').trim_end_matches(['.', ' ']).trim().to_string();
    let mut plain = ends(&plain);
    let (stem, ending) = match plain.rfind('.') {
        Some(dot) if plain.len() - dot <= 24 => (plain[..dot].to_string(), plain[dot..].to_string()),
        _ => (plain.clone(), String::new()),
    };
    let lower = plain.to_lowercase();
    if SHORTCUTS.contains(&ending.trim_start_matches('.').to_lowercase().as_str()) || FOLDER_FILES.contains(&lower.as_str()) {
        return Err("Drift doesn't download shortcuts: some systems act on one as soon as its folder is shown.");
    }
    // Room is left for a number.
    if plain.len() > 180 {
        let mut at = 180 - ending.len();
        while !stem.is_char_boundary(at) {
            at -= 1;
        }
        plain = format!("{}{ending}", stem[..at].trim_end());
    }
    if plain.is_empty() {
        return Ok("download".into());
    }
    // Names Windows keeps for devices, whatever comes after the first dot.
    let first = lower.split('.').next().unwrap_or("").trim();
    let device = ["con", "prn", "aux", "nul"].contains(&first) || (first.len() == 4 && (first.starts_with("com") || first.starts_with("lpt")) && first.ends_with(|last: char| last.is_ascii_digit()));
    Ok(if device { format!("_{plain}") } else { plain })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site() -> Site {
        Site { host: "example.com".into(), files: vec!["cdn.example.net".into()] }
    }

    #[test]
    fn only_allowed_addresses_are_gone_to() {
        for go in ["https://example.com/a.stl", "https://www.example.com/a", "https://EXAMPLE.com:443/", "https://cdn.example.net/x?sig=1#y", "https://example.com./a"] {
            assert_eq!(site().step(go), Step::Go, "{go}");
        }
        // Near misses, and other names on the same site, are the owner's to allow.
        for (ask, at) in [
            ("https://files.example.com/a", "files.example.com"),
            ("https://example.com.evil.net/a", "example.com.evil.net"),
            ("https://notexample.com/", "notexample.com"),
            ("https://evil.net/https://example.com/", "evil.net"),
            ("https://evil.net?example.com", "evil.net"),
            ("https://evil.net#@example.com", "evil.net"),
        ] {
            assert_eq!(site().step(ask), Step::Ask(at.into()), "{ask}");
        }
    }

    #[test]
    fn some_addresses_are_never_gone_to() {
        for never in [
            "http://example.com/a",
            "https://example.com:8443/a",
            "https://example.com@evil.net/a",
            "https://evil.net\\@example.com/",
            "https://exam\tple.com/",
            "https://127.0.0.1/a",
            "https://2130706433/",
            "https://0x7f.1/",
            "https://192.168.1.1/",
            "https://[::1]/",
            "https://localhost/",
            "https://router/",
            "https://nas.local/",
            "https://printer.lan./",
            "https://x.localhost/",
            "file:///etc/passwd",
            "data:text/plain,hi",
            "blob:https://example.com/x",
            "javascript:alert(1)",
            "https://",
            "",
        ] {
            assert!(matches!(site().step(never), Step::Never(_)), "{never}: {:?}", site().step(never));
        }
    }

    #[test]
    fn what_the_owner_types() {
        for typed in ["example.com", " Example.com ", "https://example.com/models?x", "http://www.example.com", "www.example.com/"] {
            assert_eq!(host(typed).as_deref(), Ok("example.com"), "{typed}");
        }
        // Not taken down to a bare ending.
        assert_eq!(host("www.com").as_deref(), Ok("www.com"));
        for wrong in ["", "example", "*.example.com", "example.com:8080", "192.168.1.1", "ftp://example.com", "exa mple.com", "a..b.com", "-a.com", "caf\u{e9}.com"] {
            assert!(host(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_damaged_list_allows_less() {
        let sites = list(&json!([{ "site": "example.com", "files": ["cdn.example.net", 7, "192.168.1.1"] }, { "site": "localhost" }, "evil.net", { "files": ["evil.net"] }, { "site": "www.example.com", "files": "x" }]));
        assert_eq!(sites, [site()]);
        assert_eq!(list(&kept(&sites)), sites);
        for none in [json!(null), json!({ "site": "example.com" }), json!("example.com"), json!([])] {
            assert!(list(&none).is_empty(), "{none}");
        }
        assert_eq!(on(&sites, "https://www.example.com/model/1"), Some(&sites[0]));
        // Where files come from isn't a site a tool may start from, and neither is a plain page.
        assert!(on(&sites, "https://cdn.example.net/").is_none() && on(&sites, "http://example.com/").is_none() && on(&sites, "about:blank").is_none());
    }

    #[test]
    fn home_is_not_public() {
        for home in [
            "0.0.0.0", "10.1.2.3", "100.64.0.1", "100.127.255.255", "127.0.0.1", "169.254.169.254", "172.16.0.1", "172.31.255.255", "192.168.1.1", "192.0.0.8", "198.18.0.1", "203.0.113.5", "224.0.0.251", "255.255.255.255",
            "::", "::1", "::ffff:192.168.1.1", "::ffff:8.8.8.8", "::127.0.0.1", "fe80::1", "fec0::1", "fd00::1", "fc00::1", "ff02::1", "64:ff9b::c0a8:101", "64:ff9b:1::1", "2002:c0a8:101::1", "2002:7f00:1::", "2001::1", "2001:db8::1", "3fff::1",
        ] {
            assert!(!public(home.parse().unwrap()), "{home}");
        }
        for out in ["8.8.8.8", "100.63.0.1", "100.128.0.1", "172.32.0.1", "192.167.1.1", "223.255.255.1", "2606:4700::1111", "2001:4860:4860::8888", "2a00:1450::1", "64:ff9b::808:808", "2002:808:808::1"] {
            assert!(public(out.parse().unwrap()), "{out}");
        }
    }

    #[test]
    fn names_are_plain() {
        for (given, saved) in [
            ("model.stl", "model.stl"),
            ("../../.bashrc", "bashrc"),
            ("C:\\Windows\\x.exe", "x.exe"),
            ("a:b?.zip", "a_b_.zip"),
            ("setup.sh", "setup.sh"),
            ("cute\u{202e}gnp.exe", "cutegnp.exe"),
            ("x\n.txt", "x.txt"),
            ("CON.txt", "_CON.txt"),
            ("com1", "_com1"),
            ("common.txt", "common.txt"),
            ("", "download"),
            ("..", "download"),
            ("Mod\u{e8}le.3mf", "Mod\u{e8}le.3mf"),
        ] {
            assert_eq!(name(given).as_deref(), Ok(saved), "{given:?}");
        }
        let long = name(&format!("{}.tar.gz", "\u{e9}".repeat(300))).unwrap();
        assert!(long.len() <= 180 && long.ends_with(".gz"), "{long}");
        assert!(name(&"a".repeat(400)).unwrap().len() <= 180);
    }

    #[test]
    fn shortcuts_are_refused() {
        for shortcut in ["x.lnk", "x.LNK", "x.lnk.", "x.lnk ", "x.url", "a.scf", "a.library-ms", "a.searchConnector-ms", "a.desktop", "desktop.ini", "Desktop.INI", "dir/autorun.inf", "x.l\u{200b}nk", "x.webloc"] {
            assert!(name(shortcut).is_err(), "{shortcut:?}");
        }
        assert!(name("url").is_ok() && name("lnk.stl").is_ok() && name("settings.ini").is_ok());
    }
}
