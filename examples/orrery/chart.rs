use std::{
    ffi::OsString,
    io::{self, Write},
};
use xplanet_renderer::{
    clock::SceneTime,
    earth_geometry::{body_scene_at, Geographic, SceneBody},
    projection::Rounding,
};

const USAGE: &str = "Usage: orrery YYYY-MM-DDTHH:MM:SSZ [--positions]\n\
                     Exports a heliocentric SVG, or Cartesian positions as TSV.\n\
                     Illustration window: years 1900 through 2100 UTC.";

#[derive(Clone, Copy)]
struct Glyph {
    body: SceneBody,
    color: &'static str,
}

const SUN: Glyph = Glyph {
    body: SceneBody::Sun,
    color: "#e7c166",
};

const INNER: [Glyph; 4] = [
    Glyph {
        body: SceneBody::Mercury,
        color: "#c9c4b9",
    },
    Glyph {
        body: SceneBody::Venus,
        color: "#c9a586",
    },
    Glyph {
        body: SceneBody::Earth,
        color: "#84c3cf",
    },
    Glyph {
        body: SceneBody::Mars,
        color: "#df8e82",
    },
];

const OUTER: [Glyph; 4] = [
    Glyph {
        body: SceneBody::Jupiter,
        color: "#d1aa86",
    },
    Glyph {
        body: SceneBody::Saturn,
        color: "#e0c89b",
    },
    Glyph {
        body: SceneBody::Uranus,
        color: "#a7d3c8",
    },
    Glyph {
        body: SceneBody::Neptune,
        color: "#92a7de",
    },
];

struct Position {
    glyph: Glyph,
    xyz: [f64; 3],
}

struct Snapshot {
    utc: String,
    positions: Vec<Position>,
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

impl Snapshot {
    fn at(utc: &str) -> io::Result<Self> {
        let time = SceneTime::parse_iso_utc(utc).map_err(io::Error::other)?;
        let year = utc[..4].parse::<u16>().map_err(io::Error::other)?;
        if !(1900..=2100).contains(&year) {
            return Err(invalid("the orrery accepts UTC years 1900 through 2100"));
        }
        let observer = Geographic {
            latitude: 0.,
            longitude: 0.,
        };
        let positions = [SUN]
            .into_iter()
            .chain(INNER)
            .chain(OUTER)
            .map(|glyph| {
                let xyz = body_scene_at(glyph.body, time, observer, Rounding::Shipping)
                    .ok_or_else(|| invalid("a body has no analytic position at that UTC"))?
                    .target_position();
                if !xyz.into_iter().all(f64::is_finite) {
                    return Err(invalid(
                        "the analytic ephemeris returned a nonfinite position",
                    ));
                }
                Ok(Position { glyph, xyz })
            })
            .collect::<io::Result<Vec<_>>>()?;
        Ok(Self {
            utc: utc.to_owned(),
            positions,
        })
    }

    fn tsv(&self, mut out: impl Write) -> io::Result<()> {
        writeln!(out, "utc\tbody\tx_au\ty_au\tz_au")?;
        for Position {
            glyph,
            xyz: [x, y, z],
        } in &self.positions
        {
            writeln!(
                out,
                "{}\t{}\t{x:.9}\t{y:.9}\t{z:.9}",
                self.utc,
                glyph.body.name()
            )?;
        }
        Ok(())
    }

    fn svg(&self, mut out: impl Write) -> io::Result<()> {
        writeln!(
            out,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="1152" height="674" viewBox="0 0 1152 674" role="img" aria-labelledby="title description">"#
        )?;
        writeln!(
            out,
            r#"<title id="title">Xplanet solar system at {}</title>"#,
            self.utc
        )?;
        out.write_all(SVG_HEADER.as_bytes())?;
        writeln!(
            out,
            r#"<text x="24" y="62" class="subtitle">{}</text>"#,
            self.utc
        )?;
        panel(
            &mut out,
            Panel {
                title: "Inner planets",
                x: 20.,
                pixels_per_au: 123.,
                rings: [0.5, 1.0, 1.5],
            },
            &self.positions[0],
            &self.positions[1..5],
        )?;
        panel(
            &mut out,
            Panel {
                title: "Outer planets",
                x: 584.,
                pixels_per_au: 7.,
                rings: [5., 15., 30.],
            },
            &self.positions[0],
            &self.positions[5..],
        )?;
        out.write_all(SVG_FOOTER.as_bytes())?;
        Ok(())
    }
}

const SVG_HEADER: &str = r##"<desc id="description">Sun-centered J2000 equatorial X/Y projection from +Z, using the Xplanet built-in geometric analytic ephemeris. Guide circles are not orbits; symbol sizes are illustrative.</desc>
<style>
  .panel { fill: #131d2a; stroke: #33445a; }
  .heading { fill: #e8eef5; font: bold 23px sans-serif; }
  .subtitle { fill: #aabece; font: 16px monospace; }
  .section { fill: #e8eef5; font: bold 17px sans-serif; }
  .small { fill: #aabece; font: 13px sans-serif; }
  .label { fill: #edf2fa; font: 14px sans-serif; }
  .guide { fill: none; stroke: #394e65; stroke-width: 1; stroke-dasharray: 3 5; }
  .axis { stroke: #465b70; stroke-width: 1; }
  .leader { stroke: #8296ab; stroke-width: 1; }
</style>
<rect width="1152" height="674" fill="#0e1621"/>
<text x="24" y="33" class="heading">Xplanet solar system</text>
"##;

const SVG_FOOTER: &str = r#"<text x="24" y="628" class="small">Heliocentric J2000 equatorial X/Y, viewed from +Z. Z is projected out; grid circles are distance guides, not orbits.</text>
<text x="24" y="650" class="small">Xplanet built-in analytic ephemeris, geometric (no light-time). Earth uses the Earth–Moon barycentric solution. Symbol sizes are illustrative.</text>
</svg>
"#;

struct Panel {
    title: &'static str,
    x: f64,
    pixels_per_au: f64,
    rings: [f64; 3],
}

#[derive(Clone, Copy)]
struct Rect {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Rect {
    fn intersects(self, other: Self) -> bool {
        self.left < other.right
            && self.right > other.left
            && self.top < other.bottom
            && self.bottom > other.top
    }
}

fn panel(
    mut out: impl Write,
    panel: Panel,
    sun: &Position,
    planets: &[Position],
) -> io::Result<()> {
    let x = panel.x;
    let center = (x + 274., 350.);
    let scale = panel.pixels_per_au;
    let [inner, middle, outer] = panel.rings;
    writeln!(
        out,
        r#"<rect x="{x:.0}" y="82" width="548" height="521" rx="14" class="panel"/>"#
    )?;
    writeln!(
        out,
        r#"<text x="{:.0}" y="113" class="section">{}</text>"#,
        x + 18.,
        panel.title
    )?;
    writeln!(
        out,
        r#"<text x="{:.0}" y="135" class="small">Guide radii: {inner}, {middle}, {outer} AU</text>"#,
        x + 18.,
    )?;
    let (cx, cy) = center;
    writeln!(
        out,
        r#"<path class="axis" fill="none" d="M {cx:.0} 567 V 153 M {:.0} {cy:.0} H {:.0}"/>"#,
        x + 35.,
        x + 506.
    )?;
    writeln!(
        out,
        r#"<text x="{:.0}" y="154" class="small">+Y</text>"#,
        cx + 8.
    )?;
    writeln!(
        out,
        r#"<text x="{:.0}" y="{:.0}" class="small">+X</text>"#,
        x + 510.,
        cy + 4.
    )?;
    for radius in panel.rings {
        writeln!(
            out,
            r#"<circle class="guide" cx="{cx:.0}" cy="{cy:.0}" r="{:.3}"/>"#,
            radius * scale
        )?;
    }
    let bar_au = inner;
    writeln!(
        out,
        r#"<path class="axis" d="M {:.0} 583 h {:.3}"/><text x="{:.3}" y="587" class="small">{bar_au} AU</text>"#,
        x + 20.,
        bar_au * scale,
        x + 28. + bar_au * scale
    )?;

    let points: Vec<_> = std::iter::once(sun)
        .chain(planets)
        .map(|p| {
            let [x, y, _] = p.xyz;
            (cx + x * scale, cy - y * scale)
        })
        .collect();
    let mut occupied: Vec<_> = points
        .iter()
        .map(|&(x, y)| Rect {
            left: x - 8.,
            right: x + 8.,
            top: y - 8.,
            bottom: y + 8.,
        })
        .collect();
    let limits = Rect {
        left: x + 9.,
        top: 154.,
        right: x + 540.,
        bottom: 573.,
    };
    for ((px, py), p) in points.into_iter().zip(std::iter::once(sun).chain(planets)) {
        let name = p.glyph.body.name();
        let radius = if p.glyph.body == SceneBody::Sun { 6 } else { 4 };
        let [x_au, y_au, z_au] = p.xyz;
        writeln!(
            out,
            r#"<g data-body="{name}" data-x-au="{x_au:.9}" data-y-au="{y_au:.9}" data-z-au="{z_au:.9}"><title>{name}: X {x_au:.5}, Y {y_au:.5}, Z {z_au:.5} AU</title><circle cx="{px:.3}" cy="{py:.3}" r="{radius}" fill="{}"/>"#,
            p.glyph.color
        )?;
        if let Some(label) = label_at(px, py, name, limits, &occupied) {
            let endpoint = px.clamp(label.left, label.right);
            let text_y = label.bottom - 3.;
            writeln!(
                out,
                r#"<path class="leader" d="M {px:.3} {py:.3} L {endpoint:.3} {text_y:.3}"/><text x="{:.3}" y="{text_y:.3}" class="label">{name}</text>"#,
                label.left
            )?;
            occupied.push(label);
        }
        writeln!(out, "</g>")?;
    }
    Ok(())
}

// Keep physical centers unchanged. Try a bounded set of label boxes; if all
// are occupied, the marker still carries its name and coordinates in <title>.
fn label_at(x: f64, y: f64, name: &str, limits: Rect, occupied: &[Rect]) -> Option<Rect> {
    let width = name.len() as f64 * 8.5 + 4.;
    for distance in [13., 27., 41.] {
        for offset in [0., -15., 15., -32., 32.] {
            for left in [x + distance, x - distance - width] {
                let rect = Rect {
                    left,
                    top: y + offset - 12.,
                    right: left + width,
                    bottom: y + offset + 6.,
                };
                if rect.left > limits.left
                    && rect.right < limits.right
                    && rect.top > limits.top
                    && rect.bottom < limits.bottom
                    && !occupied.iter().any(|other| rect.intersects(*other))
                {
                    return Some(rect);
                }
            }
        }
    }
    None
}

pub(super) fn run(args: &[OsString], mut out: impl Write) -> io::Result<()> {
    if matches!(args, [help] if help == "--help") {
        return writeln!(out, "{USAGE}");
    }
    let [utc, rest @ ..] = args else {
        return Err(invalid(USAGE));
    };
    let utc = utc
        .to_str()
        .ok_or_else(|| invalid("UTC timestamp must be UTF-8"))?;
    match rest {
        [] => Snapshot::at(utc)?.svg(out),
        [positions] if positions == "--positions" => Snapshot::at(utc)?.tsv(out),
        _ => Err(invalid(USAGE)),
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
