//! Torrent inputs accepted from arguments, IPC, drag-and-drop and the clipboard.

use std::path::PathBuf;

use librqbit::Magnet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TorrentSource {
    File(PathBuf),
    Magnet(String),
}

impl TorrentSource {
    pub fn as_input_string(&self) -> String {
        match self {
            Self::File(path) => path.to_string_lossy().into_owned(),
            Self::Magnet(uri) => uri.clone(),
        }
    }
}

pub fn parse_source(raw: &str) -> Option<TorrentSource> {
    let trimmed = raw.trim();
    let text = trimmed
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(trimmed)
        .trim();
    if text
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("magnet:"))
    {
        let normalized = if text.starts_with("magnet:") {
            text.to_owned()
        } else {
            format!("magnet:{}", &text[7..])
        };
        let magnet = Magnet::parse(&normalized).ok()?;
        magnet.as_id20()?;
        return Some(TorrentSource::Magnet(normalized));
    }
    if text.to_ascii_lowercase().ends_with(".torrent") && !text.contains("://") {
        return Some(TorrentSource::File(PathBuf::from(text)));
    }
    None
}

pub fn parse_magnet_info_hash(uri: &str) -> Option<String> {
    let magnet = Magnet::parse(uri).ok()?;
    Some(magnet.as_id20()?.as_string())
}

pub fn magnet_display_label(uri: &str) -> String {
    let Some(magnet) = Magnet::parse(uri).ok() else {
        return uri.to_owned();
    };
    if let Some(name) = magnet
        .name
        .clone()
        .filter(|name| !name.trim().is_empty())
    {
        return name;
    }
    match magnet.as_id20() {
        Some(hash) => format!("magnet:{}", &hash.as_string()[..8]),
        None => uri.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str =
        "magnet:?xt=urn:btih:cab507494d02ebb1178b38f2e9d7be299c86b862&dn=Test%20File";

    #[test]
    fn parses_torrent_paths_and_valid_magnets() {
        assert_eq!(
            parse_source(r"C:\Downloads\file.torrent"),
            Some(TorrentSource::File(PathBuf::from(
                r"C:\Downloads\file.torrent"
            )))
        );
        assert_eq!(
            parse_source("  \"MAGNET:?xt=urn:btih:cab507494d02ebb1178b38f2e9d7be299c86b862\"  "),
            Some(TorrentSource::Magnet(
                "magnet:?xt=urn:btih:cab507494d02ebb1178b38f2e9d7be299c86b862".to_owned()
            ))
        );
        let parsed = parse_source(VALID).unwrap();
        assert!(matches!(parsed, TorrentSource::Magnet(_)));
        assert_eq!(
            parse_magnet_info_hash(VALID).as_deref(),
            Some("cab507494d02ebb1178b38f2e9d7be299c86b862")
        );
        assert_eq!(magnet_display_label(VALID), "Test File");
        assert!(magnet_display_label(VALID).len() > 3);
        assert_eq!(parse_source("https://example.com/file.torrent"), None);
        assert_eq!(parse_source("magnet:?xt=urn:btih:not-a-hash"), None);
        assert_eq!(parse_source("просто текст"), None);
    }
}
