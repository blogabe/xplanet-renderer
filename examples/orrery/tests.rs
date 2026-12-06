use super::*;
use std::collections::BTreeSet;

const J2000: &str = "2000-01-01T12:00:00Z";
const SECOND: &str = "2026-12-04T03:02:00Z";

fn emit(arguments: &[&str]) -> io::Result<String> {
    let args: Vec<_> = arguments.iter().map(OsString::from).collect();
    let mut out = Vec::new();
    run(&args, &mut out)?;
    String::from_utf8(out).map_err(io::Error::other)
}

#[test]
fn heliocentric_positions_agree_with_frozen_cpp_reference() -> io::Result<()> {
    let mut read = BTreeSet::new();
    for row in include_str!("compat-positions.tsv")
        .lines()
        .filter(|l| !l.starts_with('#'))
    {
        let fields: Vec<_> = row.split('\t').collect();
        let [date, body, a, b, c] = fields.as_slice() else {
            panic!("broken fixture row");
        };
        assert!(read.insert((*date, *body)));
        let expected = [a, b, c].map(|s| s.parse::<f64>().unwrap());
        let snapshot = Snapshot::at(date)?;
        let position = snapshot
            .positions
            .iter()
            .find(|p| p.glyph.body.name().eq_ignore_ascii_case(body))
            .unwrap();
        for (axis, (actual, expected)) in position.xyz.into_iter().zip(expected).enumerate() {
            assert!(
                (actual - expected).abs() <= 2e-9,
                "{date} {body} axis {axis}: {actual:.12} vs legacy {expected:.12}"
            );
        }
    }
    assert_eq!(read.len(), 18);
    assert_eq!(
        read.iter().map(|(date, _)| *date).collect::<BTreeSet<_>>(),
        BTreeSet::from([J2000, SECOND])
    );
    Ok(())
}

#[test]
fn svg_is_bounded_and_deterministic_but_epoch_changes_positions() -> io::Result<()> {
    let first = emit(&[J2000])?;
    assert_eq!(first, emit(&[J2000])?);
    let second = emit(&[SECOND])?;
    assert_ne!(first, second);
    assert!(first.len() < 16_384 && second.len() < 16_384);
    for date_render in [&first, &second] {
        assert_eq!(date_render.matches("data-body=").count(), 10); // Sun in each panel.
        assert_eq!(date_render.matches("class=\"guide\"").count(), 6);
        assert!(date_render.contains("Inner planets"));
        assert!(date_render.contains("Outer planets"));
        assert!(date_render.contains("guide") && date_render.contains("not orbits"));
        assert!(date_render.contains("viewed from +Z"));
        assert!(!date_render.contains("<script"));
        assert!(!date_render.contains("href="));
        assert!(date_render.ends_with("</svg>\n"));
    }
    assert!(first.contains(&format!("at {J2000}")));
    assert!(second.contains(&format!("at {SECOND}")));

    let first = Snapshot::at(J2000)?;
    let second = Snapshot::at(SECOND)?;
    assert_eq!(first.positions[0].xyz, [0.; 3]);
    assert_eq!(second.positions[0].xyz, [0.; 3]);
    assert!(first.positions[1..]
        .iter()
        .zip(&second.positions[1..])
        .all(|(a, b)| { a.glyph.body == b.glyph.body && (a.xyz[0] - b.xyz[0]).abs() > 0.001 }));
    Ok(())
}

#[test]
fn tsv_exposes_au_and_rejects_unbounded_or_ambiguous_dates() -> io::Result<()> {
    let report = emit(&[J2000, "--positions"])?;
    let lines: Vec<_> = report.lines().collect();
    assert_eq!(lines[0], "utc\tbody\tx_au\ty_au\tz_au");
    assert_eq!(lines.len(), 10);
    assert_eq!(
        lines[1],
        format!("{J2000}\tSun\t0.000000000\t0.000000000\t0.000000000")
    );
    for line in &lines[1..] {
        assert_eq!(line.split('\t').count(), 5);
    }

    assert!(emit(&["--help"])?.contains("1900 through 2100"));
    for bad in [
        &[][..],
        &["2026-12-04"],
        &["2026-12-04T03:02:00-08:00"],
        &["2026-12-04T03:02:00.123Z"],
        &["1899-12-31T12:00:00Z"],
        &["2101-01-01T00:00:00Z"],
        &[J2000, "--unknown"],
        &[J2000, "--positions", "--positions"],
    ] {
        assert!(emit(bad).is_err());
    }
    Ok(())
}
