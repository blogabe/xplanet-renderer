//! Scene annotations driven by the optional native ephemeris provider.
use xplanet_native_math::LegacyFma;

use super::{Options, PreparedMarker, invalid, markers, number, prepare_marker, resolve, unquote};
use std::{
    fs::File,
    io::{self, Read},
    path::PathBuf,
};
use crate::{
    annotation::Ring,
    arcs::{ArcStyle, color, thickness},
    earth_geometry::{self, BodyGeometry, Geographic, SceneBody, SceneEphemeris},
    projection::Rounding,
    records::tokens,
};

pub(super) struct Spot {
    pub position: [f64; 3],
    pub reference: BodyGeometry,
    pub mark: PreparedMarker,
}

pub(super) struct TrailSegment {
    pub owner: usize,
    pub from: [f64; 3],
    pub to: [f64; 3],
    pub reference: BodyGeometry,
    pub style: ArcStyle,
}

#[derive(Default)]
pub(super) struct Layer {
    pub points: Vec<Spot>,
    pub segments: Vec<TrailSegment>,
}

impl Layer {
    pub(super) fn load(
        opts: &Options,
        source: &SceneEphemeris,
        observer: BodyGeometry,
    ) -> io::Result<Self> {
        let mut layer = Self::default();
        for file in &opts.spice_files {
            let file = resolve(&opts.search, "spice", file);
            let mut text = String::new();
            File::open(&file)?
                .take(1024 * 1024 + 1)
                .read_to_string(&mut text)?;
            if text.len() > 1024 * 1024 {
                return Err(invalid("SPICE annotation file exceeds 1 MiB"));
            }
            for (i, line) in text.lines().enumerate() {
                if line.trim().is_empty() || line.trim_start().starts_with('#') {
                    continue;
                }
                if line.len() > 510 {
                    eprintln!(
                        "Warning: {}:{}: skipping long SPICE annotation",
                        file.display(),
                        i + 1
                    );
                    continue;
                }
                match parse(line, source).and_then(|row| layer.add(row, opts, source, observer)) {
                    Ok(()) => {}
                    Err(e) => eprintln!("Warning: {}:{}: {e}", file.display(), i + 1),
                }
                if layer.segments.len() > 65536 || layer.points.len() > 8192 {
                    return Err(invalid("SPICE annotation layer exceeds drawing limits"));
                }
            }
        }
        Ok(layer)
    }

    fn add(
        &mut self,
        row: Row,
        opts: &Options,
        source: &SceneEphemeris,
        observer: BodyGeometry,
    ) -> io::Result<()> {
        let mode = Rounding::Shipping;
        let refbody = SceneBody::all()
            .find(|b| b.naif_id() == row.relative)
            .ok_or_else(|| invalid("SPICE annotations require a supported reference body"))?;
        let epoch = opts.scene.clock.map_date.unwrap_or(opts.scene.clock.date);
        let reference = earth_geometry::body_scene_with_ephemeris(
            refbody,
            epoch,
            Geographic {
                latitude: 0.,
                longitude: 0.,
            },
            mode,
            source,
        )
        .ok_or_else(|| invalid("invalid reference body"))?;
        let reference_center = reference.target_position();
        let camera = observer.observer_position();
        let at = |day: f64| -> io::Result<[f64; 3]> {
            let relative = source.naif_au(row.id, day, row.relative)?;
            let world = [
                reference_center[0] + relative[0],
                reference_center[1] + relative[1],
                reference_center[2] + relative[2],
            ];
            if !opts.light_time {
                return Ok(world);
            }
            let [x, y, z] = std::array::from_fn(|i| world[i] - camera[i]);
            let dist = z.legacy_fma(z, x.legacy_fma(x, y * y)).sqrt();
            let delayed = source.naif_au_delayed(
                row.id,
                day,
                row.relative,
                dist * 149597870.66 / 299792.458,
            )?;
            Ok(std::array::from_fn(|i| reference_center[i] + delayed[i]))
        };
        let jd = opts.scene.clock.date.julian_day();
        let position = at(jd)?;
        let marker = markers::Marker {
            position: markers::Position::Pixel {
                x: 0.,
                y: 0.,
                relative: false,
            },
            image: row.image.clone().unwrap_or_default(),
            chroma_key: row.chroma,
        };
        let rec = markers::Record {
            marker,
            symbol: row.image.is_none().then_some(Ring {
                radius: row.symbol,
                color: row.rgb,
                outlined: true,
            }),
            label: (!row.name.is_empty()).then_some(markers::Label {
                text: row.name,
                timezone: None,
                align: row.align,
                font: row.font,
                font_size: row.font_size.unwrap_or(opts.status.size),
                color: row.rgb,
                opacity: 1.,
                outlined: true,
            }),
        };
        let owner = self.points.len();
        self.points.push(Spot {
            position,
            reference,
            mark: prepare_marker(
                rec,
                &opts.search,
                true,
                opts.scene.clock.date,
                opts.scene.declared_assets.is_some(),
                opts.display_label_scale,
            )?,
        });
        if let Some([start, end, step]) = row.trail {
            let mut prior = at(jd + start).ok();
            let mut offset = start + step;
            let style = ArcStyle {
                color: row.rgb,
                thickness: row.thickness,
                ..ArcStyle::default()
            };
            for _ in 0..=8192 {
                if offset > end {
                    break;
                }
                let next = at(jd + offset).ok();
                if let (Some(from), Some(to)) = (prior, next) {
                    self.segments.push(TrailSegment {
                        owner,
                        from,
                        to,
                        reference,
                        style,
                    });
                }
                prior = next;
                offset += step;
            }
        }
        Ok(())
    }
}

struct Row {
    id: i32,
    relative: i32,
    name: String,
    rgb: [u8; 3],
    align: markers::Align,
    symbol: u32,
    font: Option<PathBuf>,
    font_size: Option<u32>,
    image: Option<PathBuf>,
    chroma: Option<[u8; 3]>,
    trail: Option<[f64; 3]>,
    thickness: u32,
}

fn parse(line: &str, source: &SceneEphemeris) -> io::Result<Row> {
    let mut row = Row {
        id: 0,
        relative: 10,
        name: String::new(),
        rgb: [255, 0, 0],
        align: markers::Align::Auto,
        symbol: 2,
        font: None,
        font_size: None,
        image: None,
        chroma: None,
        trail: None,
        thickness: 1,
    };
    let mut id = None;
    for word in tokens(line).ok_or_else(|| invalid("invalid SPICE annotation syntax"))? {
        if word.starts_with('"') && word.ends_with('"') {
            row.name = unquote(word).to_owned();
            continue;
        }
        if let Some((key, val)) = word.split_once('=') {
            let val = unquote(val);
            match key.to_ascii_lowercase().as_str() {
                "relative_to" => {
                    row.relative = val
                        .parse()
                        .map_err(|_| invalid("invalid SPICE reference ID"))?
                }
                "align" => {
                    row.align = match val.chars().next().map(|c| c.to_ascii_lowercase()) {
                        Some('r') => markers::Align::Right,
                        Some('l') => markers::Align::Left,
                        Some('a') => markers::Align::Above,
                        Some('b') => markers::Align::Below,
                        Some('c') => markers::Align::Center,
                        _ => return Err(invalid("invalid SPICE alignment")),
                    }
                }
                "color" => {
                    row.rgb = color(val).ok_or_else(|| invalid("invalid SPICE RGB color"))?
                }
                "font" => row.font = Some(PathBuf::from(val)),
                "fontsize" => row.font_size = val.parse().ok().filter(|n| (1..=256).contains(n)),
                "image" => {
                    row.image = Some(if val == "none" {
                        PathBuf::new()
                    } else {
                        PathBuf::from(val)
                    })
                }
                "symbolsize" => row.symbol = val.parse::<u32>().unwrap_or(2).min(1024),
                "thickness" => {
                    row.thickness =
                        thickness(val).ok_or_else(|| invalid("invalid SPICE thickness"))?
                }
                "transparent" => {
                    row.chroma =
                        Some(color(val).ok_or_else(|| invalid("invalid RGB transparency key"))?)
                }
                "trail" => {
                    let fields = val
                        .trim_start_matches('{')
                        .trim_end_matches('}')
                        .split(',')
                        .collect::<Vec<_>>();
                    if fields.len() != 3 {
                        return Err(invalid("expected start,end,interval for SPICE trail"));
                    }
                    let a = number("SPICE trail start", fields[0].trim(), -36525.0..=36525.0)?;
                    let b = number("SPICE trail end", fields[1].trim(), a..=36525.0)?;
                    let step = number("SPICE trail interval", fields[2].trim(), 0.0001..=36525.0)?;
                    if (b - a) / step > 8192. {
                        return Err(invalid("too many samples for SPICE trail"));
                    }
                    row.trail = Some([a, b, step]);
                }
                _ => return Err(invalid("unsupported SPICE annotation field")),
            }
        } else if id.is_none() {
            id = word.parse().ok();
        } else {
            return Err(invalid("unexpected SPICE annotation field"));
        }
    }
    row.id = id.ok_or_else(|| invalid("missing NAIF ID in SPICE annotation"))?;
    let name = source
        .naif_name(row.id)
        .ok_or_else(|| invalid("unknown NAIF annotation ID"))?;
    if row.name.is_empty() {
        row.name = name;
    }
    Ok(row)
}
