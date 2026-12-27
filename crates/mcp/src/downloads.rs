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

/// What the owner has said about downloads: whether tools may, from which sites, and what's still
/// being asked. Every change to it goes through here, and only the owner makes one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules {
    pub on: bool,
    pub sites: Vec<Site>,
    /// A site, and another address its files come from, that the owner is being asked about. One at
    /// a time, so a page can't bury the owner in questions.
    pub asking: Option<(String, String)>,
    /// The same, for what the owner has said no to. It isn't asked about again.
    refused: Vec<(String, String)>,
}

/// More sites than anyone lists, and more addresses than any site needs.
const SITES: usize = 500;
const FILES: usize = 50;

/// What came of an address the owner hasn't allowed.
#[derive(Debug, PartialEq)]
pub enum Asked {
    /// The owner is being asked, now or already.
    Asking,
    /// The owner has said no to it.
    Refused,
    /// Something else is being asked about first, or there's no room for more.
    Busy,
}

impl Rules {
    /// From how they're kept. A damaged file allows less, and never more.
    pub fn from(kept: &Value) -> Rules {
        let sites = list(&kept["sites"]);
        let pair = |each: &Value| {
            let part = |name: &str| each.get(name).and_then(Value::as_str).and_then(|text| host(text).ok());
            let pair = (part("site")?, part("from")?);
            sites.iter().any(|site| site.host == pair.0 && !site.files.contains(&pair.1)).then_some(pair)
        };
        let refused = kept["refused"].as_array().into_iter().flatten().filter_map(pair).collect();
        Rules { on: kept["on"].as_bool().unwrap_or(false), asking: pair(&kept["asking"]), refused, sites }
    }

    /// The rules, to be kept and to be shown in Settings.
    pub fn kept(&self) -> Value {
        let pair = |(site, from): &(String, String)| json!({ "site": site, "from": from });
        json!({ "on": self.on, "sites": kept(&self.sites), "asking": self.asking.as_ref().map(pair), "refused": self.refused.iter().map(pair).collect::<Vec<_>>() })
    }

    /// Does what the owner asked for on the Settings page: `{ "on": true }`, `{ "add": "example.com" }`
    /// or `{ "remove": "example.com" }`. `Err` says why not, for the page to show.
    pub fn change(&mut self, what: &Value) -> Result<(), &'static str> {
        if let Some(on) = what.get("on").and_then(Value::as_bool) {
            self.on = on;
        }
        if let Some(typed) = what.get("add").and_then(Value::as_str) {
            let host = host(typed)?;
            if !self.sites.iter().any(|site| site.host == host) {
                if self.sites.len() >= SITES {
                    return Err("The list is full.");
                }
                self.sites.push(Site { host, files: Vec::new() });
                self.sites.sort_by(|a, b| a.host.cmp(&b.host));
            }
        }
        if let Some(gone) = what.get("remove").and_then(Value::as_str) {
            // All that was said about it goes too, so a site that's added again starts afresh.
            self.sites.retain(|site| site.host != gone);
            self.refused.retain(|(site, _)| site != gone);
            self.asking.take_if(|(site, _)| site == gone);
        }
        Ok(())
    }

    /// A file of `site`'s comes from `from`, which isn't allowed: the owner is asked, unless
    /// they've said no already.
    pub fn ask(&mut self, site: &str, from: &str) -> Asked {
        let pair = (site.to_string(), from.to_string());
        let Some(listed) = self.sites.iter().find(|listed| listed.host == site) else { return Asked::Refused };
        if self.refused.contains(&pair) {
            return Asked::Refused;
        }
        if self.asking.as_ref().is_some_and(|asking| *asking != pair) || listed.files.len() >= FILES {
            return Asked::Busy;
        }
        self.asking = Some(pair);
        Asked::Asking
    }

    /// The owner's answer to what's being asked. It has to name what they were shown, so an answer
    /// that comes late can't be taken for another's. Whether it was taken.
    pub fn answer(&mut self, site: &str, from: &str, yes: bool) -> bool {
        let Some(pair) = self.asking.take_if(|(for_site, at)| for_site == site && at == from) else { return false };
        if !yes {
            self.refused.push(pair);
        } else if let Some(listed) = self.sites.iter_mut().find(|listed| listed.host == pair.0) {
            listed.files.push(pair.1);
        }
        true
    }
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

/// Whether an address is one of the devices beside this computer, or the computer itself, going by the
/// addresses it has. With IPv6 each device at home has one that looks as if it's anywhere: what they
/// share is the start, which a home is given 56 bits of at the most as a rule.
pub fn beside(address: IpAddr, own: &[IpAddr]) -> bool {
    let start = |v6: Ipv6Addr| u128::from(v6) >> 72;
    own.iter().any(|own| match (address, *own) {
        (IpAddr::V6(address), IpAddr::V6(own)) => start(address) == start(own),
        (address, own) => address == own,
    })
}

/// Files a system may act on when their folder is only shown, or that stand for something else:
/// shortcuts, and what sets up a folder.
const SHORTCUTS: &[&str] = &[
    "lnk", "url", "scf", "pif", "website", "library-ms", "search-ms", "searchconnector-ms", "appref-ms", "settingcontent-ms", "desktop", "directory", "webloc", "inetloc", "fileloc",
];
/// Why one of those isn't saved.
pub const SHORTCUT: &str = "Drift doesn't download shortcuts: some systems act on one as soon as its folder is shown.";
const FOLDER_FILES: &[&str] = &["desktop.ini", "autorun.inf"];

/// What a site's answer means when it isn't a file, for the tool. A site that turns a program away is
/// taken at its word: nothing is tried to get round it.
pub fn turned_down(status: u64) -> String {
    match status {
        401 | 402 | 403 | 407 | 429 | 451 | 503 => format!("The site refused to give Drift this file (error {status}). It may want a sign-in, or not let automated tools download. Drift doesn't work around that: ask the person you're working for to download it themselves, in a tab of their own."),
        404 | 410 => format!("The site says there's no file there (error {status})."),
        _ => format!("The site didn't give a file (error {status}). It may work if you try again later."),
    }
}

/// Whether opening a file by this name would run it, or have something else run it. One that a tool
/// fetched is shown in its folder instead when the owner clicks it in Drift.
pub fn program(name: &str) -> bool {
    const PROGRAMS: &[&str] = &[
        "exe", "com", "scr", "cpl", "msi", "msp", "mst", "msix", "msixbundle", "appx", "appxbundle", "appinstaller", "application", "gadget", "msc", "bat", "cmd", "ps1", "ps1xml", "ps2", "psm1", "psd1", "psc1", "vb", "vbs", "vbe", "js", "jse", "ws", "wsf",
        "wsc", "wsh", "sct", "hta", "chm", "hlp", "reg", "inf", "jar", "jnlp", "py", "pyw", "pyc", "pyz", "pyzw", "pl", "rb", "php", "lua", "ahk", "au3", "sh", "bash", "zsh", "fish", "csh", "ksh", "run", "bin", "appimage", "deb", "rpm", "flatpak",
        "flatpakref", "flatpakrepo", "snap", "apk", "app", "command", "tool", "workflow", "action", "pkg", "mpkg", "dmg", "iso", "img", "vhd", "vhdx", "mobileconfig", "terminal", "scpt", "scptd", "applescript", "dll", "sys", "drv", "ocx", "xll", "xlam", "docm",
        "dotm", "xlsm", "xltm", "pptm", "potm", "ppam", "ppsm", "sldm", "diagcab", "theme", "themepack", "rdp", "udl", "vsix", "crx", "xpi", "wsb", "ppkg", "msu", "mdb", "accdb", "accde", "mde", "ade", "adp", "xlsb", "xla", "slk", "iqy", "dqy", "oqy", "rqy",
    ];
    let name = name.trim_end_matches(|each: char| each == '.' || each.is_whitespace());
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending).trim().to_lowercase();
    PROGRAMS.contains(&ending.as_str()) || SHORTCUTS.contains(&ending.as_str())
}

/// Whether a file that starts with `first` is a program while its name says it's something else. The
/// name is what a system goes by, so opening it wouldn't run it, but it isn't what it says it is.
pub fn disguised(name: &str, first: &[u8]) -> bool {
    const STARTS: &[&[u8]] = &[b"MZ", b"\x7fELF", b"#!", b"\xcf\xfa\xed\xfe", b"\xce\xfa\xed\xfe", b"\xca\xfe\xba\xbe", b"L\0\0\0\x01\x14\x02\0"];
    !program(name) && STARTS.iter().any(|start| first.starts_with(start))
}

/// What a site calls a file: by its `Content-Disposition` header, or else by the end of its address, with
/// an ending that goes with its type if it has none. It's the site's word, for [`name`] to make safe.
pub fn called(disposition: &str, address: &str, kind: &str) -> String {
    let mut parts = Vec::new();
    let (mut quoted, mut escaped, mut part) = (false, false, String::new());
    for each in disposition.chars() {
        match each {
            _ if escaped => (escaped, _) = (false, part.push(each)),
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ';' if !quoted => parts.push(std::mem::take(&mut part)),
            _ => part.push(each),
        }
    }
    parts.push(part);
    let value = |wanted: &str| parts.iter().skip(1).find_map(|part| part.split_once('=').filter(|(name, _)| name.trim().eq_ignore_ascii_case(wanted)).map(|(_, value)| value.trim().to_string()));
    let full = value("filename*").and_then(|value| {
        let (set, rest) = value.split_once('\'')?;
        let bytes = unescaped(rest.split_once('\'')?.1);
        if set.eq_ignore_ascii_case("utf-8") { String::from_utf8(bytes).ok() } else { Some(bytes.iter().map(|each| *each as char).collect()) }
    });
    // Some send it as it is, and engines hand that on a byte to a letter.
    let plain = || value("filename").map(|value| if value.chars().all(|each| (each as u32) < 256) { value.chars().map(|each| each as u8).collect() } else { value.into_bytes() }).map(|bytes| String::from_utf8_lossy(&unescaped(&String::from_utf8_lossy(&bytes))).into_owned());
    let last = || {
        let path = address.split_once("://").map_or("", |(_, rest)| rest).split(['?', '#']).next().unwrap_or("");
        path.split_once('/').map(|(_, path)| String::from_utf8_lossy(&unescaped(path.rsplit('/').next().unwrap_or(""))).into_owned())
    };
    let some = |name: &String| !name.trim().is_empty();
    let mut name = full.filter(some).or_else(|| plain().filter(some)).or_else(|| last().filter(some)).unwrap_or_else(|| "download".into());
    if !name.trim_start_matches('.').contains('.') {
        name.push_str(match kind {
            "model/stl" | "application/sla" | "application/vnd.ms-pki.stl" => ".stl",
            "model/3mf" | "application/vnd.ms-package.3dmanufacturing-3dmodel+xml" => ".3mf",
            "model/obj" => ".obj",
            "application/zip" | "application/x-zip-compressed" => ".zip",
            "application/pdf" => ".pdf",
            "application/json" => ".json",
            "text/plain" => ".txt",
            "text/csv" => ".csv",
            "image/png" => ".png",
            "image/jpeg" => ".jpg",
            "image/webp" => ".webp",
            "image/gif" => ".gif",
            "image/svg+xml" => ".svg",
            _ => "",
        });
    }
    name
}

/// What's written with percent signs, as bytes.
fn unescaped(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let (mut out, mut at) = (Vec::with_capacity(bytes.len()), 0);
    while at < bytes.len() {
        let hex = |at: usize| bytes.get(at).and_then(|each| (*each as char).to_digit(16)).map(|each| each as u8);
        if bytes[at] == b'%'
            && let (Some(high), Some(low)) = (hex(at + 1), hex(at + 2))
        {
            out.push(high << 4 | low);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    out
}

/// The name a file is saved under, from the one the site gives it: one part, that every system can
/// have, with nothing in it that hides what it is. `Err` says why it can't be saved.
pub fn name(suggested: &str) -> Result<String, &'static str> {
    let last = suggested.rsplit(['/', '\\']).next().unwrap_or("");
    let hidden = |each: char| matches!(each, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{061c}');
    let plain: String = last.chars().filter(|each| !each.is_control() && !hidden(*each)).map(|each| if "<>:\"|?*".contains(each) { '_' } else { each }).collect();
    // Windows leaves off dots and spaces at the end, which would show another ending. All of them go at
    // once, whatever order they're in, so that none is left behind another.
    let ends = |text: &str| text.trim_matches(|each: char| each == '.' || each.is_whitespace()).to_string();
    let mut plain = ends(&plain);
    // Room is left for a number.
    if plain.len() > 180 {
        let (stem, ending) = plain.split_at(plain.rfind('.').filter(|dot| plain.len() - dot <= 24).unwrap_or(plain.len()));
        let mut at = 180 - ending.len();
        while !stem.is_char_boundary(at) {
            at -= 1;
        }
        plain = ends(&format!("{}{ending}", &stem[..at]));
    }
    // What it is goes by the name it ends up with: cutting it can bring out another ending.
    let lower = plain.to_lowercase();
    if lower.rsplit_once('.').is_some_and(|(_, ending)| SHORTCUTS.contains(&ending.trim())) || FOLDER_FILES.contains(&lower.as_str()) {
        return Err(SHORTCUT);
    }
    if plain.is_empty() {
        return Ok("download".into());
    }
    // Names Windows keeps for devices, whatever comes after the first dot.
    let first = lower.split('.').next().unwrap_or("").trim();
    let device = ["con", "prn", "aux", "nul"].contains(&first) || (first.chars().count() == 4 && (first.starts_with("com") || first.starts_with("lpt")) && first.ends_with(|last: char| last.is_ascii_digit() || "\u{b9}\u{b2}\u{b3}".contains(last)));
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
    fn what_a_site_calls_a_file() {
        let at = "https://example.com/files/a%20part.stl?sig=x.exe#y.exe";
        for (disposition, name) in [
            ("", "a part.stl"),
            ("attachment", "a part.stl"),
            ("attachment; filename=b.stl", "b.stl"),
            ("attachment; filename=\"b; c.stl\"; size=3", "b; c.stl"),
            ("inline; FileName=\"say \\\"hi\\\".stl\"", "say \"hi\".stl"),
            ("attachment; filename=\"old.stl\"; filename*=UTF-8''d%C3%A9.stl", "d\u{e9}.stl"),
            ("attachment; filename*=iso-8859-1'en'd%E9.stl", "d\u{e9}.stl"),
            ("attachment; filename=\"d\u{c3}\u{a9}.stl\"", "d\u{e9}.stl"),
            ("attachment; filename=\"\"", "a part.stl"),
            ("attachment; filename=\"model.stl%2Eexe\"", "model.stl.exe"),
            ("filename=x.exe", "a part.stl"),
        ] {
            assert_eq!(called(disposition, at, ""), name, "{disposition}");
        }
        assert_eq!(called("", "https://example.com", ""), "download");
        assert_eq!(called("", "https://example.com/get/12/", "application/zip"), "download.zip");
        assert_eq!(called("", "https://example.com/12", "model/stl"), "12.stl");
        assert_eq!(called("", "https://example.com/%", ""), "%");
        // Whatever it's called, it's made safe after.
        assert_eq!(name(&called("attachment; filename=\"..%2F..%2Fx.cmd\"", at, "")).as_deref(), Ok("x.cmd"));
        assert!(name(&called("attachment; filename*=UTF-8''m.stl%2Elnk", at, "")).is_err());
    }

    #[test]
    fn devices_at_home_with_addresses_of_their_own() {
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        let own = [ip("2a00:1:2:3400::5"), ip("81.2.3.4")];
        for home in ["2a00:1:2:3400::5", "2a00:1:2:3400::99", "2a00:1:2:34ff:aaaa::1", "81.2.3.4"] {
            assert!(public(ip(home)) && beside(ip(home), &own), "{home}");
        }
        for away in ["2a00:1:2:3500::5", "2a00:1:3::1", "81.2.3.5", "::ffff:81.2.3.4"] {
            assert!(!beside(ip(away), &own), "{away}");
        }
        assert!(!beside(ip("2a00:1:2:3400::5"), &[]));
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
    fn the_owner_changes_the_rules() {
        let mut rules = Rules::default();
        assert!(!rules.on && rules.sites.is_empty());
        assert_eq!(rules, Rules::from(&json!(null)));
        rules.change(&json!({ "on": true })).unwrap();
        for add in ["https://www.example.com/x", "example.com", "another.org"] {
            rules.change(&json!({ "add": add })).unwrap();
        }
        assert!(rules.change(&json!({ "add": "192.168.1.1" })).is_err());
        assert_eq!(rules.sites.iter().map(|site| site.host.as_str()).collect::<Vec<_>>(), ["another.org", "example.com"]);
        assert_eq!(Rules::from(&rules.kept()), rules);
        // Anything but a plain yes is off.
        assert!(!Rules::from(&json!({ "on": "true" })).on);
        rules.change(&json!({ "on": false })).unwrap();
        assert!(!rules.on);
    }

    #[test]
    fn another_address_is_asked_about_once() {
        let mut rules = Rules::default();
        rules.change(&json!({ "add": "example.com" })).unwrap();
        assert_eq!(rules.ask("evil.net", "cdn.example.net"), Asked::Refused);
        assert_eq!(rules.ask("example.com", "cdn.example.net"), Asked::Asking);
        assert_eq!(rules.ask("example.com", "cdn.example.net"), Asked::Asking);
        assert_eq!(rules.ask("example.com", "evil.net"), Asked::Busy);
        assert_eq!(Rules::from(&rules.kept()), rules);
        // Only what was shown can be answered.
        assert!(!rules.answer("example.com", "evil.net", true) && !rules.answer("another.org", "cdn.example.net", true));
        assert!(rules.sites[0].files.is_empty());
        assert!(rules.answer("example.com", "cdn.example.net", true) && !rules.answer("example.com", "cdn.example.net", true));
        assert_eq!(rules.sites, [site()]);
        assert_eq!(rules.ask("example.com", "evil.net"), Asked::Asking);
        assert!(rules.answer("example.com", "evil.net", false));
        assert_eq!(rules.ask("example.com", "evil.net"), Asked::Refused);
        assert_eq!(rules.sites, [site()]);
        assert_eq!(Rules::from(&rules.kept()), rules);
        // Taken off the list, all that was said about a site is forgotten.
        rules.change(&json!({ "remove": "example.com" })).unwrap();
        assert_eq!(rules, Rules::default());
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
        // Dots and spaces of any kind, one behind another.
        assert_eq!(name("setup.exe.\u{a0}.").as_deref(), Ok("setup.exe"));
        assert_eq!(name("setup.exe \u{a0}. .\u{3000}").as_deref(), Ok("setup.exe"));
        assert_eq!(name("COM\u{b9}.txt").as_deref(), Ok("_COM\u{b9}.txt"));
        // Cut where another ending comes out: it's known by the name it's saved under.
        let cut = name(&format!("{}.exe.{}", "a".repeat(176), "b".repeat(30))).unwrap();
        assert!(cut.ends_with(".exe") && program(&cut), "{cut}");
    }

    #[test]
    fn programs_are_known() {
        for runs in ["setup.exe", "Setup.MSI", "a.stl.exe", "x.ps1", "x.sh", "x.AppImage", "x.dmg", "x.lnk", "book.xlsm", "x.exe.", "x.exe.\u{a0}. "] {
            assert!(program(runs), "{runs}");
        }
        for plain in ["model.stl", "model.3mf", "a.zip", "exe", "a.exe.txt", "a.pdf", ""] {
            assert!(!program(plain), "{plain}");
        }
    }

    #[test]
    fn a_program_under_another_name() {
        assert!(disguised("model.stl", b"MZ\x90\0") && disguised("photo.jpg", b"\x7fELF\x02") && disguised("notes.txt", b"#!/bin/sh\n"));
        assert!(!disguised("setup.exe", b"MZ\x90\0") && !disguised("model.stl", b"solid cube") && !disguised("model.stl", b""));
    }

    #[test]
    fn a_refusal_is_said_plainly() {
        assert!(turned_down(403).contains("doesn't work around") && turned_down(429).contains("themselves"));
        assert!(turned_down(404).contains("no file") && !turned_down(500).contains("refused"));
    }

    #[test]
    fn shortcuts_are_refused() {
        for shortcut in ["x.lnk", "x.LNK", "x.lnk.", "x.lnk ", "x.url", "a.scf", "a.library-ms", "a.searchConnector-ms", "a.desktop", "desktop.ini", "Desktop.INI", "dir/autorun.inf", "x.l\u{200b}nk", "x.webloc"] {
            assert!(name(shortcut).is_err(), "{shortcut:?}");
        }
        assert!(name("x.lnk.\u{a0}.").is_err() && name("desktop.ini.\u{2003}. ").is_err());
        for (letters, more) in [(176, 30), (175, 30), (176, 200)] {
            assert!(name(&format!("{}.lnk.{}", "a".repeat(letters), "b".repeat(more))).map_or(true, |name| !name.contains(".lnk")), "{letters}");
        }
        assert!(name("url").is_ok() && name("lnk.stl").is_ok() && name("settings.ini").is_ok());
    }
}
