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

/// Authored record and scene asset names share the same portable relative
/// path grammar, independently of whether a producer has published the data.
pub(crate) fn portable_relative_path(value: &str) -> bool {
    !value.split('/').any(|part| {
        part.is_empty()
            || matches!(part, "." | "..")
            || part.chars().any(|ch| {
                ch.is_control() || matches!(ch, '\\' | ':' | '"' | '<' | '>' | '|' | '?' | '*')
            })
    })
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

// The authored adapters retain their physical record location rather than
// deriving a line from a display string. Legacy recovery stays unchanged.
#[derive(Clone, Debug)]
pub(crate) struct RecordProblem {
    pub(crate) path: Option<std::path::PathBuf>,
    pub(crate) layer: Option<String>,
    pub(crate) line: usize,
    pub(crate) field: String,
    pub(crate) code: &'static str,
    pub(crate) message: String,
}

impl std::fmt::Display for RecordProblem {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(path) = &self.path {
            if let Some(layer) = &self.layer {
                write!(out, "{layer} ")?;
            }
            write!(out, "{}:", path.display())?;
            if self.line != 0 {
                write!(out, "{}:", self.line)?;
            }
            write!(out, " ")?;
        }
        write!(out, "{}", self.message)?;
        if !self.field.is_empty() {
            write!(out, " (field {})", self.field)?;
        }
        Ok(())
    }
}
impl std::error::Error for RecordProblem {}

pub(crate) fn record_error(
    code: &'static str,
    line: usize,
    field: &str,
    message: impl Into<String>,
) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        RecordProblem {
            path: None,
            layer: None,
            line,
            field: field.to_owned(),
            code,
            message: message.into(),
        },
    )
}

pub(crate) fn record_problem(error: &std::io::Error) -> Option<&RecordProblem> {
    error.get_ref()?.downcast_ref()
}

pub(crate) fn locate_record_error(
    error: std::io::Error,
    path: &std::path::Path,
    layer: &str,
) -> std::io::Error {
    let kind = error.kind();
    let mut problem = record_problem(&error)
        .cloned()
        .unwrap_or_else(|| RecordProblem {
            path: None,
            layer: None,
            line: 0,
            field: String::new(),
            code: "invalid_annotation",
            message: error.to_string(),
        });
    problem.path = Some(path.to_owned());
    problem.layer = Some(layer.to_owned());
    std::io::Error::new(kind, problem)
}

#[derive(Clone)]
pub(crate) struct Located<T> {
    pub(crate) line: usize,
    pub(crate) value: T,
}

pub(crate) fn check_authored_rows(input: &[u8], max: usize, kind: &str) -> std::io::Result<()> {
    for (i, line) in input.split_inclusive(|byte| *byte == b'\n').enumerate() {
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        if line.len() > max {
            return Err(record_error(
                "invalid_annotation",
                i + 1,
                "",
                format!("{kind} record exceeds {max} bytes"),
            ));
        }
        if std::str::from_utf8(line).is_err() {
            return Err(record_error(
                "invalid_annotation",
                i + 1,
                "",
                format!("{kind} expected UTF-8"),
            ));
        }
    }
    Ok(())
}
