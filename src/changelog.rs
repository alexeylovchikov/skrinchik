//! Menu → Changelog: the list of changes by version, from `CHANGELOG.md` built into the program.
//!
//! The file is kept up to date by the `changelog` skill (`.claude/skills/changelog/SKILL.md`),
//! which `make release-all` runs. Only the small Markdown subset it writes is understood:
//! `#`, `##`, `###` headings, `- ` items, `**bold**`, `` `code` `` and blank lines.

use crate::i18n::{tr, trf};
use crate::widgets::*;
use egui::{Color32, CornerRadius, FontId, RichText, Stroke, TextFormat, Ui, text::LayoutJob};

pub const TEXT_EN: &str = include_str!("../CHANGELOG.md");

#[derive(Debug, PartialEq)]
pub enum Line<'a> {
    /// `## 0.3.2 — 2026-11-16`: the version and the date (may be empty).
    Version(&'a str, &'a str),
    /// `### New`
    Group(&'a str),
    Item(&'a str),
    Text(&'a str),
    Blank,
}

pub fn parse(text: &str) -> Vec<Line<'_>> {
    let mut out = vec![];
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with("<!--") || (t.starts_with("# ") && !t.starts_with("## ")) {
            continue;
        }
        let line = if let Some(h) = t.strip_prefix("### ") {
            Line::Group(h.trim())
        } else if let Some(h) = t.strip_prefix("## ") {
            let (v, d) = h.split_once('—').or_else(|| h.split_once(" - ")).unwrap_or((h, ""));
            Line::Version(v.trim(), d.trim())
        } else if let Some(i) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
            Line::Item(i.trim())
        } else if t.is_empty() {
            Line::Blank
        } else {
            Line::Text(t)
        };
        // several blank lines in a row count as one
        if !(line == Line::Blank && matches!(out.last(), None | Some(Line::Blank))) {
            out.push(line);
        }
    }
    out
}

/// The versions the changelog describes, newest first.
#[cfg(test)]
pub fn versions(text: &str) -> Vec<&str> {
    parse(text).into_iter().filter_map(|l| if let Line::Version(v, _) = l { Some(v) } else { None }).collect()
}

/// `**bold**` and `` `code` `` inside a line.
fn inline(text: &str, size: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    let (mut strong, mut code) = (false, false);
    let mut rest = text;
    while !rest.is_empty() {
        let next = if code { rest.find('`') } else { [rest.find("**"), rest.find('`')].into_iter().flatten().min() };
        let (part, marker) = match next {
            Some(i) => (&rest[..i], Some(&rest[i..])),
            None => (rest, None),
        };
        if !part.is_empty() {
            let fmt = if code {
                TextFormat { font_id: FontId::monospace(size - 1.0), color: TEXT, background: CARD, ..Default::default() }
            } else if strong {
                TextFormat { font_id: semibold(size), color: TEXT, ..Default::default() }
            } else {
                TextFormat { font_id: regular(size), color: Color32::from_gray(0xd4), ..Default::default() }
            };
            job.append(part, 0.0, fmt);
        }
        match marker {
            Some(m) if m.starts_with('`') => {
                code = !code;
                rest = &m[1..];
            }
            Some(m) => {
                strong = !strong;
                rest = &m[2..];
            }
            None => rest = "",
        }
    }
    job
}

/// The whole changelog, in a list that scrolls.
pub fn body(ui: &mut Ui, max_height: f32) {
    egui::ScrollArea::vertical().max_height(max_height).auto_shrink([false, true]).show(ui, |ui| {
        // keep the text clear of the scroll bar
        ui.set_max_width(ui.available_width() - 14.0);
        lines(ui, parse(TEXT_EN));
    });
}

/// The description of a release (menu → Check for Updates): the same Markdown subset. A table
/// row, which the subset does not know, is left out.
pub fn notes(ui: &mut Ui, text: &str, max_height: f32) {
    egui::ScrollArea::vertical().max_height(max_height).auto_shrink([false, true]).show(ui, |ui| {
        ui.set_max_width(ui.available_width() - 14.0);
        lines(ui, parse(text).into_iter().filter(|l| !matches!(l, Line::Text(t) if t.starts_with('|'))).collect());
    });
}

fn lines(ui: &mut Ui, lines: Vec<Line<'_>>) {
    let current = env!("CARGO_PKG_VERSION");
    ui.spacing_mut().item_spacing.y = 5.0;
    let mut first = true;
    for line in lines {
        match line {
            Line::Version(v, date) => {
                if !first {
                    ui.add_space(10.0);
                    let (left, right, y) = (ui.max_rect().left(), ui.max_rect().right(), ui.cursor().top());
                    ui.painter().hline(left..=right, y, Stroke::new(1.0, SEP));
                    ui.add_space(10.0);
                }
                first = false;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    ui.label(RichText::new(trf("Version {}", &[&v])).font(bold(17.0)).color(TEXT));
                    if !date.is_empty() {
                        ui.label(RichText::new(date).font(regular(13.0)).color(DIM));
                    }
                    if v == current {
                        egui::Frame::new().fill(ACCENT).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(7, 1)).show(ui, |ui| {
                            ui.label(RichText::new(tr("current")).font(semibold(11.5)).color(Color32::WHITE));
                        });
                    }
                });
            }
            Line::Group(g) => {
                ui.add_space(4.0);
                ui.label(RichText::new(tr(g)).font(semibold(13.5)).color(DIM));
            }
            Line::Item(t) => {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 7.0;
                    ui.add_space(4.0);
                    ui.label(RichText::new("•").font(regular(14.0)).color(DIM));
                    ui.add(egui::Label::new(inline(t, 14.0)).wrap());
                });
            }
            Line::Text(t) => {
                ui.add(egui::Label::new(inline(t, 14.0)).wrap());
            }
            Line::Blank => ui.add_space(2.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_version_is_described() {
        // make release-all raises the version and writes its section in one commit; a build
        // without the section would show a list that ends before it
        let v = versions(TEXT_EN);
        assert_eq!(v.first().copied(), Some(env!("CARGO_PKG_VERSION")), "CHANGELOG.md has no section for the current version first");
    }

    #[test]
    fn parses_the_subset() {
        let lines = parse("# Changelog\n\n<!-- last-commit: abc -->\n\n## 1.2.0 — 2026-01-02\n\n### New\n- one **two**\n\n\n- three\n");
        assert_eq!(lines, vec![Line::Version("1.2.0", "2026-01-02"), Line::Blank, Line::Group("New"), Line::Item("one **two**"), Line::Blank, Line::Item("three")]);
        // every line of the real file is one the window knows how to show
        assert!(parse(TEXT_EN).iter().all(|l| !matches!(l, Line::Text(t) if t.starts_with('#') || t.starts_with('|'))));
    }

    #[test]
    fn inline_markup() {
        let job = inline("a **b** `c` d", 13.0);
        let parts: Vec<&str> = job.sections.iter().map(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0]).collect();
        assert_eq!(parts, vec!["a ", "b", " ", "c", " d"]);
    }
}
