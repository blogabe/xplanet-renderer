//! Legacy named RGB values, loaded from the scene's Xplanet color table.

use std::{
    collections::HashMap,
    fmt,
    io::{self, Read},
};

/// Case-insensitive Xplanet color names.
#[derive(Default)]
pub struct Palette {
    names: HashMap<String, [u8; 3]>,
    authored: bool,
}

#[derive(Debug)]
struct UnknownAuthoredColor {
    value: String,
    kind: &'static str,
    line: usize,
}

impl fmt::Display for UnknownAuthoredColor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f, "unknown color {:?} in authored {} line {}; add it to the scene palette or use an RGB value",
            self.value, self.kind, self.line
        )
    }
}

impl std::error::Error for UnknownAuthoredColor {}

impl Palette {
    /// Read a bounded X11-style rgb.txt table. The first duplicate name wins.
    pub fn read(input: impl Read) -> io::Result<Self> {
        Self::read_table(input, false)
    }

    #[cfg(feature = "png-codec")]
    pub(crate) fn read_authored(input: impl Read) -> io::Result<Self> {
        Self::read_table(input, true)
    }

    #[cfg(feature = "png-codec")]
    pub(crate) fn authored_default() -> Self {
        Self {
            authored: true,
            ..Self::default()
        }
    }

    fn read_table(input: impl Read, authored: bool) -> io::Result<Self> {
        let mut text = String::new();
        input.take(128 * 1024 + 1).read_to_string(&mut text)?;
        if text.len() > 128 * 1024 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "rgb.txt is too large",
            ));
        }
        let mut names = HashMap::new();
        for (i, row) in text.lines().enumerate() {
            if authored && (row.trim().is_empty() || row.trim_start().starts_with(['#', '!'])) {
                continue;
            }
            let malformed = || {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "palette line {} must contain three RGB bytes and a color name",
                        i + 1
                    ),
                )
            };
            let mut parts = row.split_whitespace();
            let mut next = || parts.next()?.parse::<u8>().ok();
            if let (Some(r), Some(g), Some(b)) = (next(), next(), next()) {
                let key = parts.collect::<Vec<_>>().join(" ").to_ascii_lowercase();
                if !key.is_empty() {
                    names.entry(key).or_insert([r, g, b]);
                    continue;
                }
            }
            if authored {
                return Err(malformed());
            }
        }
        if authored && names.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the scene palette contains no color definitions",
            ));
        }
        Ok(Self { names, authored })
    }

    pub(crate) fn annotation_color(
        &self,
        value: &str,
        kind: &'static str,
        line: usize,
        legacy_error: impl FnOnce() -> io::Error,
    ) -> io::Result<[u8; 3]> {
        self.parse(value).ok_or_else(|| {
            if self.authored {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    UnknownAuthoredColor {
                        value: value.to_owned(),
                        kind,
                        line,
                    },
                )
            } else {
                legacy_error()
            }
        })
    }

    pub(crate) fn unknown_authored_color_line(error: &io::Error) -> Option<usize> {
        Some(
            error
                .get_ref()?
                .downcast_ref::<UnknownAuthoredColor>()?
                .line,
        )
    }

    /// Find a named color, or parse a hex value or braced RGB triple.
    pub fn parse(&self, value: &str) -> Option<[u8; 3]> {
        crate::arcs::color(value).or_else(|| {
            let value = value
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .unwrap_or(value);
            let mut key = value.to_ascii_lowercase();
            if !self.authored {
                if let Some(at) = key.find("grey") {
                    key.replace_range(at + 2..at + 3, "a");
                }
            }
            self.names
                .get(&key)
                .copied()
                .or_else(|| (key == "red").then_some([255, 0, 0]))
        })
    }
}

#[cfg(all(test, feature = "png-codec"))]
mod tests {
    use super::Palette;

    #[test]
    fn authored_names_keep_literal_aliases_and_first_duplicates() {
        let source = &b"12 23 34 Gray\n21 32 43 Grey\n1 2 3 Grey\n"[..];
        let legacy = Palette::read(source).unwrap();
        let authored = Palette::read_authored(source).unwrap();
        assert_eq!(legacy.parse("Grey"), Some([12, 23, 34]));
        assert_eq!(authored.parse("Grey"), Some([21, 32, 43]));
        assert_eq!(authored.parse("gRaY"), Some([12, 23, 34]));
    }
}
