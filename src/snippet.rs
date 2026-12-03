//! Code snippets: a small highlighter and a renderer that turns code into a picture.

use crate::render::{FontChoice, draw_text, from_pixmap, measure_text, rounded_rect_path};
use egui::Color32;
use image::RgbaImage;
use tiny_skia as sk;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tok {
    Plain,
    Comment,
    Keyword,
    Type,
    Str,
    Num,
    Pre,
}

pub struct Lang {
    pub name: &'static str,
    keywords: &'static [&'static str],
    types: &'static [&'static str],
    line_comment: &'static [&'static str],
    block_comment: bool,
    hash_pre: bool,
}

pub const LANGS: &[Lang] = &[
    Lang {
        name: "C",
        keywords: &["if", "else", "for", "while", "do", "return", "switch", "case", "break", "continue", "struct", "typedef", "static", "const", "sizeof", "enum", "union", "goto", "default", "extern", "NULL"],
        types: &["int", "void", "char", "float", "double", "long", "short", "unsigned", "signed", "size_t", "pthread_t", "bool", "uint8_t", "uint32_t", "int32_t", "FILE"],
        line_comment: &["//"],
        block_comment: true,
        hash_pre: true,
    },
    Lang {
        name: "C++",
        keywords: &["if", "else", "for", "while", "do", "return", "switch", "case", "break", "continue", "struct", "class", "public", "private", "protected", "template", "typename", "namespace", "using", "new", "delete", "const", "static", "virtual", "override", "auto", "nullptr", "this", "true", "false"],
        types: &["int", "void", "char", "float", "double", "long", "bool", "size_t", "std", "string", "vector"],
        line_comment: &["//"],
        block_comment: true,
        hash_pre: true,
    },
    Lang {
        name: "Rust",
        keywords: &["fn", "let", "mut", "if", "else", "for", "while", "loop", "match", "return", "struct", "enum", "impl", "trait", "pub", "use", "mod", "crate", "self", "Self", "where", "as", "in", "move", "async", "await", "const", "static", "true", "false", "unsafe", "dyn", "ref"],
        types: &["i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "usize", "isize", "f32", "f64", "bool", "str", "String", "Vec", "Option", "Result", "Box", "Some", "None", "Ok", "Err"],
        line_comment: &["//"],
        block_comment: true,
        hash_pre: false,
    },
    Lang {
        name: "Python",
        keywords: &["def", "class", "if", "elif", "else", "for", "while", "return", "import", "from", "as", "with", "try", "except", "finally", "raise", "lambda", "yield", "pass", "break", "continue", "in", "is", "not", "and", "or", "None", "True", "False", "async", "await", "self"],
        types: &["int", "str", "float", "list", "dict", "set", "tuple", "bool", "print", "len", "range"],
        line_comment: &["#"],
        block_comment: false,
        hash_pre: false,
    },
    Lang {
        name: "JavaScript",
        keywords: &["function", "const", "let", "var", "if", "else", "for", "while", "return", "class", "new", "this", "import", "export", "from", "default", "async", "await", "try", "catch", "throw", "null", "undefined", "true", "false", "of", "in", "typeof"],
        types: &["console", "Promise", "Array", "Object", "String", "Number", "Map", "Set", "JSON"],
        line_comment: &["//"],
        block_comment: true,
        hash_pre: false,
    },
    Lang {
        name: "TypeScript",
        keywords: &["function", "const", "let", "var", "if", "else", "for", "while", "return", "class", "new", "this", "import", "export", "from", "default", "async", "await", "interface", "type", "extends", "implements", "null", "undefined", "true", "false", "readonly", "public", "private"],
        types: &["string", "number", "boolean", "void", "any", "unknown", "never", "Promise", "Array", "Record"],
        line_comment: &["//"],
        block_comment: true,
        hash_pre: false,
    },
    Lang {
        name: "Go",
        keywords: &["func", "package", "import", "var", "const", "if", "else", "for", "range", "return", "struct", "interface", "type", "map", "chan", "go", "defer", "select", "switch", "case", "nil", "true", "false"],
        types: &["int", "int64", "string", "bool", "error", "byte", "rune", "float64", "fmt"],
        line_comment: &["//"],
        block_comment: true,
        hash_pre: false,
    },
    Lang {
        name: "Java",
        keywords: &["public", "private", "protected", "class", "interface", "static", "final", "void", "new", "return", "if", "else", "for", "while", "import", "package", "extends", "implements", "this", "null", "true", "false", "try", "catch", "throw", "throws"],
        types: &["int", "long", "double", "float", "boolean", "char", "String", "List", "Map", "System"],
        line_comment: &["//"],
        block_comment: true,
        hash_pre: false,
    },
    Lang {
        name: "Shell",
        keywords: &["if", "then", "else", "fi", "for", "do", "done", "while", "case", "esac", "function", "return", "export", "local", "in", "echo", "cd", "exit"],
        types: &[],
        line_comment: &["#"],
        block_comment: false,
        hash_pre: false,
    },
    Lang {
        name: "JSON",
        keywords: &["true", "false", "null"],
        types: &[],
        line_comment: &[],
        block_comment: false,
        hash_pre: false,
    },
    Lang { name: "Plain Text", keywords: &[], types: &[], line_comment: &[], block_comment: false, hash_pre: false },
];

#[derive(Clone, Copy)]
pub struct Theme {
    pub name: &'static str,
    pub bg: Color32,
    pub header: Color32,
    pub title: Color32,
    pub fg: Color32,
    pub line_no: Color32,
    pub comment: Color32,
    pub keyword: Color32,
    pub ty: Color32,
    pub string: Color32,
    pub number: Color32,
    pub pre: Color32,
}

const fn c(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub const THEMES: &[Theme] = &[
    Theme { name: "Classic Dark", bg: c(0x0f, 0x0f, 0x10), header: c(0x1e, 0x1e, 0x20), title: c(0xf0, 0xf0, 0xf0), fg: c(0xdc, 0xdc, 0xdc), line_no: c(0x80, 0x80, 0x80), comment: c(0x5b, 0x9b, 0xf8), keyword: c(0xf5, 0xf5, 0x6c), ty: c(0x6c, 0xf0, 0x6c), string: c(0xf0, 0x5c, 0xf0), number: c(0xf0, 0x5c, 0xf0), pre: c(0xf0, 0x5c, 0xf0) },
    Theme { name: "Midnight", bg: c(0x1e, 0x1e, 0x2e), header: c(0x18, 0x18, 0x25), title: c(0xcd, 0xd6, 0xf4), fg: c(0xcd, 0xd6, 0xf4), line_no: c(0x6c, 0x70, 0x86), comment: c(0x7f, 0x84, 0x9c), keyword: c(0xcb, 0xa6, 0xf7), ty: c(0xf9, 0xe2, 0xaf), string: c(0xa6, 0xe3, 0xa1), number: c(0xfa, 0xb3, 0x87), pre: c(0xf3, 0x8b, 0xa8) },
    Theme { name: "Solarized Dark", bg: c(0x00, 0x2b, 0x36), header: c(0x07, 0x36, 0x42), title: c(0x93, 0xa1, 0xa1), fg: c(0x93, 0xa1, 0xa1), line_no: c(0x58, 0x6e, 0x75), comment: c(0x58, 0x6e, 0x75), keyword: c(0x85, 0x99, 0x00), ty: c(0xb5, 0x89, 0x00), string: c(0x2a, 0xa1, 0x98), number: c(0xd3, 0x36, 0x82), pre: c(0xcb, 0x4b, 0x16) },
    Theme { name: "Solarized Light", bg: c(0xfd, 0xf6, 0xe3), header: c(0xee, 0xe8, 0xd5), title: c(0x58, 0x6e, 0x75), fg: c(0x58, 0x6e, 0x75), line_no: c(0x93, 0xa1, 0xa1), comment: c(0x93, 0xa1, 0xa1), keyword: c(0x85, 0x99, 0x00), ty: c(0xb5, 0x89, 0x00), string: c(0x2a, 0xa1, 0x98), number: c(0xd3, 0x36, 0x82), pre: c(0xcb, 0x4b, 0x16) },
    Theme { name: "Paper Light", bg: c(0xff, 0xff, 0xff), header: c(0xf2, 0xf2, 0xf4), title: c(0x24, 0x24, 0x28), fg: c(0x24, 0x29, 0x2e), line_no: c(0xa0, 0xa0, 0xa8), comment: c(0x6a, 0x73, 0x7d), keyword: c(0xd7, 0x3a, 0x49), ty: c(0x6f, 0x42, 0xc1), string: c(0x03, 0x2f, 0x62), number: c(0x00, 0x5c, 0xc5), pre: c(0xe3, 0x62, 0x09) },
];

impl Theme {
    pub fn color(&self, t: Tok) -> Color32 {
        match t {
            Tok::Plain => self.fg,
            Tok::Comment => self.comment,
            Tok::Keyword => self.keyword,
            Tok::Type => self.ty,
            Tok::Str => self.string,
            Tok::Num => self.number,
            Tok::Pre => self.pre,
        }
    }
}

/// Split the code into lines of (text, kind) runs.
pub fn highlight(code: &str, lang: &Lang) -> Vec<Vec<(String, Tok)>> {
    let mut out = Vec::new();
    let mut in_block = false;
    for line in code.split('\n') {
        let mut runs: Vec<(String, Tok)> = Vec::new();
        let push = |runs: &mut Vec<(String, Tok)>, s: &str, t: Tok| {
            if s.is_empty() {
                return;
            }
            if let Some(last) = runs.last_mut() {
                if last.1 == t {
                    last.0.push_str(s);
                    return;
                }
            }
            runs.push((s.to_string(), t));
        };
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        if lang.hash_pre && line.trim_start().starts_with('#') && !in_block {
            push(&mut runs, line, Tok::Pre);
            out.push(runs);
            continue;
        }
        while i < chars.len() {
            let rest: String = chars[i..].iter().collect();
            if in_block {
                if let Some(end) = rest.find("*/") {
                    let n = rest[..end + 2].chars().count();
                    push(&mut runs, &rest[..end + 2], Tok::Comment);
                    i += n;
                    in_block = false;
                } else {
                    push(&mut runs, &rest, Tok::Comment);
                    i = chars.len();
                }
                continue;
            }
            if lang.block_comment && rest.starts_with("/*") {
                in_block = true;
                push(&mut runs, "/*", Tok::Comment);
                i += 2;
                continue;
            }
            if lang.line_comment.iter().any(|lc| rest.starts_with(lc)) {
                push(&mut runs, &rest, Tok::Comment);
                break;
            }
            let ch = chars[i];
            if ch == '"' || ch == '\'' || ch == '`' {
                let mut j = i + 1;
                while j < chars.len() && chars[j] != ch {
                    if chars[j] == '\\' {
                        j += 1;
                    }
                    j += 1;
                }
                let j = (j + 1).min(chars.len());
                let s: String = chars[i..j].iter().collect();
                push(&mut runs, &s, Tok::Str);
                i = j;
                continue;
            }
            if ch.is_ascii_digit() {
                let mut j = i;
                while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '.' || chars[j] == '_') {
                    j += 1;
                }
                let s: String = chars[i..j].iter().collect();
                push(&mut runs, &s, Tok::Num);
                i = j;
                continue;
            }
            if ch.is_alphabetic() || ch == '_' {
                let mut j = i;
                while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
                    j += 1;
                }
                let w: String = chars[i..j].iter().collect();
                let t = if lang.keywords.contains(&w.as_str()) {
                    Tok::Keyword
                } else if lang.types.contains(&w.as_str()) {
                    Tok::Type
                } else {
                    Tok::Plain
                };
                push(&mut runs, &w, t);
                i = j;
                continue;
            }
            let mut buf = [0u8; 4];
            push(&mut runs, ch.encode_utf8(&mut buf), Tok::Plain);
            i += 1;
        }
        out.push(runs);
    }
    out
}

pub struct SnippetOptions<'a> {
    pub code: &'a str,
    pub title: &'a str,
    pub lang: usize,
    pub theme: usize,
    pub frame: bool,
    pub line_numbers: bool,
}

/// Render the snippet at 2x with a transparent margin and rounded corners.
pub fn render_snippet(o: &SnippetOptions) -> RgbaImage {
    let scale = 2.0f32;
    let th = THEMES[o.theme.min(THEMES.len() - 1)];
    let lang = &LANGS[o.lang.min(LANGS.len() - 1)];
    let code = o.code.replace('\t', "    ");
    let lines = highlight(&code, lang);
    let fs = 14.0 * scale;
    let line_h = fs * 1.35;
    let (cw, _) = measure_text("M", fs, FontChoice::Mono);
    let max_cols = code.split('\n').map(|l| l.chars().count()).max().unwrap_or(1).max(20);
    let gutter = if o.line_numbers { cw * (lines.len().to_string().len() as f32 + 2.0) } else { 0.0 };
    let margin = 24.0 * scale;
    let inner_pad = 16.0 * scale;
    let header_h = if o.frame { 44.0 * scale } else { 0.0 };
    let body_w = gutter + cw * max_cols as f32 + inner_pad * 2.0;
    let body_h = line_h * lines.len() as f32 + inner_pad * 2.0;
    let card_w = body_w.max(260.0 * scale);
    let card_h = body_h + header_h;
    let w = (card_w + margin * 2.0).ceil() as u32;
    let h = (card_h + margin * 2.0).ceil() as u32;
    let mut pm = sk::Pixmap::new(w, h).unwrap();
    let paint = |c: Color32| {
        let mut p = sk::Paint::default();
        let [r, g, b, a] = c.to_srgba_unmultiplied();
        p.set_color_rgba8(r, g, b, a);
        p.anti_alias = true;
        p
    };
    let t = sk::Transform::identity();
    if let Some(path) = rounded_rect_path(margin, margin, card_w, card_h, 12.0 * scale) {
        pm.fill_path(&path, &paint(th.bg), sk::FillRule::Winding, t, None);
    }
    if o.frame {
        if let Some(path) = rounded_rect_path(margin, margin, card_w, header_h + 12.0 * scale, 12.0 * scale) {
            pm.fill_path(&path, &paint(th.header), sk::FillRule::Winding, t, None);
        }
        pm.fill_rect(sk::Rect::from_xywh(margin, margin + header_h, card_w, 12.0 * scale).unwrap(), &paint(th.bg), t, None);
        // three small window dots
        for (i, col) in [c(0xff, 0x5f, 0x57), c(0xfe, 0xbc, 0x2e), c(0x28, 0xc8, 0x40)].iter().enumerate() {
            if let Some(p) = sk::PathBuilder::from_circle(margin + 20.0 * scale + i as f32 * 18.0 * scale, margin + header_h / 2.0, 6.0 * scale) {
                pm.fill_path(&p, &paint(*col), sk::FillRule::Winding, t, None);
            }
        }
        let ts = 14.0 * scale;
        let (tw, tht) = measure_text(o.title, ts, FontChoice::SansBold);
        draw_text(&mut pm, o.title, margin + (card_w - tw) / 2.0, margin + (header_h - tht) / 2.0, ts, FontChoice::SansBold, th.title);
    }
    let y0 = margin + header_h + inner_pad;
    let x0 = margin + inner_pad;
    for (li, runs) in lines.iter().enumerate() {
        let y = y0 + li as f32 * line_h;
        if o.line_numbers {
            let n = (li + 1).to_string();
            let (nw, _) = measure_text(&n, fs, FontChoice::Mono);
            draw_text(&mut pm, &n, x0 + gutter - cw * 1.5 - nw, y, fs, FontChoice::Mono, th.line_no);
        }
        let mut x = x0 + gutter;
        for (txt, tok) in runs {
            draw_text(&mut pm, txt, x, y, fs, FontChoice::Mono, th.color(*tok));
            x += cw * txt.chars().count() as f32;
        }
    }
    from_pixmap(pm)
}

pub const SAMPLE_CODE: &str = "// skrinchik\n#include <stdio.h>\n\nstatic int square(int x) {\n    return x * x;\n}\n\nint main(void) {\n    for (int i = 1; i <= 5; i++) {\n        printf(\"%d squared is %d\\n\", i, square(i));\n    }\n    return 0;\n}";
