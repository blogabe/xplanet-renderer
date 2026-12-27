//! Lexical records shared by rendering and the read-only config audit.

use super::*;

pub(super) fn read_config(path: &Path) -> io::Result<String> {
    const LIMIT: u64 = 1024 * 1024;
    let mut config = String::new();
    File::open(path)?
        .take(LIMIT + 1)
        .read_to_string(&mut config)?;
    if config.len() as u64 > LIMIT {
        return Err(invalid("scene configuration exceeds 1 MiB"));
    }
    Ok(config)
}

#[derive(Clone, Copy)]
pub(super) enum Token<'a> {
    Section(&'a str),
    Name(&'a str),
    Setting(&'a str, &'a str),
    Unknown(&'a str),
}

pub(super) fn config_lines(source: &str) -> impl Iterator<Item = (usize, Option<Vec<Token<'_>>>)> {
    source.lines().enumerate().filter_map(|(i, line)| {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        let tokens = crate::records::tokens(line).map(|entries| {
            entries
                .into_iter()
                .map(|entry| {
                    if let Some(section) = scene_header(entry) {
                        Token::Section(section)
                    } else if let Some(name) = scene_name(entry) {
                        Token::Name(name)
                    } else if let Some((key, value)) = entry.split_once('=') {
                        Token::Setting(scene_key(key.trim()), value.trim())
                    } else {
                        Token::Unknown(entry)
                    }
                })
                .collect()
        });
        Some((i + 1, tokens))
    })
}

pub(super) fn default_section(section: &str) -> bool {
    section
        .get(..3)
        .is_some_and(|s| s.eq_ignore_ascii_case("def"))
}
