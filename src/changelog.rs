use crate::i18n::Language;

const CHANGELOG_RU: &str = include_str!("../CHANGELOG.md");
const CHANGELOG_EN: &str = include_str!("../CHANGELOG.en.md");

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotesSection {
    pub title: String,
    pub items: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseNotes {
    pub version: String,
    pub date: Option<String>,
    pub sections: Vec<NotesSection>,
}

fn clean_inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '`' => {}
            '*' => {
                if chars.peek() == Some(&'*') {
                    chars.next();
                } else {
                    out.push('*');
                }
            }
            '[' => {
                // Keep link labels, drop the URL part: [label](url).
                let mut label = String::new();
                let mut closed = false;
                for next in chars.by_ref() {
                    if next == ']' {
                        closed = true;
                        break;
                    }
                    label.push(next);
                }
                if closed && chars.peek() == Some(&'(') {
                    chars.next();
                    for next in chars.by_ref() {
                        if next == ')' {
                            break;
                        }
                    }
                    out.push_str(&label);
                } else {
                    out.push('[');
                    out.push_str(&label);
                    if closed {
                        out.push(']');
                    }
                }
            }
            other => out.push(other),
        }
    }
    out.trim().to_owned()
}

pub fn parse_release_notes(markdown: &str, version: &str) -> Option<ReleaseNotes> {
    let mut found = false;
    let mut date = None;
    let mut sections: Vec<NotesSection> = Vec::new();
    let mut current: Option<usize> = None;

    for raw in markdown.lines() {
        let line = raw.trim_end();
        if let Some(rest) = line.strip_prefix("## [") {
            if found {
                break;
            }
            let (ver, tail) = rest.split_once(']').unwrap_or((rest, ""));
            if ver.trim() != version {
                continue;
            }
            found = true;
            date = tail
                .trim()
                .strip_prefix('-')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            continue;
        }
        if !found {
            continue;
        }
        if let Some(title) = line.strip_prefix("### ") {
            sections.push(NotesSection {
                title: clean_inline(title),
                items: Vec::new(),
            });
            current = Some(sections.len() - 1);
            continue;
        }
        if let Some(item) = line.strip_prefix("- ") {
            let text = clean_inline(item);
            if text.is_empty() {
                continue;
            }
            if let Some(idx) = current {
                sections[idx].items.push(text);
            } else {
                sections.push(NotesSection {
                    title: String::new(),
                    items: vec![text],
                });
                current = Some(sections.len() - 1);
            }
        }
    }

    if !found {
        return None;
    }
    sections.retain(|section| !section.items.is_empty() || !section.title.is_empty());
    Some(ReleaseNotes {
        version: version.to_owned(),
        date,
        sections,
    })
}

pub fn release_notes(version: &str, lang: Language) -> Option<ReleaseNotes> {
    let source = match lang {
        Language::Russian => CHANGELOG_RU,
        Language::English => CHANGELOG_EN,
    };
    parse_release_notes(source, version).or_else(|| match lang {
        Language::Russian => None,
        Language::English => parse_release_notes(CHANGELOG_RU, version),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_version_sections_and_cleans_markup() {
        let md = "# История\n\n## [0.2.0] - 2026-12-21\n\n### Добавлено\n\n- Кнопка `Обновить` и **автообновление**\n- Ссылка [на сайт](https://example.com)\n\n### Исправлено\n\n- Ошибка\n\n## [0.1.0] - 2026-12-20\n\n### Добавлено\n\n- Старое\n";
        let notes = parse_release_notes(md, "0.2.0").unwrap();
        assert_eq!(notes.version, "0.2.0");
        assert_eq!(notes.date.as_deref(), Some("2026-12-21"));
        assert_eq!(notes.sections.len(), 2);
        assert_eq!(notes.sections[0].title, "Добавлено");
        assert_eq!(
            notes.sections[0].items[0],
            "Кнопка Обновить и автообновление"
        );
        assert_eq!(notes.sections[0].items[1], "Ссылка на сайт");
        assert!(parse_release_notes(md, "9.9.9").is_none());
    }

    #[test]
    fn current_version_has_notes_in_both_languages() {
        let version = env!("CARGO_PKG_VERSION");
        let ru = release_notes(version, Language::Russian).expect("ru notes");
        let en = release_notes(version, Language::English).expect("en notes");
        assert!(!ru.sections.is_empty());
        assert!(!en.sections.is_empty());
    }
}
