//! Interface language (Preferences → Language): English, the language the program is written
//! in, Russian or Kazakh. `tr("English text")` gives the text in the chosen language; a text
//! with no translation is shown in English.
//!
//! The translations are in `i18n_text.rs`: each English text, exactly as written in the code,
//! with its Russian and Kazakh versions.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    En,
    Ru,
    Kk,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ru => "ru",
            Lang::Kk => "kk",
        }
    }
    /// The language's own name, as it is shown in the language list.
    pub fn name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Ru => "Русский",
            Lang::Kk => "Қазақша",
        }
    }
    /// The language a code such as `ru`, `ru_KZ.UTF-8` or `kk-KZ` names; English for any other.
    pub fn from_code(code: &str) -> Lang {
        let code = code.trim().to_ascii_lowercase();
        let lang = code.split(['_', '-', '.', '@']).next().unwrap_or("");
        match lang {
            "ru" => Lang::Ru,
            "kk" | "kaz" => Lang::Kk,
            _ => Lang::En,
        }
    }
}

pub const ALL: [Lang; 3] = [Lang::En, Lang::Ru, Lang::Kk];

/// The settings key the chosen language is kept under.
pub const KEY: &str = "language";

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn set(lang: Lang) {
    LANG.store(lang as u8, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    match LANG.load(Ordering::Relaxed) {
        1 => Lang::Ru,
        2 => Lang::Kk,
        _ => Lang::En,
    }
}

/// Sets the language at start: the one named in `SKRINCHIK_LANG`, else the one chosen in
/// Preferences, else the system's own if it is one of ours.
pub fn init() {
    let chosen = std::env::var("SKRINCHIK_LANG").ok().filter(|s| !s.trim().is_empty()).or_else(|| crate::models::read_setting(KEY));
    set(match chosen {
        Some(code) => Lang::from_code(&code),
        None => system(),
    });
}

/// The language the user's system speaks, as far as it is one of ours.
fn system() -> Lang {
    #[cfg(windows)]
    {
        // the primary language of the interface language: 0x19 Russian, 0x3f Kazakh
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        match unsafe { GetUserDefaultUILanguage() } & 0x3ff {
            0x19 => Lang::Ru,
            0x3f => Lang::Kk,
            _ => Lang::En,
        }
    }
    #[cfg(target_os = "macos")]
    {
        // the preferred languages, most wanted first: ( "ru-KZ", "en-KZ" )
        let out = std::process::Command::new("defaults").args(["read", "-g", "AppleLanguages"]).output().ok();
        let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        let first: String = text.chars().skip_while(|c| !c.is_ascii_alphabetic()).take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
        Lang::from_code(&first)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        from_env(|k| std::env::var(k).ok())
    }
}

/// The language of the messages as the environment names it: `LC_ALL` wins over
/// `LC_MESSAGES`, and that over `LANG`.
#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
fn from_env(var: impl Fn(&str) -> Option<String>) -> Lang {
    ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().filter_map(var).find(|v| !v.trim().is_empty()).map_or(Lang::En, |v| Lang::from_code(&v))
}

fn texts() -> &'static HashMap<&'static str, [&'static str; 2]> {
    static MAP: OnceLock<HashMap<&'static str, [&'static str; 2]>> = OnceLock::new();
    MAP.get_or_init(|| crate::i18n_text::TEXTS.iter().map(|[en, ru, kk]| (*en, [*ru, *kk])).collect())
}

/// `text` in `lang`.
pub fn tr_in(lang: Lang, text: &str) -> &str {
    match lang {
        Lang::En => text,
        Lang::Ru => texts().get(text).map_or(text, |t| t[0]),
        Lang::Kk => texts().get(text).map_or(text, |t| t[1]),
    }
}

/// `text` in the interface language, with the keys named as the system names them.
pub fn tr(text: &str) -> &str {
    #[cfg(target_os = "macos")]
    if let Some(of_mac) = mac_texts().get(text) {
        return &of_mac[lang() as usize];
    }
    tr_in(lang(), text)
}

/// The texts that name keys, in each language as they are shown on macOS.
#[cfg(target_os = "macos")]
fn mac_texts() -> &'static HashMap<&'static str, [String; 3]> {
    static MAP: OnceLock<HashMap<&'static str, [String; 3]>> = OnceLock::new();
    MAP.get_or_init(|| crate::i18n_text::TEXTS.iter().filter(|t| mac_keys(t[0]) != t[0]).map(|t| (t[0], t.map(mac_keys))).collect())
}

/// Keys that are not part of a translated text, such as those beside a row of a menu.
pub fn keys(names: &str) -> std::borrow::Cow<'_, str> {
    if cfg!(target_os = "macos") { mac_keys(names).into() } else { names.into() }
}

/// The keys named in `text` as a Mac has them: ⇧⌘Z for Ctrl+Shift+Z. The history is on Y
/// there, as in web browsers: Cmd+H hides the program, in every program.
fn mac_keys(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("Ctrl+") {
        out.push_str(&rest[..i]);
        rest = &rest[i + "Ctrl+".len()..];
        if let Some(after) = rest.strip_prefix("Shift+") {
            out.push('⇧');
            rest = after;
        }
        out.push('⌘');
        let mut next = rest.chars();
        let (key, after) = (next.next(), next.next());
        if after.is_some_and(char::is_alphabetic) {
            // a word, such as the wheel of the mouse, not a key
            out.push('+');
        } else if key == Some('H') {
            out.push('Y');
            rest = &rest[1..];
        } else if let Some(key) = key {
            // the key itself may be a plus
            out.push(key);
            rest = &rest[key.len_utf8()..];
        }
    }
    out.push_str(rest);
    out.replace("Shift / Alt", "Shift / Option")
}

/// `text` with its `{}` places filled in order with `args`.
pub fn fill(text: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut it = args.iter();
    let mut rest = text;
    while let Some(i) = rest.find("{}") {
        out.push_str(&rest[..i]);
        if let Some(a) = it.next() {
            out.push_str(&a.to_string());
        }
        rest = &rest[i + 2..];
    }
    out.push_str(rest);
    out
}

/// Like [`tr`] for a text with `{}` places, filled in order with `args`.
pub fn trf(text: &str, args: &[&dyn std::fmt::Display]) -> String {
    fill(tr(text), args)
}

/// A key that puts Russian and Kazakh words in the order of their alphabets, where Ә follows
/// А and Ё follows Е, which the order of the letters' codes does not give.
pub fn sort_key(text: &str) -> Vec<u32> {
    const ALPHABET: &str = "аәбвгғдеёжзийкқлмнңоөпрстуұүфхһцчшщъыіьэюя";
    text.chars().flat_map(char::to_lowercase).map(|c| ALPHABET.chars().position(|a| a == c).map_or(c as u32, |i| 0x1_0000 + i as u32)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn words_are_sorted_by_the_alphabet() {
        let mut words = vec!["Яванский", "Ёж", "Елена", "Әзербайжан тілі", "Баск тілі", "Албан тілі", "Жапон тілі", "Қазақ тілі", "Корей тілі", "Латын тілі", "English"];
        words.sort_by_key(|w| sort_key(w));
        assert_eq!(words, ["English", "Албан тілі", "Әзербайжан тілі", "Баск тілі", "Елена", "Ёж", "Жапон тілі", "Корей тілі", "Қазақ тілі", "Латын тілі", "Яванский"]);
    }

    #[test]
    fn translates_and_fills() {
        assert_eq!(tr_in(Lang::En, "Preferences"), "Preferences");
        assert_eq!(tr_in(Lang::Ru, "Preferences"), "Настройки");
        assert_eq!(tr_in(Lang::Kk, "Preferences"), "Баптаулар");
        assert_eq!(tr_in(Lang::Ru, "No such text anywhere"), "No such text anywhere");
        assert_eq!(fill("Saved to {}", &[&"/tmp/a.png"]), "Saved to /tmp/a.png");
        assert_eq!(fill(tr_in(Lang::Ru, "Saved to {}"), &[&"/tmp/a.png"]), "Сохранено в /tmp/a.png");
        assert_eq!(fill("{} of {}", &[&1]), "1 of ", "a place with nothing to fill it is left empty");
    }

    #[test]
    fn keys_as_a_mac_names_them() {
        assert_eq!(mac_keys("Redo (Ctrl+Shift+Z)"), "Redo (⇧⌘Z)");
        assert_eq!(mac_keys("Ctrl++ / Ctrl+− / Ctrl+0"), "⌘+ / ⌘− / ⌘0");
        assert_eq!(mac_keys("Ctrl+] / Ctrl+["), "⌘] / ⌘[");
        assert_eq!(mac_keys("Preferences: Ctrl+,"), "Preferences: ⌘,");
        assert_eq!(mac_keys("Шкала: крупнее (Ctrl+колесо)"), "Шкала: крупнее (⌘+колесо)");
        assert_eq!(mac_keys("История (Ctrl+H)"), "История (⌘Y)");
        assert_eq!(mac_keys("удерживать Shift / Alt"), "удерживать Shift / Option");
        assert_eq!(mac_keys("Delete"), "Delete");
        if cfg!(target_os = "macos") {
            assert_eq!(keys("Ctrl+O"), "⌘O");
        } else {
            assert_eq!(keys("Ctrl+O"), "Ctrl+O");
        }
        for text in crate::i18n_text::TEXTS.iter().flatten() {
            assert!(!mac_keys(text).contains("Ctrl"), "{text}");
        }
    }

    #[test]
    fn language_codes() {
        assert_eq!(Lang::from_code("ru"), Lang::Ru);
        assert_eq!(Lang::from_code("ru_KZ.UTF-8"), Lang::Ru);
        assert_eq!(Lang::from_code("kk-KZ"), Lang::Kk);
        assert_eq!(Lang::from_code("kk_KZ.UTF-8@cyrillic"), Lang::Kk);
        assert_eq!(Lang::from_code("en_US.UTF-8"), Lang::En);
        assert_eq!(Lang::from_code("C"), Lang::En);
        assert_eq!(Lang::from_code("rue"), Lang::En, "only a whole language code counts");
        for l in ALL {
            assert_eq!(Lang::from_code(l.code()), l);
        }
    }

    #[test]
    fn system_language_from_the_environment() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        assert_eq!(from_env(env(&[("LANG", "ru_RU.UTF-8")])), Lang::Ru);
        assert_eq!(from_env(env(&[("LANG", "en_US.UTF-8"), ("LC_MESSAGES", "kk_KZ.UTF-8")])), Lang::Kk);
        assert_eq!(from_env(env(&[("LANG", "ru_RU.UTF-8"), ("LC_ALL", "C")])), Lang::En);
        assert_eq!(from_env(env(&[("LANG", "ru_RU.UTF-8"), ("LC_ALL", "")])), Lang::Ru, "an empty variable says nothing");
        assert_eq!(from_env(env(&[])), Lang::En);
    }

    /// The program's own source files, without their tests and comments.
    fn sources() -> Vec<(String, String)> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if !name.ends_with(".rs") || name == "i18n_text.rs" {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let code = text.split("#[cfg(test)]\nmod tests").next().unwrap();
            let code = code.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
            out.push((name, code));
        }
        out
    }

    /// The Rust string literal that starts at `s` (just past its opening quote), unescaped.
    fn literal(s: &str) -> String {
        let mut out = String::new();
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(other) => out.push(other),
                    None => break,
                },
                c => out.push(c),
            }
        }
        out
    }

    /// Every text handed to `tr` or `trf` as a literal, with the file it is in.
    fn used() -> Vec<(String, String)> {
        let mut out = Vec::new();
        for (name, code) in sources() {
            for call in ["tr(\"", "trf(\""] {
                let mut rest = code.as_str();
                while let Some(i) = rest.find(call) {
                    let before = rest[..i].chars().next_back();
                    rest = &rest[i + call.len()..];
                    if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    out.push((name.clone(), literal(rest)));
                }
            }
        }
        out
    }

    #[test]
    fn every_text_is_translated_once() {
        let mut seen = HashSet::new();
        for [en, ru, kk] in crate::i18n_text::TEXTS {
            assert!(seen.insert(*en), "translated twice: {en}");
            assert!(!ru.trim().is_empty() && !kk.trim().is_empty(), "an empty translation of: {en}");
        }
        let used = used();
        assert!(used.len() > 200, "the scan of the sources found only {} texts", used.len());
        for (file, text) in &used {
            assert!(seen.contains(text.as_str()), "{file}: no translation of: {text}");
        }
    }

    #[test]
    fn no_translation_is_left_over() {
        // a text may also reach `tr` through a name (a tool's, a language's), so a key counts
        // as used when it is written anywhere in the sources
        let sources = sources();
        for [en, _, _] in crate::i18n_text::TEXTS {
            let quoted = format!("{en:?}");
            assert!(sources.iter().any(|(_, code)| code.contains(&quoted) || code.contains(*en)), "a translation of a text the program no longer has: {en}");
        }
    }

    #[test]
    fn translations_keep_the_places_and_the_line_breaks() {
        for [en, ru, kk] in crate::i18n_text::TEXTS {
            for t in [ru, kk] {
                assert_eq!(en.matches("{}").count(), t.matches("{}").count(), "the {{}} places differ: {en} / {t}");
                assert_eq!(en.matches('\n').count(), t.matches('\n').count(), "the line breaks differ: {en} / {t}");
                assert_eq!(en.matches('\t').count(), t.matches('\t').count(), "the tabs differ: {en} / {t}");
                assert_eq!(en.ends_with('…'), t.ends_with('…'), "the ellipsis differs: {en} / {t}");
            }
        }
    }

    #[test]
    fn translations_can_be_drawn_with_the_app_fonts() {
        use ab_glyph::Font;
        let fonts = [("regular", crate::render::font_regular_bytes()), ("semibold", crate::render::font_semibold_bytes()), ("bold", crate::render::font_bold_bytes())];
        for (name, bytes) in fonts {
            let font = ab_glyph::FontRef::try_from_slice(bytes).unwrap();
            let missing = |text: &str| text.chars().filter(|c| !c.is_whitespace() && font.glyph_id(*c).0 == 0).collect::<String>();
            for l in ALL {
                assert_eq!(missing(l.name()), "", "{name}: letters of {} are missing", l.name());
            }
            for [en, ru, kk] in crate::i18n_text::TEXTS {
                for t in [ru, kk] {
                    assert_eq!(missing(t), "", "{name}: letters are missing in the translation of: {en}");
                }
            }
        }
    }

    #[test]
    fn kazakh_is_written_in_its_own_letters() {
        // a Kazakh text of some length with none of the letters Russian lacks is most
        // likely a Russian one put in the wrong column
        let own = "әғқңөұүһіӘҒҚҢӨҰҮҺІ";
        let mut plain = 0;
        let mut long = 0;
        for [_, _, kk] in crate::i18n_text::TEXTS {
            if kk.chars().filter(|c| c.is_alphabetic()).count() >= 30 {
                long += 1;
                if !kk.chars().any(|c| own.contains(c)) {
                    plain += 1;
                }
            }
        }
        assert!(long > 20 && plain == 0, "{plain} of {long} long Kazakh texts have no Kazakh letter");
    }
}
