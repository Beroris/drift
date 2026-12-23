//! Drift's keyboard shortcuts as a Mac has them, named the way the interface knows them.
//!
//! The interface was written for Windows and names every shortcut by its Windows keys:
//! "ctrl+t", "ctrl+shift+t", "alt+left". On a Mac, Command does what Control does there, so
//! Command+T is passed on as "ctrl+t". Control keeps the few jobs it has in Mac browsers
//! (Control+Tab), and otherwise stays with text fields, where it moves the caret. Option is
//! left alone too: it types accents and moves by words.
//!
//! A few shortcuts move to keys a Mac leaves free, because the Windows ones belong to the
//! system: Command+M minimises and Command+H hides, so mute is Shift+Command+M and history is
//! Command+Y, as in Safari and Chrome.
//!
//! A key the person gives to something is kept by its Windows name too, and settings sync takes it
//! to their other computers, so every one of those has one key here: Ctrl is Command, Alt on its
//! own is Control+Option (Option alone types), and a key macOS or Drift already has a use for is
//! pressed with Control and Option as well. `shortcut` in ui/shared/platform.js shows them so.

/// A key pressed, as AppKit reports it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Press<'a> {
    /// The hardware key code.
    pub code: u16,
    /// What the key types with no modifier but Shift: `charactersIgnoringModifiers`.
    pub chars: &'a str,
    pub cmd: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Press<'_> {
    /// The keys as pressed, `meta+shift+k`, for a site that is offered a letter first: a site on
    /// a Mac listens for Command, and some of Drift's keys here aren't the letter they stand for.
    pub fn pressed(&self) -> Option<String> {
        let letter = self.chars.to_lowercase();
        if letter.len() != 1 || !letter.chars().all(|letter| letter.is_ascii_lowercase()) {
            return None;
        }
        let held = [(self.ctrl, "ctrl+"), (self.alt, "alt+"), (self.shift, "shift+"), (self.cmd, "meta+")];
        Some(held.iter().filter(|(down, _)| *down).map(|(_, name)| *name).collect::<String>() + &letter)
    }
}

/// What Drift is doing when the key comes.
#[derive(Clone, Copy, Debug, Default)]
pub struct State<'a> {
    /// A page has the keyboard, not the interface.
    pub page: bool,
    /// Control+Tab is being held to walk the tabs.
    pub switching: bool,
    /// Shortcuts that open an extension's pop-up, in the interface's names.
    pub extensions: &'a [String],
    /// Keys the person has given to something, and keys they've let go of.
    pub taken: &'a [String],
    pub freed: &'a [String],
    /// The Shortcuts page is waiting for a key.
    pub recording: bool,
}

// Key codes that don't depend on the keyboard's layout.
pub const TAB: u16 = 48;
pub const ESCAPE: u16 = 53;
pub const DELETE: u16 = 51;
pub const FORWARD_DELETE: u16 = 117;
pub const PAGE_UP: u16 = 116;
pub const PAGE_DOWN: u16 = 121;
pub const LEFT: u16 = 123;
pub const RIGHT: u16 = 124;
const COMMA: u16 = 43;
const LEFT_BRACKET: u16 = 33;
const RIGHT_BRACKET: u16 = 30;
const EQUALS: u16 = 24;
const MINUS: u16 = 27;
const KEYPAD_PLUS: u16 = 69;
const KEYPAD_MINUS: u16 = 78;

/// The Command shortcuts that are Drift's, by the letter or digit pressed with Command and
/// whatever else is held: the name the interface knows each by.
const COMMAND: &[(&str, &str)] = &[
    ("t", "ctrl+t"),
    ("n", "ctrl+n"),
    ("w", "ctrl+w"),
    ("shift+t", "ctrl+shift+t"),
    ("l", "ctrl+l"),
    ("k", "ctrl+k"),
    ("b", "ctrl+b"),
    ("shift+b", "ctrl+shift+b"),
    ("shift+c", "ctrl+shift+c"),
    ("d", "ctrl+d"),
    ("shift+d", "ctrl+shift+d"),
    ("alt+c", "ctrl+alt+c"),
    ("alt+v", "ctrl+alt+v"),
    ("alt+u", "ctrl+alt+u"),
    // Split with the next tab, stacked: Option+Command+H is the system's, for hiding the others.
    ("alt+s", "ctrl+alt+h"),
    ("alt+g", "ctrl+alt+g"),
    ("alt+l", "ctrl+alt+l"),
    ("alt+o", "ctrl+alt+o"),
    ("alt+k", "ctrl+alt+k"),
    ("alt+shift+c", "ctrl+alt+shift+c"),
    // Pop the video out: Option+P types a letter.
    ("alt+p", "alt+p"),
    ("shift+l", "alt+shift+l"),
    ("shift+s", "ctrl+shift+s"),
    ("shift+n", "ctrl+shift+n"),
    ("shift+p", "ctrl+shift+p"),
    ("u", "ctrl+u"),
    ("shift+a", "ctrl+shift+a"),
    // Mute: Command+M is the system's, for minimising.
    ("shift+m", "ctrl+shift+m"),
    // History: Command+H is the system's, for hiding.
    ("y", "ctrl+h"),
    ("j", "ctrl+j"),
    ("r", "ctrl+r"),
    ("shift+r", "ctrl+r"),
    // These the engine does by itself on Windows, and the interface does here.
    ("f", "ctrl+f"),
    ("g", "ctrl+g"),
    ("shift+g", "ctrl+shift+g"),
    ("p", "ctrl+p"),
    ("alt+i", "ctrl+shift+i"),
    ("0", "ctrl+0"),
    ("1", "ctrl+1"),
    ("2", "ctrl+2"),
    ("3", "ctrl+3"),
    ("4", "ctrl+4"),
    ("5", "ctrl+5"),
    ("6", "ctrl+6"),
    ("7", "ctrl+7"),
    ("8", "ctrl+8"),
    ("9", "ctrl+9"),
];

/// Keys by their Windows names that can't be pressed with Command for Ctrl: macOS has a use for
/// those, or Drift keeps another shortcut there. They are pressed with Control, Option and Command.
/// The same list is in ui/shared/platform.js.
const ELSEWHERE: &[&str] = &[
    "ctrl+q", "ctrl+m", "ctrl+e", "ctrl+`", "ctrl+space", "ctrl+shift+q", "ctrl+shift+w", "ctrl+shift+/", "ctrl+shift+3", "ctrl+shift+4", "ctrl+shift+5", "ctrl+alt+d", "ctrl+alt+shift+v",
    "ctrl+[", "ctrl+]", "ctrl+shift+[", "ctrl+shift+]", "ctrl+shift+l", "ctrl+shift+backspace", "ctrl+alt+i", "ctrl+alt+p", "ctrl+alt+s",
];

/// Command with these is macOS's too, and what they're called on Windows has a key of its own here.
const SYSTEM: &[&str] = &["ctrl+h", "ctrl+alt+h"];

/// These do what the same key does without Shift until they're given to something.
const SPARE: &[&str] = &["ctrl+shift+r", "ctrl+shift+="];

/// The shortcut a key press stands for, if it's one of Drift's: its name, and whether the view
/// that has the keyboard should be kept from seeing the key.
///
/// Keys the person has changed come first: one they've given to something is Drift's whatever it
/// was before, and one they've let go of is nobody's.
pub fn shortcut(press: Press, state: State) -> Option<(String, bool)> {
    let began = ours(press, state);
    if !state.recording && state.taken.is_empty() && state.freed.is_empty() {
        return began;
    }
    let plain = plain_name(press);
    if state.recording {
        return match began {
            Some((name, _)) if !plain.as_ref().is_some_and(|plain| SPARE.contains(&plain.as_str())) => Some((name, true)),
            _ => plain.map(|name| (name, true)),
        };
    }
    if let Some(name) = plain.filter(|name| state.taken.contains(name)) {
        return Some((name, true));
    }
    began.filter(|(name, _)| !state.freed.contains(name) || state.taken.contains(name) || state.extensions.contains(name))
}

/// The function keys, F1 to F12, by their codes.
const FUNCTION: &[u16] = &[122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111];

/// What a key is called with what's held, in the interface's names (`comboOf` in
/// ui/shared/actions.js): "ctrl+shift+x" for Shift+Command+X, "alt+x" for Control+Option+X. Only
/// keys something could be given to have one: with Command, with Control and Option, or F1 and on,
/// and Escape, which stops the Shortcuts page waiting. Option alone types letters and Control
/// belongs to text fields, so neither counts by itself.
fn plain_name(press: Press) -> Option<String> {
    let Press { code, chars, cmd, ctrl, alt, shift } = press;
    if code == ESCAPE && !cmd && !ctrl && !alt {
        return Some("escape".to_string());
    }
    let function = FUNCTION.iter().position(|each| *each == code).map(|at| format!("f{}", at + 1));
    match (cmd, ctrl, alt) {
        (true, false, _) | (_, true, true) => {}
        (false, false, _) if function.is_some() => {}
        _ => return None,
    }
    let first = chars.chars().next()?.to_ascii_lowercase();
    let name = match code {
        _ if function.is_some() => function?,
        LEFT => "left".into(),
        RIGHT => "right".into(),
        125 => "down".into(),
        126 => "up".into(),
        PAGE_UP => "pageup".into(),
        PAGE_DOWN => "pagedown".into(),
        115 => "home".into(),
        119 => "end".into(),
        DELETE => "backspace".into(),
        FORWARD_DELETE => "delete".into(),
        36 | 76 => "enter".into(),
        TAB => "tab".into(),
        49 => "space".into(),
        EQUALS | KEYPAD_PLUS => "=".into(),
        MINUS | KEYPAD_MINUS => "-".into(),
        COMMA => ",".into(),
        47 => ".".into(),
        44 => "/".into(),
        41 => ";".into(),
        39 => "'".into(),
        42 => "\\".into(),
        LEFT_BRACKET => "[".into(),
        RIGHT_BRACKET => "]".into(),
        50 => "`".into(),
        _ if first.is_ascii_alphanumeric() => first.to_string(),
        // Shift with a digit types something else: the key says which it was.
        _ => {
            let digit = [29, 18, 19, 20, 21, 23, 22, 26, 28, 25].iter().position(|each| *each == code)?;
            digit.to_string()
        },
    };
    let shift = if shift { "shift+" } else { "" };
    if cmd && ctrl {
        return [format!("ctrl+{shift}{name}"), format!("ctrl+alt+{shift}{name}")].into_iter().find(|name| ELSEWHERE.contains(&name.as_str()));
    }
    let name = format!("{}{}{shift}{name}", if cmd { "ctrl+" } else { "" }, if alt { "alt+" } else { "" });
    Some(name).filter(|name| !ELSEWHERE.contains(&name.as_str()) && !SYSTEM.contains(&name.as_str()))
}

/// The shortcut a key press stands for as Drift begins, before anyone has changed any.
fn ours(press: Press, state: State) -> Option<(String, bool)> {
    let Press { code, chars, cmd, ctrl, alt, shift } = press;
    let first = chars.chars().next().map(|letter| letter.to_ascii_lowercase());
    // Escape is told to the interface and still reaches the page, as on Windows. In the
    // interface the interface hears it itself.
    if code == ESCAPE && !cmd && !ctrl && !alt {
        return state.page.then(|| ("escape".to_string(), false));
    }
    if ctrl && !cmd {
        // Control+Tab walks the tabs, as in every Mac browser.
        if code == TAB && !alt {
            return Some((if shift { "ctrl+shift+tab" } else { "ctrl+tab" }.to_string(), true));
        }
        if (code == PAGE_DOWN || code == PAGE_UP) && !alt {
            let way = if code == PAGE_DOWN { "pagedown" } else { "pageup" };
            return Some((format!("ctrl+{}{way}", if shift { "shift+" } else { "" }), true));
        }
        // With Control still down from Control+Tab, J and K step through the list too. Any
        // other time Control+K is the text field's: it cuts to the end of the line.
        if state.switching && !alt && !shift && matches!(first, Some('j' | 'k')) {
            return Some((format!("ctrl+{}", first.unwrap_or('j')), true));
        }
        // Control and a digit goes to a workspace, as Alt and a digit does on Windows.
        if !alt && !shift && let Some(digit) = first.filter(|digit| ('1'..='9').contains(digit)) {
            return Some((format!("alt+{digit}"), true));
        }
        return None;
    }
    if !cmd || ctrl {
        return None;
    }
    // Command with keys that aren't letters.
    let name = match code {
        LEFT_BRACKET if !alt => Some(if shift { "ctrl+pageup" } else { "alt+left" }),
        RIGHT_BRACKET if !alt => Some(if shift { "ctrl+pagedown" } else { "alt+right" }),
        COMMA if !alt && !shift => Some("ctrl+,"),
        EQUALS | KEYPAD_PLUS if !alt => Some("ctrl+="),
        MINUS | KEYPAD_MINUS if !alt && !shift => Some("ctrl+-"),
        LEFT if alt && !shift => Some("ctrl+alt+left"),
        RIGHT if alt && !shift => Some("ctrl+alt+right"),
        DELETE | FORWARD_DELETE if shift && !alt => Some("ctrl+shift+delete"),
        _ => None,
    };
    if let Some(name) = name {
        return Some((name.to_string(), true));
    }
    // Keyboards that put brackets elsewhere still type them.
    match first {
        Some('[' | '{') if !alt => return Some((if shift { "ctrl+pageup" } else { "alt+left" }.to_string(), true)),
        Some(']' | '}') if !alt => return Some((if shift { "ctrl+pagedown" } else { "alt+right" }.to_string(), true)),
        Some('+') if !alt => return Some(("ctrl+=".to_string(), true)),
        _ => {}
    }
    let letter = first.filter(|letter| letter.is_ascii_alphanumeric())?;
    let held = format!("{}{}{letter}", if alt { "alt+" } else { "" }, if shift { "shift+" } else { "" });
    if let Some((_, name)) = COMMAND.iter().find(|(keys, _)| *keys == held) {
        return Some((name.to_string(), true));
    }
    // An extension's shortcut, written the Windows way: "ctrl+shift+u".
    let combo = format!("ctrl+{held}");
    state.extensions.contains(&combo).then_some((combo, true))
}

/// An extension's suggested key as its manifest writes it for the Mac ("Command+Shift+U",
/// "MacCtrl+Shift+U") or for everything ("Ctrl+Shift+U"), the way the interface reads it:
/// Command is Ctrl to the interface.
pub fn extension_keys(written: &str) -> Option<String> {
    let parts: Vec<String> = written.split('+').map(|part| part.trim().to_ascii_lowercase()).collect();
    // Control proper is the text field's on a Mac.
    if parts.iter().any(|part| part == "macctrl") {
        return None;
    }
    let key = parts.last()?;
    if key.len() != 1 || !key.chars().all(|letter| letter.is_ascii_alphanumeric()) {
        return None;
    }
    let has = |name: &str| parts.iter().any(|part| part == name);
    let command = has("command") || has("ctrl");
    command.then(|| format!("Ctrl+{}{}{}", if has("alt") || has("option") { "Alt+" } else { "" }, if has("shift") { "Shift+" } else { "" }, key.to_ascii_uppercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(chars: &str) -> Press<'_> {
        Press { code: 0, chars, cmd: true, ..Default::default() }
    }

    fn name(press: Press) -> Option<String> {
        shortcut(press, State { page: true, ..Default::default() }).map(|(name, _)| name)
    }

    #[test]
    fn command_is_control() {
        assert_eq!(name(cmd("t")).as_deref(), Some("ctrl+t"));
        assert_eq!(name(Press { shift: true, ..cmd("T") }).as_deref(), Some("ctrl+shift+t"));
        assert_eq!(name(cmd("1")).as_deref(), Some("ctrl+1"));
        assert_eq!(name(cmd("9")).as_deref(), Some("ctrl+9"));
        assert_eq!(name(Press { code: COMMA, ..cmd(",") }).as_deref(), Some("ctrl+,"));
        assert_eq!(name(Press { alt: true, ..cmd("v") }).as_deref(), Some("ctrl+alt+v"));
    }

    #[test]
    fn the_system_keeps_its_own() {
        for key in ["q", "h", "m", "c", "v", "x", "a", "z", "e", "o", "s", "`"] {
            assert_eq!(name(cmd(key)), None, "Command+{key}");
        }
        assert_eq!(name(Press { alt: true, ..cmd("h") }), None, "Option+Command+H hides the others");
        assert_eq!(name(Press { shift: true, ..cmd("z") }), None, "redo");
    }

    #[test]
    fn moved_shortcuts() {
        assert_eq!(name(cmd("y")).as_deref(), Some("ctrl+h"));
        assert_eq!(name(Press { shift: true, ..cmd("M") }).as_deref(), Some("ctrl+shift+m"));
        assert_eq!(name(Press { code: LEFT_BRACKET, ..cmd("[") }).as_deref(), Some("alt+left"));
        assert_eq!(name(Press { code: RIGHT_BRACKET, ..cmd("]") }).as_deref(), Some("alt+right"));
        assert_eq!(name(Press { code: LEFT_BRACKET, shift: true, ..cmd("{") }).as_deref(), Some("ctrl+pageup"));
        assert_eq!(name(Press { code: RIGHT_BRACKET, shift: true, ..cmd("}") }).as_deref(), Some("ctrl+pagedown"));
        assert_eq!(name(Press { code: LEFT, alt: true, ..cmd("") }).as_deref(), Some("ctrl+alt+left"));
        assert_eq!(name(Press { code: DELETE, shift: true, ..cmd("") }).as_deref(), Some("ctrl+shift+delete"));
        assert_eq!(name(Press { code: EQUALS, ..cmd("=") }).as_deref(), Some("ctrl+="));
        assert_eq!(name(Press { code: MINUS, ..cmd("-") }).as_deref(), Some("ctrl+-"));
        assert_eq!(name(Press { alt: true, ..cmd("i") }).as_deref(), Some("ctrl+shift+i"));
    }

    #[test]
    fn a_layout_with_brackets_elsewhere() {
        // A layout whose [ isn't on the US key: the character decides.
        assert_eq!(name(Press { code: 0, ..cmd("[") }).as_deref(), Some("alt+left"));
    }

    #[test]
    fn control_stays_with_text() {
        let ctrl = |chars| Press { code: 0, chars, ctrl: true, ..Default::default() };
        for key in ["a", "e", "k", "b", "f", "n", "p", "d", "h", "t", "j"] {
            assert_eq!(name(ctrl(key)), None, "Control+{key}");
        }
        assert_eq!(name(Press { code: TAB, ..ctrl("\t") }).as_deref(), Some("ctrl+tab"));
        assert_eq!(name(Press { code: TAB, shift: true, ..ctrl("\t") }).as_deref(), Some("ctrl+shift+tab"));
        assert_eq!(name(Press { code: PAGE_DOWN, ..ctrl("") }).as_deref(), Some("ctrl+pagedown"));
        assert_eq!(name(Press { code: PAGE_UP, shift: true, ..ctrl("") }).as_deref(), Some("ctrl+shift+pageup"));
        // J and K walk the list while Control+Tab is held.
        let walking = State { page: true, switching: true, ..Default::default() };
        assert_eq!(shortcut(ctrl("j"), walking).map(|(name, _)| name).as_deref(), Some("ctrl+j"));
        assert_eq!(shortcut(ctrl("k"), walking).map(|(name, _)| name).as_deref(), Some("ctrl+k"));
    }

    #[test]
    fn option_is_left_alone() {
        let alt = |code, chars| Press { code, chars, alt: true, ..Default::default() };
        assert_eq!(name(alt(LEFT, "")), None);
        assert_eq!(name(alt(RIGHT, "")), None);
        assert_eq!(name(alt(0, "d")), None);
        assert_eq!(name(alt(0, "e")), None);
    }

    #[test]
    fn escape() {
        let escape = Press { code: ESCAPE, chars: "\u{1b}", ..Default::default() };
        assert_eq!(shortcut(escape, State { page: true, ..Default::default() }), Some(("escape".to_string(), false)));
        assert_eq!(shortcut(escape, State { page: false, ..Default::default() }), None);
    }

    #[test]
    fn changed_keys() {
        let (taken, freed) = (vec!["ctrl+shift+x".to_string(), "f8".to_string()], vec!["ctrl+t".to_string(), "ctrl+h".to_string()]);
        let state = State { page: true, taken: &taken, freed: &freed, ..Default::default() };
        let named = |press| shortcut(press, state).map(|(name, _)| name);
        assert_eq!(named(Press { code: 7, shift: true, ..cmd("X") }).as_deref(), Some("ctrl+shift+x"));
        assert_eq!(named(Press { code: 100, chars: "\u{f70b}", ..Default::default() }).as_deref(), Some("f8"));
        assert_eq!(named(cmd("t")), None);
        assert_eq!(named(cmd("y")), None, "the library's key, by the name it goes under");
        assert_eq!(named(cmd("w")).as_deref(), Some("ctrl+w"));
        // While the Shortcuts page waits, every key is told, by the name it already has if any.
        let waiting = State { page: true, recording: true, ..Default::default() };
        let told = |press| shortcut(press, waiting).map(|(name, _)| name);
        assert_eq!(told(Press { code: 38, alt: true, ..cmd("j") }).as_deref(), Some("ctrl+alt+j"));
        assert_eq!(told(cmd("y")).as_deref(), Some("ctrl+h"));
        assert_eq!(told(Press { code: 22, shift: true, ..cmd("^") }).as_deref(), Some("ctrl+shift+6"));
        assert_eq!(told(cmd("q")), None);
        assert_eq!(told(Press { chars: "x", ..Default::default() }), None);
    }

    // What was given a key on Windows has one here, and pressed for the Shortcuts page it goes
    // back by the same name.
    #[test]
    fn keys_from_windows() {
        let there: Vec<String> = ["alt+x", "alt+shift+j", "alt+3", "ctrl+q", "ctrl+m", "ctrl+alt+s", "ctrl+shift+l", "ctrl+shift+r", "alt+f8", "ctrl+alt+j", "ctrl+h"].iter().map(|name| name.to_string()).collect();
        let state = State { page: true, taken: &there, ..Default::default() };
        let waiting = State { page: true, recording: true, ..Default::default() };
        let held = |chars, code, signs: &str| Press { code, chars, cmd: signs.contains('m'), ctrl: signs.contains('c'), alt: signs.contains('a'), shift: signs.contains('s') };
        for (press, name) in [
            (held("x", 7, "ca"), "alt+x"),
            (held("J", 38, "cas"), "alt+shift+j"),
            (held("3", 20, "c"), "alt+3"),
            (held("q", 12, "cam"), "ctrl+q"),
            (held("m", 46, "cam"), "ctrl+m"),
            (held("s", 1, "cam"), "ctrl+alt+s"),
            (held("L", 37, "cams"), "ctrl+shift+l"),
            (held("R", 15, "ms"), "ctrl+shift+r"),
            (held("\u{f70b}", 100, "a"), "alt+f8"),
            (held("j", 38, "am"), "ctrl+alt+j"),
            (held("y", 16, "m"), "ctrl+h"),
        ] {
            assert_eq!(shortcut(press, state), Some((name.to_string(), true)));
            assert_eq!(shortcut(press, waiting), Some((name.to_string(), true)));
        }
        // The Mac's own keys stay its own, and Drift's stay where they are.
        assert_eq!(shortcut(held("q", 12, "m"), state), None);
        assert_eq!(shortcut(held("m", 46, "m"), state), None);
        assert_eq!(shortcut(held("x", 7, "a"), state), None);
        assert_eq!(shortcut(held("s", 1, "am"), state), Some(("ctrl+alt+h".to_string(), true)));
        assert_eq!(shortcut(held("L", 37, "ms"), state), Some(("alt+shift+l".to_string(), true)));
        assert_eq!(shortcut(held("f", 3, "cm"), waiting), None);
        assert_eq!(shortcut(held("R", 15, "ms"), State::default()), Some(("ctrl+r".to_string(), true)));
    }

    // Option alone types: é, ñ, —. None of it is Drift's.
    #[test]
    fn option_types() {
        for (chars, code) in [("e", 14), ("n", 45), ("-", 27), ("s", 1), ("u", 32), ("i", 34)] {
            for shift in [false, true] {
                let press = Press { code, chars, alt: true, shift, ..Default::default() };
                assert_eq!(shortcut(press, State::default()), None, "{chars}");
            }
        }
    }

    #[test]
    fn workspaces() {
        let ctrl = Press { code: 19, chars: "2", ctrl: true, ..Default::default() };
        assert_eq!(name(ctrl).as_deref(), Some("alt+2"));
        assert_eq!(name(Press { alt: true, ..cmd("s") }).as_deref(), Some("ctrl+alt+h"));
    }

    #[test]
    fn extension_shortcuts() {
        let keys = vec!["ctrl+shift+u".to_string()];
        let state = State { page: true, extensions: &keys, ..Default::default() };
        assert_eq!(shortcut(Press { shift: true, ..cmd("U") }, state).map(|(name, _)| name).as_deref(), Some("ctrl+shift+u"));
        assert_eq!(extension_keys("Command+Shift+U").as_deref(), Some("Ctrl+Shift+U"));
        assert_eq!(extension_keys("Ctrl+Shift+L").as_deref(), Some("Ctrl+Shift+L"));
        assert_eq!(extension_keys("Alt+Shift+L"), None);
        assert_eq!(extension_keys("MacCtrl+Shift+L"), None);
        assert_eq!(extension_keys("Command+Option+X").as_deref(), Some("Ctrl+Alt+X"));
    }
}
