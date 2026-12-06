//! Headless cold/warm benchmark for arbitrary existing scene configurations.

use std::{hint::black_box, io, time::Instant};
use xplanet_renderer::{SceneFrame, SceneRequest, WarmRenderer};

fn samples(frame: &SceneFrame) -> (&[u8], u8) {
    match frame {
        SceneFrame::Rgb(rgb) => (rgb.rgb_bytes(), 3),
        SceneFrame::Rgba(rgba) => (rgba.rgba_bytes(), 4),
    }
}

fn main() -> io::Result<()> {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_default();
    let count = args.next().and_then(|n| n.parse::<u32>().ok());
    let Some(count) = count.filter(|&n| n > 0 && n <= 1_000) else {
        return Err(io::Error::other(
            "usage: warm_maps cold|warm|check FRAME_COUNT [legacy scene args...]",
        ));
    };
    if !matches!(mode.as_str(), "cold" | "warm" | "check") {
        return Err(io::Error::other("expected cold, warm or check"));
    }
    let flags: Vec<_> = args.collect();
    let request = SceneRequest::from_legacy_args(&flags, "20261204.120000".parse().unwrap(), 123)?;
    let mut session = WarmRenderer::default();
    println!("frame,render_ms,decodes,reuses,retained_maps,retained_bytes");
    for index in 0..count {
        let start = Instant::now();
        let frame = if mode == "cold" {
            request.render()?
        } else {
            session.render(&request)?
        };
        let ms = start.elapsed().as_secs_f64() * 1000.;
        if mode == "check" {
            let cold = request.render()?;
            if frame.dimensions() != cold.dimensions() || samples(&frame) != samples(&cold) {
                return Err(io::Error::other(format!(
                    "pixel mismatch in frame {}",
                    index + 1
                )));
            }
        }
        let stats = session.stats();
        println!(
            "{},{ms:.3},{},{},{},{}",
            index + 1,
            stats.decoded,
            stats.reused,
            stats.retained_maps,
            stats.retained_bytes
        );
        black_box(&frame);
    }
    Ok(())
}
