//! Parsing hotkey strings such as `ctrl+opt+cmd+b` into virtual key codes and
//! Carbon modifier masks.

use serde::{Deserialize, Serialize};

pub const CMD: u32 = 1 << 8;
pub const SHIFT: u32 = 1 << 9;
pub const OPT: u32 = 1 << 11;
pub const CTRL: u32 = 1 << 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Hotkey {
    pub key_code: u32,
    pub modifiers: u32,
}

impl Hotkey {
    pub fn parse(s: &str) -> Result<Hotkey, String> {
        let mut modifiers = 0;
        let mut key = None;
        for part in s.split('+').map(|p| p.trim().to_lowercase()) {
            match part.as_str() {
                "cmd" | "command" | "⌘" => modifiers |= CMD,
                "shift" | "⇧" => modifiers |= SHIFT,
                "opt" | "option" | "alt" | "⌥" => modifiers |= OPT,
                "ctrl" | "control" | "⌃" => modifiers |= CTRL,
                "" => return Err(format!("empty key in {s:?}")),
                k => {
                    if key.is_some() {
                        return Err(format!("more than one key in {s:?}"));
                    }
                    key = Some(key_code(k).ok_or_else(|| format!("unknown key {k:?}"))?);
                }
            }
        }
        let key_code = key.ok_or_else(|| format!("no key in {s:?}"))?;
        if modifiers == 0 && !(0x60..=0x7A).contains(&key_code) {
            return Err(format!("{s:?} needs a modifier"));
        }
        Ok(Hotkey {
            key_code,
            modifiers,
        })
    }
}

/// US ANSI virtual key codes (Events.h).
pub fn key_code(k: &str) -> Option<u32> {
    const LETTERS: [(char, u32); 36] = [
        ('a', 0x00),
        ('s', 0x01),
        ('d', 0x02),
        ('f', 0x03),
        ('h', 0x04),
        ('g', 0x05),
        ('z', 0x06),
        ('x', 0x07),
        ('c', 0x08),
        ('v', 0x09),
        ('b', 0x0B),
        ('q', 0x0C),
        ('w', 0x0D),
        ('e', 0x0E),
        ('r', 0x0F),
        ('y', 0x10),
        ('t', 0x11),
        ('1', 0x12),
        ('2', 0x13),
        ('3', 0x14),
        ('4', 0x15),
        ('6', 0x16),
        ('5', 0x17),
        ('9', 0x19),
        ('7', 0x1A),
        ('8', 0x1C),
        ('0', 0x1D),
        ('o', 0x1F),
        ('u', 0x20),
        ('i', 0x22),
        ('p', 0x23),
        ('l', 0x25),
        ('j', 0x26),
        ('k', 0x28),
        ('n', 0x2D),
        ('m', 0x2E),
    ];
    let mut chars = k.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if let Some((_, code)) = LETTERS.iter().find(|(l, _)| *l == c) {
            return Some(*code);
        }
        return match c {
            '=' => Some(0x18),
            '-' => Some(0x1B),
            ']' => Some(0x1E),
            '[' => Some(0x21),
            '\'' => Some(0x27),
            ';' => Some(0x29),
            '\\' => Some(0x2A),
            ',' => Some(0x2B),
            '/' => Some(0x2C),
            '.' => Some(0x2F),
            '`' => Some(0x32),
            _ => None,
        };
    }
    Some(match k {
        "space" => 0x31,
        "return" | "enter" => 0x24,
        "tab" => 0x30,
        "escape" | "esc" => 0x35,
        "delete" | "backspace" => 0x33,
        "left" => 0x7B,
        "right" => 0x7C,
        "down" => 0x7D,
        "up" => 0x7E,
        "f1" => 0x7A,
        "f2" => 0x78,
        "f3" => 0x63,
        "f4" => 0x76,
        "f5" => 0x60,
        "f6" => 0x61,
        "f7" => 0x62,
        "f8" => 0x64,
        "f9" => 0x65,
        "f10" => 0x6D,
        "f11" => 0x67,
        "f12" => 0x6F,
        _ => return None,
    })
}

/// The name `key_code` accepts for a virtual key code, for recording
/// shortcuts from raw key events.
pub fn key_name(code: u32) -> Option<&'static str> {
    const NAMES: [&str; 68] = [
        "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r",
        "s", "t", "u", "v", "w", "x", "y", "z", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9",
        "=", "-", "]", "[", "'", ";", "\\", ",", "/", ".", "`", "space", "return", "tab", "escape",
        "delete", "left", "right", "down", "up", "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8",
        "f9", "f10", "f11", "f12",
    ];
    NAMES.iter().copied().find(|n| key_code(n) == Some(code))
}

/// A shortcut for display, such as ⌃⌥⌘B.
pub fn pretty(s: &str) -> String {
    let parts: Vec<String> = s.split('+').map(|p| p.trim().to_lowercase()).collect();
    let has = |names: &[&str]| parts.iter().any(|p| names.contains(&p.as_str()));
    let mut out = String::new();
    if has(&["ctrl", "control", "⌃"]) {
        out.push('⌃');
    }
    if has(&["opt", "option", "alt", "⌥"]) {
        out.push('⌥');
    }
    if has(&["shift", "⇧"]) {
        out.push('⇧');
    }
    if has(&["cmd", "command", "⌘"]) {
        out.push('⌘');
    }
    let key = parts
        .iter()
        .rev()
        .find(|p| {
            ![
                "ctrl", "control", "opt", "option", "alt", "shift", "cmd", "command",
            ]
            .contains(&p.as_str())
        })
        .cloned()
        .unwrap_or_default();
    out.push_str(match key.as_str() {
        "space" => "Space",
        "return" | "enter" => "↩",
        "tab" => "⇥",
        "escape" | "esc" => "⎋",
        "delete" | "backspace" => "⌫",
        "left" => "←",
        "right" => "→",
        "up" => "↑",
        "down" => "↓",
        k => return out + &k.to_uppercase(),
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses() {
        let h = Hotkey::parse("ctrl+opt+cmd+b").unwrap();
        assert_eq!(h.key_code, 0x0B);
        assert_eq!(h.modifiers, CTRL | OPT | CMD);
        assert_eq!(Hotkey::parse("cmd+space").unwrap().key_code, 0x31);
        assert!(Hotkey::parse("f5").is_ok());
        assert!(Hotkey::parse("b").is_err());
        assert!(Hotkey::parse("cmd+a+b").is_err());
        assert!(Hotkey::parse("cmd+nope").is_err());
    }

    #[test]
    fn names_round_trip() {
        for name in ["a", "z", "0", "9", "space", "f12", "left", "\\", "`"] {
            assert_eq!(key_name(key_code(name).unwrap()), Some(name), "{name}");
        }
        assert_eq!(key_name(0x7F), None);
        assert_eq!(pretty("ctrl+opt+cmd+b"), "⌃⌥⌘B");
        assert_eq!(pretty("cmd+shift+space"), "⇧⌘Space");
    }
}
