use std::path::{Path, PathBuf};

use crate::i18n::Language;

const BYTE_UNITS: [&str; 5] = ["Б", "КБ", "МБ", "ГБ", "ТБ"];
const SPEED_UNITS: [&str; 5] = ["Б/с", "КБ/с", "МБ/с", "ГБ/с", "ТБ/с"];
const BYTE_UNITS_EN: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
const SPEED_UNITS_EN: [&str; 5] = ["B/s", "KB/s", "MB/s", "GB/s", "TB/s"];

fn format_with_units(
    mut value: f64,
    units: &[&'static str; 5],
    decimal_sep: char,
) -> (String, &'static str) {
    let mut idx = 0;
    while value >= 1024.0 && idx < units.len() - 1 {
        value /= 1024.0;
        idx += 1;
    }
    loop {
        let text = if idx == 0 {
            format!("{}", value.round() as u64)
        } else if value < 99.95 {
            format!("{value:.1}").replace('.', &decimal_sep.to_string())
        } else {
            format!("{value:.0}")
        };
        let rounded: f64 = text.replace(',', ".").parse().unwrap_or(value);
        if rounded >= 1024.0 && idx < units.len() - 1 {
            idx += 1;
            value = rounded / 1024.0;
            continue;
        }
        return (text, units[idx]);
    }
}

pub fn format_bytes(bytes: u64) -> String {
    format_bytes_lang(bytes, Language::Russian)
}

pub fn format_bytes_lang(bytes: u64, lang: Language) -> String {
    let (units, sep) = match lang {
        Language::Russian => (&BYTE_UNITS, ','),
        Language::English => (&BYTE_UNITS_EN, '.'),
    };
    let (number, unit) = format_with_units(bytes as f64, units, sep);
    format!("{number} {unit}")
}

pub fn format_speed_parts(bytes_per_sec: u64) -> (String, &'static str) {
    format_speed_parts_lang(bytes_per_sec, Language::Russian)
}

pub fn format_speed_parts_lang(bytes_per_sec: u64, lang: Language) -> (String, &'static str) {
    let units = match lang {
        Language::Russian => &SPEED_UNITS,
        Language::English => &SPEED_UNITS_EN,
    };
    if bytes_per_sec == 0 {
        return ("0".to_owned(), units[1]);
    }
    let sep = match lang {
        Language::Russian => ',',
        Language::English => '.',
    };
    format_with_units(bytes_per_sec as f64, units, sep)
}

pub fn format_speed(bytes_per_sec: u64) -> String {
    let (number, unit) = format_speed_parts(bytes_per_sec);
    format!("{number} {unit}")
}

pub fn format_speed_lang(bytes_per_sec: u64, lang: Language) -> String {
    let (number, unit) = format_speed_parts_lang(bytes_per_sec, lang);
    format!("{number} {unit}")
}

pub fn format_eta(seconds: u64) -> String {
    format_eta_lang(seconds, Language::Russian)
}

pub fn format_eta_lang(seconds: u64, lang: Language) -> String {
    let (sec, min, hour) = match lang {
        Language::Russian => (" с", " мин", " ч"),
        Language::English => (" s", " min", " h"),
    };
    if seconds < 60 {
        format!("{seconds}{sec}")
    } else if seconds < 3600 {
        format!("{}{min}", seconds / 60)
    } else {
        let hours = seconds / 3600;
        let minutes = (seconds % 3600) / 60;
        if minutes == 0 {
            format!("{hours}{hour}")
        } else {
            format!("{hours}{hour} {minutes}{min}")
        }
    }
}

pub fn format_percent(done: u64, total: u64) -> String {
    if total == 0 {
        return "0%".to_owned();
    }
    if done >= total {
        return "100%".to_owned();
    }
    let percent = ((done as u128 * 100) / total as u128).min(99);
    format!("{percent}%")
}

fn plural(n: usize, one: &'static str, few: &'static str, many: &'static str) -> &'static str {
    let n100 = n % 100;
    let n10 = n % 10;
    if (11..=14).contains(&n100) {
        many
    } else if n10 == 1 {
        one
    } else if (2..=4).contains(&n10) {
        few
    } else {
        many
    }
}

pub fn plural_loads(n: usize) -> &'static str {
    plural(n, "загрузка", "загрузки", "загрузок")
}

pub fn plural_loads_lang(n: usize, lang: Language) -> &'static str {
    match lang {
        Language::Russian => plural_loads(n),
        Language::English => {
            if n == 1 {
                "download"
            } else {
                "downloads"
            }
        }
    }
}

pub fn plural_peers(n: usize) -> &'static str {
    plural(n, "пир", "пира", "пиров")
}

pub fn plural_peers_lang(n: usize, lang: Language) -> &'static str {
    match lang {
        Language::Russian => plural_peers(n),
        Language::English => {
            if n == 1 {
                "peer"
            } else {
                "peers"
            }
        }
    }
}

pub fn plural_files_lang(n: usize, lang: Language) -> &'static str {
    match lang {
        Language::Russian => plural(n, "файл", "файла", "файлов"),
        Language::English => {
            if n == 1 {
                "file"
            } else {
                "files"
            }
        }
    }
}

fn is_reserved_name(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or(name).trim_end();
    let upper = base.to_ascii_uppercase();
    match upper.as_str() {
        "CON" | "PRN" | "AUX" | "NUL" => true,
        _ => {
            let bytes = upper.as_bytes();
            if bytes.len() == 4 {
                let prefix = &upper[..3];
                let digit = bytes[3];
                (prefix == "COM" || prefix == "LPT") && (b'1'..=b'9').contains(&digit)
            } else {
                false
            }
        }
    }
}

pub fn sanitize_folder_name(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    for c in raw.chars() {
        if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
            cleaned.push('_');
        } else {
            cleaned.push(c);
        }
    }

    let trimmed = cleaned.trim_matches(|c| c == ' ' || c == '.');
    let mut name = if trimmed.is_empty() {
        "torrent".to_owned()
    } else {
        trimmed.to_owned()
    };

    if name.chars().count() > 80 {
        name = name
            .chars()
            .take(80)
            .collect::<String>()
            .trim_end_matches([' ', '.'])
            .to_owned();
        if name.is_empty() {
            name = "torrent".to_owned();
        }
    }

    if is_reserved_name(&name) {
        name.insert(0, '_');
    }
    name
}

pub fn unique_folder_path(base: &Path, sanitized: &str) -> PathBuf {
    let first = base.join(sanitized);
    if !first.exists() {
        return first;
    }
    let mut n = 2u64;
    loop {
        let candidate = base.join(format!("{sanitized} ({n})"));
        if !candidate.exists() {
            return candidate;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join("rustload-tests").join(format!(
            "{}-{}-{}",
            tag,
            std::process::id(),
            unique_suffix()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn unique_suffix() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    }

    #[test]
    fn formats_bytes_and_speeds_with_comma() {
        assert_eq!(format_bytes(0), "0 Б");
        assert_eq!(format_bytes(999), "999 Б");
        assert_eq!(format_bytes(1024), "1,0 КБ");
        assert_eq!(format_bytes(1536), "1,5 КБ");
        assert_eq!(format_bytes(690 * 1024 * 1024), "690 МБ");
        assert_eq!(
            format_bytes((2.6 * 1024.0 * 1024.0 * 1024.0) as u64),
            "2,6 ГБ"
        );
        let speed = (24.8 * 1024.0 * 1024.0) as u64;
        assert_eq!(format_speed_parts(speed), ("24,8".to_string(), "МБ/с"));
        assert_eq!(format_speed(speed), "24,8 МБ/с");
        assert_eq!(format_speed(0), "0 КБ/с");
        assert_eq!(format_speed_parts(512), ("512".to_string(), "Б/с"));
    }

    #[test]
    fn formats_eta() {
        assert_eq!(format_eta(0), "0 с");
        assert_eq!(format_eta(16), "16 с");
        assert_eq!(format_eta(60), "1 мин");
        assert_eq!(format_eta(3599), "59 мин");
        assert_eq!(format_eta(3600), "1 ч");
        assert_eq!(format_eta(3660), "1 ч 1 мин");
    }

    #[test]
    fn formats_percent() {
        assert_eq!(format_percent(42, 100), "42%");
        assert_eq!(format_percent(100, 100), "100%");
        assert_eq!(format_percent(120, 100), "100%");
        assert_eq!(format_percent(999, 1000), "99%");
        assert_eq!(format_percent(0, 0), "0%");
    }

    #[test]
    fn pluralizes_loads_and_peers() {
        for (n, expected) in [
            (1, "загрузка"),
            (2, "загрузки"),
            (5, "загрузок"),
            (11, "загрузок"),
            (21, "загрузка"),
            (22, "загрузки"),
            (25, "загрузок"),
        ] {
            assert_eq!(plural_loads(n), expected, "loads {n}");
        }
        for (n, expected) in [
            (0, "пиров"),
            (1, "пир"),
            (2, "пира"),
            (5, "пиров"),
            (11, "пиров"),
            (21, "пир"),
            (22, "пира"),
        ] {
            assert_eq!(plural_peers(n), expected, "peers {n}");
        }
    }

    #[test]
    fn sanitizes_folder_names() {
        assert_eq!(sanitize_folder_name("  CON "), "_CON");
        assert_eq!(sanitize_folder_name("a/b:c*?. "), "a_b_c__");
        assert_eq!(sanitize_folder_name(""), "torrent");
        assert_eq!(sanitize_folder_name(".."), "torrent");
        assert_eq!(sanitize_folder_name("CON.txt"), "_CON.txt");
        assert_eq!(sanitize_folder_name("nul.tar.gz"), "_nul.tar.gz");
        assert_eq!(sanitize_folder_name("com1"), "_com1");

        let long = "ж".repeat(100);
        let cleaned = sanitize_folder_name(&long);
        assert_eq!(cleaned.chars().count(), 80);
        assert!(cleaned.chars().all(|c| c == 'ж'));
    }

    #[test]
    fn picks_unique_folder_paths() {
        let dir = temp_dir("unique");
        assert_eq!(unique_folder_path(&dir, "Имя"), dir.join("Имя"));
        fs::create_dir(dir.join("Имя")).unwrap();
        assert_eq!(unique_folder_path(&dir, "Имя"), dir.join("Имя (2)"));
        fs::create_dir(dir.join("Имя (2)")).unwrap();
        assert_eq!(unique_folder_path(&dir, "Имя"), dir.join("Имя (3)"));
        let _ = fs::remove_dir_all(&dir);
    }
}
