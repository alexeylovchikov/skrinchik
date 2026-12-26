//! The keys that take a screenshot from any program on macOS: which ones the user chose in
//! Preferences, how they are kept in the settings and shown, and what the system calls them.

use egui::{Key, Modifiers};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shortcut {
    pub control: bool,
    pub option: bool,
    pub shift: bool,
    pub command: bool,
    pub key: Key,
}

/// Beside the system's own shortcuts for screenshots, on 3, 4 and 5.
impl Default for Shortcut {
    fn default() -> Self {
        Shortcut { control: false, option: false, shift: true, command: true, key: Key::Num2 }
    }
}

/// The keys that can be chosen, each with the number the system knows it by. The number is
/// that of the place on the keyboard, whatever the layout writes there.
const KEYS: &[(Key, u32)] = &[
    (Key::A, 0x00),
    (Key::S, 0x01),
    (Key::D, 0x02),
    (Key::F, 0x03),
    (Key::H, 0x04),
    (Key::G, 0x05),
    (Key::Z, 0x06),
    (Key::X, 0x07),
    (Key::C, 0x08),
    (Key::V, 0x09),
    (Key::B, 0x0b),
    (Key::Q, 0x0c),
    (Key::W, 0x0d),
    (Key::E, 0x0e),
    (Key::R, 0x0f),
    (Key::Y, 0x10),
    (Key::T, 0x11),
    (Key::Num1, 0x12),
    (Key::Num2, 0x13),
    (Key::Num3, 0x14),
    (Key::Num4, 0x15),
    (Key::Num6, 0x16),
    (Key::Num5, 0x17),
    (Key::Equals, 0x18),
    (Key::Num9, 0x19),
    (Key::Num7, 0x1a),
    (Key::Minus, 0x1b),
    (Key::Num8, 0x1c),
    (Key::Num0, 0x1d),
    (Key::CloseBracket, 0x1e),
    (Key::O, 0x1f),
    (Key::U, 0x20),
    (Key::OpenBracket, 0x21),
    (Key::I, 0x22),
    (Key::P, 0x23),
    (Key::L, 0x25),
    (Key::J, 0x26),
    (Key::Quote, 0x27),
    (Key::K, 0x28),
    (Key::Semicolon, 0x29),
    (Key::Backslash, 0x2a),
    (Key::Comma, 0x2b),
    (Key::Slash, 0x2c),
    (Key::N, 0x2d),
    (Key::M, 0x2e),
    (Key::Period, 0x2f),
    (Key::Backtick, 0x32),
    (Key::F1, 0x7a),
    (Key::F2, 0x78),
    (Key::F3, 0x63),
    (Key::F4, 0x76),
    (Key::F5, 0x60),
    (Key::F6, 0x61),
    (Key::F7, 0x62),
    (Key::F8, 0x64),
    (Key::F9, 0x65),
    (Key::F10, 0x6d),
    (Key::F11, 0x67),
    (Key::F12, 0x6f),
    (Key::F13, 0x69),
    (Key::F14, 0x6b),
    (Key::F15, 0x71),
    (Key::F16, 0x6a),
    (Key::F17, 0x40),
    (Key::F18, 0x4f),
    (Key::F19, 0x50),
];

impl Shortcut {
    /// The keys pressed, if they can be taken for the whole system: a key alone, or with one
    /// other such as Cmd+S, is what every program uses itself. The F keys may go alone.
    pub fn pressed(key: Key, held: Modifiers) -> Option<Shortcut> {
        let s = Shortcut { control: held.ctrl, option: held.alt, shift: held.shift, command: held.command, key };
        s.usable().then_some(s)
    }

    fn usable(&self) -> bool {
        let held = [self.control, self.option, self.shift, self.command].into_iter().filter(|h| *h).count();
        let spare = self.function().is_some() || (held >= 2 && (self.control || self.command));
        spare && self.code().is_some()
    }

    /// 5 for F5.
    fn function(&self) -> Option<u32> {
        self.key.name().strip_prefix('F').and_then(|n| n.parse().ok())
    }

    /// As the settings keep it: `shift+cmd+2`.
    pub fn from_setting(text: &str) -> Option<Shortcut> {
        let (held, key) = text.trim().rsplit_once('+').unwrap_or(("", text.trim()));
        let mut s = Shortcut { control: false, option: false, shift: false, command: false, key: Key::from_name(key)? };
        for name in held.split('+').filter(|n| !n.is_empty()) {
            match name {
                "ctrl" => s.control = true,
                "alt" => s.option = true,
                "shift" => s.shift = true,
                "cmd" => s.command = true,
                _ => return None,
            }
        }
        s.usable().then_some(s)
    }

    pub fn setting(&self) -> String {
        let held = [(self.control, "ctrl+"), (self.option, "alt+"), (self.shift, "shift+"), (self.command, "cmd+")];
        held.iter().filter(|(on, _)| *on).map(|(_, name)| *name).chain([self.key.name()]).collect()
    }

    /// As macOS writes it, in its order: ⇧⌘2.
    pub fn shown(&self) -> String {
        let held = [(self.control, "⌃"), (self.option, "⌥"), (self.shift, "⇧"), (self.command, "⌘")];
        held.iter().filter(|(on, _)| *on).map(|(_, sign)| *sign).chain([self.key_shown()]).collect()
    }

    fn key_shown(&self) -> &'static str {
        match self.key {
            Key::Minus => "-",
            Key::Quote => "'",
            key => key.symbol_or_name(),
        }
    }

    /// The number of the key for the system.
    pub fn code(&self) -> Option<u32> {
        KEYS.iter().find(|(k, _)| *k == self.key).map(|(_, code)| *code)
    }

    /// The keys held with it, as Carbon counts them.
    pub fn carbon_modifiers(&self) -> u32 {
        [(self.command, 0x100), (self.shift, 0x200), (self.option, 0x800), (self.control, 0x1000)].iter().filter(|(on, _)| *on).map(|(_, bit)| bit).sum()
    }

    /// What a menu row is told to show the key by: its letter, or the private character the
    /// system has for each F key.
    pub fn menu_key(&self) -> String {
        match self.function() {
            Some(n) => char::from_u32(0xf703 + n).map(String::from).unwrap_or_default(),
            None => self.key_shown().to_lowercase(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_keep_every_key() {
        for (key, _) in KEYS {
            let s = Shortcut { control: true, option: true, shift: false, command: true, key: *key };
            assert_eq!(Shortcut::from_setting(&s.setting()), Some(s));
        }
        assert_eq!(Shortcut::default().setting(), "shift+cmd+2");
        assert_eq!(Shortcut::from_setting("F6").map(|s| s.setting()).as_deref(), Some("F6"));
        for bad in ["", "2", "cmd+2", "shift+a", "hyper+cmd+2", "shift+cmd+Escape", "shift+cmd+"] {
            assert_eq!(Shortcut::from_setting(bad), None, "{bad}");
        }
    }

    #[test]
    fn shown_as_macos_writes_it() {
        assert_eq!(Shortcut::default().shown(), "⇧⌘2");
        assert_eq!(Shortcut::from_setting("cmd+shift+alt+ctrl+a").unwrap().shown(), "⌃⌥⇧⌘A");
        assert_eq!(Shortcut::from_setting("F6").unwrap().menu_key(), "\u{f709}");
        assert_eq!(Shortcut::from_setting("alt+cmd+P").unwrap().menu_key(), "p");
    }

    #[test]
    fn the_system_is_told_the_same_keys() {
        assert_eq!((Shortcut::default().code(), Shortcut::default().carbon_modifiers()), (Some(0x13), 0x300));
        let codes: std::collections::HashSet<u32> = KEYS.iter().map(|(_, c)| *c).collect();
        assert_eq!(codes.len(), KEYS.len(), "two keys with one number");
    }

    #[test]
    fn keys_other_programs_need_are_not_taken() {
        let cmd = Modifiers { command: true, ..Modifiers::NONE };
        assert_eq!(Shortcut::pressed(Key::S, cmd), None);
        assert_eq!(Shortcut::pressed(Key::S, Modifiers::NONE), None);
        // Option and Shift type a letter of their own
        assert_eq!(Shortcut::pressed(Key::S, Modifiers { alt: true, shift: true, ..Modifiers::NONE }), None);
        assert_eq!(Shortcut::pressed(Key::Space, Modifiers { shift: true, ..cmd }), None);
        assert_eq!(Shortcut::pressed(Key::S, Modifiers { alt: true, ..cmd }).unwrap().shown(), "⌥⌘S");
        assert_eq!(Shortcut::pressed(Key::F6, Modifiers::NONE).unwrap().shown(), "F6");
    }
}
