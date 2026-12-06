//! Isolate lunar occultation on a uniform geometric test texture.

use xplanet_renderer::{
    clock::SceneTime,
    earth_geometry::{body_scene_with_ephemeris, Geographic, SceneBody, SceneEphemeris},
    eclipses::earth_moon_shadow_with_ephemeris,
    projection::Rounding,
    raster::RgbImage,
};

const WIDTH: u32 = 1440;
const HEIGHT: u32 = 720;
const DAY: u8 = 200;
const NIGHT: u8 = 20;
const CORE: u8 = 21;
type Site = Option<(f64, f64)>;

// NASA/GSFC https://eclipse.gsfc.nasa.gov/SEhistory/SEpath/SE2024Apr08Tpath.html
// Published WGS 84 centerline degrees and decimal minutes converted to
// decimal degrees (east-positive). 15:00 and 21:20 UTC are outside P1/P4.
const EPOCHS: [(&str, Site); 5] = [
    ("20240408.150000", None),
    (
        "20240408.182000",
        Some((26.0 + 4.3 / 60.0, -(103.0 + 22.1 / 60.0))),
    ),
    (
        "20240408.184000",
        Some((31.0 + 44.2 / 60.0, -(97.0 + 20.6 / 60.0))),
    ),
    (
        "20240408.190000",
        Some((37.0 + 20.7 / 60.0, -(89.0 + 44.6 / 60.0))),
    ),
    ("20240408.212000", None),
];

fn map(value: u8) -> RgbImage {
    RgbImage::from_rgb_bytes(WIDTH, HEIGHT, vec![value; (WIDTH * HEIGHT * 3) as usize]).unwrap()
}

fn distance_km((lat1, lon1): (f64, f64), (lat2, lon2): (f64, f64)) -> f64 {
    let square = ((lat2 - lat1).to_radians() / 2.0).sin().powi(2)
        + lat1.to_radians().cos()
            * lat2.to_radians().cos()
            * ((lon2 - lon1).to_radians() / 2.0).sin().powi(2);
    12_742.0 * square.sqrt().asin()
}

fn assert_shadow(source: &SceneEphemeris, profile: &str) {
    let observer = Geographic {
        latitude: 0.0,
        longitude: 0.0,
    };
    let daylight = map(DAY);
    let darkness = map(NIGHT);
    for (date, nasa) in EPOCHS {
        let time: SceneTime = date.parse().unwrap();
        let rounding = Rounding::Shipping;
        let geom = body_scene_with_ephemeris(SceneBody::Earth, time, observer, rounding, source)
            .expect("Earth ephemeris missing");
        let shadow = earth_moon_shadow_with_ephemeris(
            daylight.clone(),
            &darkness,
            geom,
            time,
            6.0,
            rounding,
            source,
        )
        .expect("cannot shade the test map");
        let mut changed = 0;
        let mut darkest = DAY;
        let mut count = 0;
        let mut lat_sum = 0.0;
        let mut lon_sum = 0.0;
        for (i, pixel) in shadow.rgb_bytes().as_chunks::<3>().0.iter().enumerate() {
            let value = pixel[0];
            darkest = darkest.min(value);
            if value < DAY {
                changed += 1;
            }
            if value <= CORE {
                count += 1;
                let (x, y) = (i % WIDTH as usize, i / WIDTH as usize);
                let lon = (x as f64 + 0.5) * 360.0 / f64::from(WIDTH) - 180.0;
                let lat = 90.0 - (y as f64 + 0.5) * 180.0 / f64::from(HEIGHT);
                lat_sum += lat;
                lon_sum += lon;
            }
        }
        if let Some((lat, lon)) = nasa {
            assert!(
                count > 10,
                "{profile} {date}: no deep core (changed={changed}, min={darkest})"
            );
            let core = (lat_sum / f64::from(count), lon_sum / f64::from(count));
            let distance = distance_km(core, (lat, lon));
            let x = ((lon + 180.) * f64::from(WIDTH) / 360.) as u32;
            let y = ((90. - lat) * f64::from(HEIGHT) / 180.) as u32;
            let nasa_sample = shadow.rgb_bytes()[((y * WIDTH + x) * 3) as usize];
            println!(
                "{profile} {date} changed={changed} min={darkest} core={count} center={:.4},{:.4} NASA-distance={distance:.1}km NASA-site={nasa_sample}",
                core.0, core.1,
            );
            assert!(
                distance < 150. && nasa_sample <= 40,
                "{profile} {date}: predicted shadow is materially away from the NASA centerline"
            );
        } else {
            println!("{profile} {date} changed={changed} min={darkest}");
            assert_eq!(
                shadow.rgb_bytes(),
                daylight.rgb_bytes(),
                "false shadow {profile} {date}"
            );
        }
    }
}

#[test]
fn analytic_april_2024_shadow_reaches_the_nasa_centerline() {
    assert_shadow(&SceneEphemeris::default(), "analytic");
}

#[cfg(feature = "cspice")]
#[test]
#[ignore = "requires the official DE440s kernel at XPLANET_TEST_DE440S"]
fn spice_april_2024_shadow_reaches_the_nasa_centerline() {
    let kernel = std::path::PathBuf::from(
        std::env::var_os("XPLANET_TEST_DE440S").expect("set XPLANET_TEST_DE440S"),
    );
    let mut source = SceneEphemeris::default();
    source
        .configure_spice(&[kernel], &[399, 301])
        .expect("cannot open the local kernel");
    assert_shadow(&source, "DE440s");
}
