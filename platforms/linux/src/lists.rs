//! Ad blocking lists, turned into the rules WebKit takes.
//!
//! The lists are written for uBlock Origin and Adblock Plus. WebKit has rules of its own that do
//! less: refuse a request by its address, what it's for and which site it's on, and hide what a
//! selector finds. What a list asks for beyond that (scripts put in pages, answers made up,
//! selectors of the blocker's own) is left out here, and so is anything that can't be read.
//!
//! A rule only ever refuses or hides, so a list can't make Drift run anything.

use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The most rules WebKit takes in one file.
const MOST: usize = 150_000;
/// How many selectors share a rule. One that's wrong takes the others in its rule with it.
const TOGETHER: usize = 40;

/// The start of an address up to its host, and any subdomains.
const HOST: &str = r"^[^:]+://+([^/:]+\.)?";
/// What may follow a host in an address.
const AFTER_HOST: &str = "[/:]";
/// What Adblock Plus calls a separator.
const APART: &str = "[^a-zA-Z0-9_.%-]";

#[derive(Default)]
struct Rules {
    hide: Vec<Value>,
    show: Vec<Value>,
    block: Vec<Value>,
    allow: Vec<Value>,
    /// Refused whatever is allowed.
    insist: Vec<Value>,
}

/// The rules in `lists`, as the JSON WebKit compiles, and how many there are.
pub fn rules(lists: &[&str]) -> (String, usize) {
    let mut rules = Rules::default();
    let mut hidden: BTreeMap<Vec<String>, Vec<String>> = BTreeMap::new();
    let mut everywhere: Vec<(String, Vec<String>)> = Vec::new();
    let mut spared: HashMap<String, Vec<String>> = HashMap::new();
    let mut never = HashSet::new();
    let mut taken_back = HashSet::new();
    let lines = || lists.iter().flat_map(|list| wanted(list));
    for line in lines() {
        if let Some(rule) = line.strip_suffix(",badfilter").or_else(|| line.strip_suffix("$badfilter")) {
            taken_back.insert(rule.to_string());
        }
    }
    for line in lines() {
        if let Some((sites, selector)) = line.split_once("#@#") {
            if !plain(selector) {
                continue;
            }
            match domains(sites, ',') {
                Some((on, _)) if !on.is_empty() => spared.entry(selector.to_string()).or_default().extend(on),
                Some(_) if sites.is_empty() => {
                    never.insert(selector.to_string());
                },
                _ => {}
            }
        } else if let Some((sites, selector)) = line.split_once("##") {
            // A `##` further along is a part of an address.
            if !plain(selector) || sites.contains(['/', '$', '|']) {
                continue;
            }
            match domains(sites, ',') {
                Some((on, off)) if on.is_empty() => everywhere.push((selector.to_string(), off)),
                Some((on, _)) => hidden.entry(on).or_default().push(selector.to_string()),
                None => {}
            }
        } else if !line.contains("#?#") && !line.contains("#$#") && !line.contains("#%#") && !taken_back.contains(line) {
            request(line, &mut rules);
        }
    }

    let hide = |selectors: &[String], key: &str, sites: &[String]| {
        let mut trigger = json!({ "url-filter": ".*" });
        if !sites.is_empty() {
            trigger[key] = json!(starred(sites));
        }
        json!({ "trigger": trigger, "action": { "type": "css-display-none", "selector": selectors.join(", ") } })
    };
    let mut alike: BTreeMap<Vec<String>, Vec<String>> = BTreeMap::new();
    for (selector, mut off) in everywhere {
        if never.contains(&selector) {
            continue;
        }
        off.extend(spared.get(&selector).into_iter().flatten().cloned());
        off.sort();
        off.dedup();
        alike.entry(off).or_default().push(selector);
    }
    for (off, selectors) in &alike {
        rules.hide.extend(selectors.chunks(TOGETHER).map(|some| hide(some, "unless-domain", off)));
    }
    for (on, selectors) in &hidden {
        let selectors: Vec<String> = selectors.iter().filter(|selector| !never.contains(*selector) && !spared.get(*selector).is_some_and(|sites| on.iter().any(|site| sites.contains(site)))).cloned().collect();
        rules.hide.extend(selectors.chunks(TOGETHER).map(|some| hide(some, "if-domain", on)));
    }

    // What allows something undoes the rules before it, so the order says what wins.
    let mut all = rules.hide;
    all.extend(rules.show);
    // The lists have a good deal in common.
    let mut had = HashSet::new();
    all.extend(rules.block.into_iter().filter(|rule| had.insert(rule.to_string())));
    let room = MOST.saturating_sub(rules.allow.len() + rules.insist.len());
    all.truncate(room);
    all.extend(rules.allow);
    all.extend(rules.insist);
    all.truncate(MOST);
    let count = all.len();
    (Value::Array(all).to_string(), count)
}

/// The lines of a list that say something, without the parts meant for another blocker.
fn wanted(list: &str) -> impl Iterator<Item = &str> {
    // Each `!#if` that's open, and whether what's in it is wanted.
    let mut open: Vec<bool> = Vec::new();
    list.lines().map(str::trim).filter(move |line| {
        if let Some(asked) = line.strip_prefix("!#if") {
            // Drift has none of what's asked about, apart from being WebKit and being asked not to.
            let (no, name) = asked.trim().strip_prefix('!').map_or((false, asked.trim()), |name| (true, name.trim()));
            open.push((name == "env_safari" || name == "ext_ubol") != no);
            return false;
        }
        if line.starts_with("!#else") {
            if let Some(last) = open.last_mut() {
                *last = !*last;
            }
            return false;
        }
        if line.starts_with("!#endif") {
            open.pop();
            return false;
        }
        !line.is_empty() && !line.starts_with('!') && !line.starts_with('[') && !line.starts_with("# ") && open.iter().all(|wanted| *wanted)
    })
}

/// Whether a selector is CSS that the engine itself knows.
fn plain(selector: &str) -> bool {
    const OTHERS: &[&str] = &[
        ":has-text", ":-abp-", ":matches-", ":upward", ":xpath", ":remove", ":style(", ":min-text-length", ":watch-attr", ":others", ":contains(", ":nth-ancestor", ":if(", ":if-not(", ":shadow", ":host", "::", ":spath",
    ];
    !selector.is_empty() && selector.is_ascii() && !selector.starts_with(['+', '^', '@']) && !selector.contains(['{', '}']) && !OTHERS.iter().any(|other| selector.contains(other))
}

/// The sites in `a.com,~b.a.com`: the ones it's for, and the ones it's not. None if there are some,
/// and not one that can be told to WebKit.
fn domains(text: &str, between: char) -> Option<(Vec<String>, Vec<String>)> {
    let (mut on, mut off) = (Vec::new(), Vec::new());
    let mut lost = false;
    for site in text.split(between).map(str::trim).filter(|site| !site.is_empty()) {
        let (into, name) = match site.strip_prefix('~') {
            Some(name) => (&mut off, name),
            None => (&mut on, site),
        };
        if name.contains('.') && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b".-_".contains(&byte)) {
            into.push(name.to_ascii_lowercase());
        } else if !site.starts_with('~') {
            lost = true;
        }
    }
    if on.is_empty() && lost {
        return None;
    }
    on.sort();
    on.dedup();
    Some((on, off))
}

/// Each site with its subdomains.
fn starred(sites: &[String]) -> Vec<String> {
    sites.iter().map(|site| format!("*{site}")).collect()
}

/// A rule about requests: `||ads.example^$third-party`.
fn request(line: &str, rules: &mut Rules) {
    let (line, allow) = match line.strip_prefix("@@") {
        Some(line) => (line, true),
        None => (line, false),
    };
    // One in slashes is a regular expression, in a dialect WebKit doesn't have.
    if line.starts_with('/') && (line.ends_with('/') || line.contains("/$")) && line.len() > 1 && line.contains(['\\', '[', '(']) {
        return;
    }
    let (pattern, options) = match line.rfind('$') {
        Some(at) if !line[at + 1..].is_empty() && line[at + 1..].starts_with(|first: char| first.is_ascii_alphanumeric() || first == '~') => (&line[..at], &line[at + 1..]),
        _ => (line, ""),
    };
    let mut kinds: Vec<&str> = Vec::new();
    let mut but: Vec<&str> = Vec::new();
    let mut framed = false;
    let mut page = false;
    let mut popup = false;
    let mut party = None;
    let mut sites = (Vec::new(), Vec::new());
    let mut exact = false;
    let mut insist = false;
    let mut hides = false;
    for option in options.split(',').filter(|option| !option.is_empty()) {
        let (no, name) = option.strip_prefix('~').map_or((false, option), |name| (true, name));
        let kind = match name {
            "script" => "script",
            "image" => "image",
            "stylesheet" | "css" => "style-sheet",
            "font" => "font",
            "media" => "media",
            "xmlhttprequest" | "xhr" => "fetch",
            "websocket" => "websocket",
            "ping" | "beacon" => "ping",
            "other" | "object" => "other",
            "subdocument" | "frame" => {
                if no { but.push("document") } else { framed = true }
                continue;
            }
            "popup" if !no => {
                popup = true;
                continue;
            }
            "document" | "doc" if !no => {
                page = true;
                continue;
            }
            "third-party" | "3p" | "strict3p" => {
                party = Some(if no { "first-party" } else { "third-party" });
                continue;
            }
            "first-party" | "1p" | "strict1p" => {
                party = Some(if no { "third-party" } else { "first-party" });
                continue;
            }
            "all" => continue,
            "match-case" => {
                exact = true;
                continue;
            }
            "important" => {
                insist = true;
                continue;
            }
            "elemhide" | "ehide" | "generichide" | "ghide" | "specifichide" | "shide" if allow => {
                hides = true;
                continue;
            }
            _ if name.starts_with("domain=") || name.starts_with("from=") => {
                let Some(named) = domains(name.split_once('=').map_or("", |(_, sites)| sites), '|') else { return };
                sites = named;
                continue;
            }
            // Refused all the same, though what was to be given in its place isn't.
            _ if name.starts_with("redirect=") && !allow => continue,
            _ => return,
        };
        if no { but.push(kind) } else { kinds.push(kind) }
    }
    // WebKit takes one of the two. A few sites too many are spared, rather than too few.
    if !sites.0.is_empty() && !sites.1.is_empty() && !allow {
        return;
    }
    let host = whole_host(pattern);
    let Some(filter) = expression(pattern) else { return };
    if filter == ".*" && !allow && sites.0.is_empty() {
        return;
    }
    let make = |kinds: &[&str], framed: bool, party: Option<&str>| {
        let mut trigger = json!({ "url-filter": filter });
        // A host is always in small letters by the time it's looked at.
        if exact || host.is_some() {
            trigger["url-filter-is-case-sensitive"] = json!(true);
        }
        if !kinds.is_empty() {
            trigger["resource-type"] = json!(kinds);
        }
        if framed {
            trigger["load-context"] = json!(["child-frame"]);
        }
        if let Some(party) = party {
            trigger["load-type"] = json!([party]);
        }
        if !sites.0.is_empty() {
            trigger["if-domain"] = json!(starred(&sites.0));
        } else if !sites.1.is_empty() {
            trigger["unless-domain"] = json!(starred(&sites.1));
        }
        json!({ "trigger": trigger, "action": { "type": if allow { "ignore-previous-rules" } else { "block" } } })
    };
    if hides || (allow && page) {
        // Everything on a site is left as it is: it has to be a site to be said to WebKit.
        let Some(site) = host else { return };
        let rule = json!({ "trigger": { "url-filter": ".*", "if-domain": [format!("*{site}")] }, "action": { "type": "ignore-previous-rules" } });
        if page { rules.allow.push(rule) } else { rules.show.push(rule) }
        return;
    }
    let to = if allow { &mut rules.allow } else if insist { &mut rules.insist } else { &mut rules.block };
    let some = !kinds.is_empty() || framed || popup || page;
    if popup {
        to.push(make(&["popup"], false, None));
    }
    if page {
        to.push(make(&["document"], false, None));
    }
    if framed {
        to.push(make(&["document"], true, party));
    }
    if !kinds.is_empty() {
        to.push(make(&kinds, false, party));
    }
    if some {
        return;
    }
    const ALL: &[&str] = &["image", "style-sheet", "script", "font", "svg-document", "media", "fetch", "websocket", "ping", "other"];
    if but.is_empty() && (party == Some("third-party") || (host.is_some() && !allow)) {
        // A page of the site's own is never a third party to itself, so this can't stop somebody
        // going there. And one named with no conditions at all is nowhere anybody means to go: it's
        // what a pop-up or a redirect leads to.
        to.push(make(&[], false, party));
    } else {
        let kinds: Vec<&str> = ALL.iter().filter(|kind| !but.contains(kind)).copied().collect();
        to.push(make(&kinds, false, party));
        if !but.contains(&"document") {
            to.push(make(&["document"], true, party));
        }
    }
}

/// The hosts that `lists` refuse to pop-ups wherever they come from.
pub fn popups(lists: &[&str]) -> HashSet<String> {
    let (mut found, mut spared) = (HashSet::new(), HashSet::new());
    for line in lists.iter().flat_map(|list| wanted(list)) {
        let (line, to) = match line.strip_prefix("@@") {
            Some(line) => (line, &mut spared),
            None => (line, &mut found),
        };
        let Some((pattern, options)) = line.split_once('$') else { continue };
        let plain = |option: &str| ["popup", "document", "doc", "third-party", "3p", "important"].contains(&option);
        if let Some(host) = whole_host(pattern).filter(|_| options.split(',').any(|option| option == "popup") && options.split(',').all(plain)) {
            to.insert(host.to_ascii_lowercase());
        }
    }
    found.retain(|host| !spared.contains(host));
    found
}

/// The style sheets in `lists`, with the pages each is for, as WebKit writes them. A list asks for
/// one where hiding something leaves a page that can't be scrolled.
pub fn styles(lists: &[&str]) -> Vec<(String, Vec<String>)> {
    let mut found: BTreeMap<String, HashSet<String>> = BTreeMap::new();
    for line in lists.iter().flat_map(|list| wanted(list)) {
        let Some((sites, rule)) = line.split_once("##") else { continue };
        let Some((selector, style)) = rule.strip_suffix(')').and_then(|rule| rule.split_once(":style(")) else { continue };
        // Nothing that could fetch something or end the rule it's in.
        if !plain(selector) || !style.bytes().all(|byte| byte.is_ascii_alphanumeric() || b" :;!-.%".contains(&byte)) {
            continue;
        }
        if let Some((on, off)) = domains(sites, ',')
            && !on.is_empty()
            && off.is_empty()
        {
            found.entry(format!("{selector} {{ {style} }}")).or_default().extend(on);
        }
    }
    let page = |site: String| [format!("https://*.{site}/*"), format!("http://*.{site}/*")];
    found.into_iter().map(|(css, sites)| (css, sites.into_iter().flat_map(page).collect())).collect()
}

/// The host in `||ads.example^`, if the pattern is that and nothing more.
fn whole_host(pattern: &str) -> Option<&str> {
    let host = pattern.strip_prefix("||")?;
    let host = host.strip_suffix('^').or_else(|| host.strip_suffix("^*")).unwrap_or(host);
    (host.contains('.') && !host.ends_with('.') && host.bytes().all(|byte| byte.is_ascii_alphanumeric() || b".-".contains(&byte))).then_some(host)
}

/// An Adblock Plus pattern as a regular expression in WebKit's dialect.
fn expression(pattern: &str) -> Option<String> {
    if !pattern.is_ascii() {
        return None;
    }
    if let Some(host) = whole_host(pattern) {
        return Some(format!("{HOST}{}{AFTER_HOST}", host.replace('.', "\\.").to_ascii_lowercase()));
    }
    let (mut made, rest) = if let Some(rest) = pattern.strip_prefix("||") {
        (HOST.to_string(), rest)
    } else if let Some(rest) = pattern.strip_prefix('|') {
        ("^".to_string(), rest)
    } else {
        (String::new(), pattern.trim_start_matches('*'))
    };
    let (rest, ended) = rest.strip_suffix('|').map_or((rest, false), |rest| (rest, true));
    let rest = if ended { rest } else { rest.trim_end_matches('*') };
    for letter in rest.chars() {
        match letter {
            '*' => made.push_str(".*"),
            '^' => made.push_str(APART),
            '.' | '?' | '+' | '$' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '\\' => {
                made.push('\\');
                made.push(letter);
            }
            _ => made.push(letter),
        }
    }
    if ended {
        made.push('$');
    }
    Some(if made.is_empty() { ".*".to_string() } else { made })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(list: &str) -> Vec<Value> {
        serde_json::from_str(&rules(&[list]).0).unwrap()
    }

    #[test]
    fn a_host_is_refused_with_its_subdomains() {
        let rules = made("||ads.example^$third-party");
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0]["trigger"]["url-filter"], r"^[^:]+://+([^/:]+\.)?ads\.example[/:]");
        assert_eq!(rules[0]["trigger"]["load-type"], json!(["third-party"]));
        assert_eq!(rules[0]["action"]["type"], "block");
    }

    #[test]
    fn a_path_never_refuses_the_page_somebody_goes_to() {
        for rule in made("/banner/ads/") {
            let kinds = rule["trigger"]["resource-type"].as_array().unwrap();
            assert!(!kinds.contains(&json!("document")) || rule["trigger"]["load-context"] == json!(["child-frame"]));
        }
    }

    #[test]
    fn what_is_allowed_comes_after_what_is_refused() {
        let rules = made("@@||good.example^$script\n||good.example^\nexample.com##.ad");
        let kinds: Vec<&str> = rules.iter().map(|rule| rule["action"]["type"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["css-display-none", "block", "ignore-previous-rules"]);
    }

    #[test]
    fn popups_are_refused_as_popups() {
        let rules = made("||pop.example^$popup,third-party");
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0]["trigger"]["resource-type"], json!(["popup"]));
    }

    #[test]
    fn a_popup_can_be_told_by_its_host() {
        let found = popups(&["! list\n||pop.example^$popup,third-party\n||one.example^$popup,domain=a.example\n||all.example^\n||path.example/x$popup\n||fine.example^$popup\n@@||fine.example^$popup"]);
        assert_eq!(found.into_iter().collect::<Vec<_>>(), ["pop.example"]);
    }

    #[test]
    fn a_style_is_only_for_its_sites() {
        let mut found = styles(&["a.example##body:style(overflow: auto !important;)\nb.example##body:style(overflow: auto !important;)\n##html:style(top: 0)\nc.example##.x:style(background: url(//d.example/x))\nc.example##.x:has-text(a):style(top: 0)"]);
        found.iter_mut().for_each(|(_, sites)| sites.sort());
        assert_eq!(found, [("body { overflow: auto !important; }".to_string(), ["http://*.a.example/*", "http://*.b.example/*", "https://*.a.example/*", "https://*.b.example/*"].map(String::from).to_vec())]);
    }

    #[test]
    fn hiding_keeps_to_its_sites() {
        let rules = made("##.ad\n##.banner\n~a.example##.box\nb.example,c.example##.side\nd.example#@#.ad");
        assert!(rules.iter().any(|rule| rule["trigger"].get("if-domain") == Some(&json!(["*b.example", "*c.example"])) && rule["action"]["selector"] == ".side"));
        assert!(rules.iter().any(|rule| rule["trigger"].get("unless-domain") == Some(&json!(["*d.example"])) && rule["action"]["selector"] == ".ad"));
        assert!(rules.iter().any(|rule| rule["trigger"].get("unless-domain").is_none() && rule["action"]["selector"] == ".banner"));
    }

    #[test]
    fn what_webkit_cannot_do_is_left_out() {
        let list = "example.com##+js(set, a, true)\nexample.com##.a:has-text(/x/)\n/ads[0-9]+/\n||x.example^$csp=script-src\n||y.example^$removeparam=z\ngoogle.*##.ad\n!#if env_firefox\n||fox.example^\n!#endif";
        assert!(made(list).is_empty());
    }

    #[test]
    fn a_rule_taken_back_is_gone() {
        assert!(made("||a.example^$script\n||a.example^$script,badfilter").is_empty());
    }
}
