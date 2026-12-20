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

/// What Drift is doing when the key comes.
#[derive(Clone, Copy, Debug, Default)]
pub struct State<'a> {
    /// A page has the keyboard, not the interface.
    pub page: bool,
    /// Control+Tab is being held to walk the tabs.
    pub switching: bool,
    /// Shortcuts that open an extension's pop-up, in the interface's names.
    pub extensions: &'a [String],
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
    ("shift+c", "ctrl+shift+c"),
    ("d", "ctrl+d"),
    ("shift+d", "ctrl+shift+d"),
    ("alt+c", "ctrl+alt+c"),
    ("alt+v", "ctrl+alt+v"),
    ("alt+u", "ctrl+alt+u"),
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
    ("alt+i", "ctrl+alt+i"),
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

/// The shortcut a key press stands for, if it's one of Drift's: its name, and whether the view
/// that has the keyboard should be kept from seeing the key.
pub fn shortcut(press: Press, state: State) -> Option<(String, bool)> {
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
        assert_eq!(name(Press { alt: true, ..cmd("i") }).as_deref(), Some("ctrl+alt+i"));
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
        let walking = State { page: true, switching: true, extensions: &[] };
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
    fn extension_shortcuts() {
        let keys = vec!["ctrl+shift+u".to_string()];
        let state = State { page: true, switching: false, extensions: &keys };
        assert_eq!(shortcut(Press { shift: true, ..cmd("U") }, state).map(|(name, _)| name).as_deref(), Some("ctrl+shift+u"));
        assert_eq!(extension_keys("Command+Shift+U").as_deref(), Some("Ctrl+Shift+U"));
        assert_eq!(extension_keys("Ctrl+Shift+L").as_deref(), Some("Ctrl+Shift+L"));
        assert_eq!(extension_keys("Alt+Shift+L"), None);
        assert_eq!(extension_keys("MacCtrl+Shift+L"), None);
        assert_eq!(extension_keys("Command+Option+X").as_deref(), Some("Ctrl+Alt+X"));
    }
}
