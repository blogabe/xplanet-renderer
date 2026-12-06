//! Tokenization for the supported legacy scene and annotation records.

/// Splits an annotation/configuration line while preserving quoted names and
/// braced values. Comments start at a hash outside a quoted or braced field.
pub fn tokens(line: &str) -> Option<Vec<&str>> {
    let mut output = Vec::new();
    let mut offset = None;
    let mut closer = None;
    for (i, ch) in line.char_indices() {
        if let Some(end) = closer {
            if ch == end {
                closer = None;
            }
        } else if ch.is_ascii_whitespace() || ch == '#' {
            if let Some(from) = offset.take() {
                output.push(&line[from..i]);
            }
            if ch == '#' {
                return Some(output);
            }
        } else {
            offset.get_or_insert(i);
            closer = match ch {
                '"' => Some('"'),
                '{' => Some('}'),
                _ => None,
            };
        }
    }
    if closer.is_some() {
        return None;
    }
    if let Some(from) = offset {
        output.push(&line[from..]);
    }
    Some(output)
}

/// Maximum payload admitted by the old 512-byte annotation buffer.
pub(crate) const ANNOTATION_MAX_BYTES: usize = 511;

pub(crate) fn annotation_rows<'a>(
    input: &'a [u8],
    kind: &'a str,
    max: usize,
) -> impl Iterator<Item = (usize, &'a str)> + 'a {
    input
        .split_inclusive(|byte| *byte == b'\n')
        .enumerate()
        .filter_map(move |(i, line)| {
            let line = line.strip_suffix(b"\n").unwrap_or(line);
            if line.len() > max {
                eprintln!(
                    "Warning: {kind} line {}: ignoring an overlong record.",
                    i + 1
                );
                return None;
            }
            match std::str::from_utf8(line) {
                Ok(line) => Some((i, line)),
                Err(_) => {
                    eprintln!("Warning: {kind} line {}: ignoring invalid UTF-8.", i + 1);
                    None
                }
            }
        })
}
