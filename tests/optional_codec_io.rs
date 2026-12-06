#![cfg(all(
    feature = "png-codec",
    any(
        feature = "tiff-codec",
        feature = "gif-codec",
        feature = "pnm-codec",
        feature = "jpeg-turbo-codec"
    )
))]

use std::{
    fs,
    io::{self, Cursor},
    path::{Path, PathBuf},
    process::Command,
};
use xplanet_renderer::{
    png_codec::{read_rgb8, write_rgb8},
    raster::RgbImage,
};

const WIDTH: u32 = 96;
const HEIGHT: u32 = 48;
const LIMIT: usize = 256 * 1024;

struct Fixture(PathBuf);

impl Fixture {
    fn new(extension: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("xplanet-codec-{}-{extension}", std::process::id()));
        fs::create_dir(&path).unwrap();
        let fixture = Self(path);
        fs::create_dir(fixture.0.join("images")).unwrap();
        let mut pixels = Vec::new();
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let value = [28, 96, 156, 223][((x / 24 + (y / 16) * 3) % 4) as usize];
                pixels.extend([value; 3]);
            }
        }
        fixture.png(
            "source.png",
            &RgbImage::from_rgb_bytes(WIDTH, HEIGHT, pixels).unwrap(),
        );
        fixture
    }

    fn png(&self, name: &str, image: &RgbImage) {
        write_rgb8(
            fs::File::create(self.0.join("images").join(name)).unwrap(),
            image,
        )
        .unwrap();
    }

    // The compatibility executable tests its legacy encoders as CLI outputs.
    #[cfg(not(feature = "toml-runtime"))]
    fn render(&self, map: &str, output: &Path) {
        fs::write(
            self.0.join("fixture.conf"),
            format!("[default]\nmin_radius_for_label=100000\n[earth]\nmap={map}\nshade=100\n"),
        )
        .unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&self.0)
            .env("HOME", &self.0)
            .env("USERPROFILE", &self.0)
            .env("TZ", "UTC")
            .args([
                "-searchdir",
                ".",
                "-config",
                "fixture.conf",
                "-projection",
                "rectangular",
                "-target",
                "earth",
                "-date",
                "20261204.034200",
                "-geometry",
                "96x48",
                "-starfreq",
                "0",
                "-quality",
                "95",
                "-num_times",
                "1",
                "-output",
            ])
            .arg(output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "map {map}, output {output:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    // The shipping scene command publishes PNG, but reads every enabled map codec.
    #[cfg(feature = "toml-runtime")]
    fn render(&self, map: &str, output: &Path) {
        fs::write(
            self.0.join("fixture.toml"),
            format!(
                concat!(
                    "schema_version = 1\n[target]\nbody = \"earth\"\n",
                    "[camera]\nprojection = \"rectangular\"\n",
                    "[clock]\nutc = \"2026-12-04T03:42:00Z\"\n",
                    "[maps]\nday = \"images/{}\"\n",
                    "[lighting]\nnight_shade_percent = 100\n",
                    "[output]\nwidth = 96\nheight = 48\n",
                ),
                map
            ),
        )
        .unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&self.0)
            .args(["--scene", "fixture.toml", "--output"])
            .arg(output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "map {map}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn png(bytes: &[u8]) -> RgbImage {
    read_rgb8(Cursor::new(bytes), LIMIT).unwrap()
}

fn compare(
    extension: &str,
    decode: impl Fn(&[u8]) -> io::Result<RgbImage>,
    write_fixture: impl FnOnce(fs::File, &RgbImage) -> io::Result<()>,
) {
    let fixture = Fixture::new(extension);
    let control = fixture.0.join("control.png");
    fixture.render("source.png", &control);
    let baseline = png(&fs::read(&control).unwrap());
    let reference = baseline.rgb_bytes();
    assert!(
        reference.iter().copied().max().unwrap() - reference.iter().copied().min().unwrap() > 100
    );

    let name = format!("encoded.{extension}");
    let encoded = fixture.0.join("images").join(&name);
    if cfg!(feature = "toml-runtime") {
        // Materialize a synthetic map without opening a legacy runtime path.
        write_fixture(fs::File::create(&encoded).unwrap(), &baseline).unwrap();
    } else {
        fixture.render("source.png", &encoded);
    }
    let decoded = decode(&fs::read(&encoded).unwrap()).unwrap();
    assert_eq!(decoded.dimensions(), (WIDTH, HEIGHT));
    let actual = decoded.rgb_bytes();
    assert_eq!(actual.len(), (WIDTH * HEIGHT * 3) as usize);
    assert_eq!(actual.len(), reference.len());
    if extension == "jpg" {
        // JPEG is intentionally lossy; reject gross decode/encode changes,
        // without requiring a particular libjpeg-turbo bitstream.
        let avg = actual
            .iter()
            .zip(reference)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum::<u64>() as f64
            / reference.len() as f64;
        assert!(avg < 4.0, "JPEG mean absolute channel error: {avg}");
    } else if extension == "gif" {
        // The legacy GIF encoder maps these grayscale values to distinct
        // 5-bit palette cells, then expands each cell by shifting left.
        assert!(actual.iter().zip(reference).all(|(a, b)| *a == (*b & 0xf8)));
    } else {
        assert!(actual == reference, "lossless {extension} export differed");
    }

    // Reuse the encoded file as an actual renderer input. Compare to the
    // same already-decoded pixels saved losslessly, even for JPEG.
    fixture.png("decoded-control.png", &decoded);
    fixture.render(&name, &control);
    let from_codec = png(&fs::read(&control).unwrap());
    let expected_path = fixture.0.join("decoded-control-output.png");
    fixture.render("decoded-control.png", &expected_path);
    let from_png = png(&fs::read(expected_path).unwrap());
    assert_eq!(
        from_codec.rgb_bytes(),
        from_png.rgb_bytes(),
        "{extension} map input"
    );
}

#[cfg(feature = "tiff-codec")]
#[test]
fn tiff_file_output_and_map_input() {
    compare(
        "tiff",
        |b| xplanet_renderer::surface_codecs::read_tiff_rgb(Cursor::new(b), LIMIT),
        xplanet_renderer::surface_codecs::write_tiff_rgb,
    );
}

#[cfg(feature = "gif-codec")]
#[test]
fn gif_file_output_and_map_input() {
    compare(
        "gif",
        |b| xplanet_renderer::gif_codec::read_map(Cursor::new(b), None, LIMIT),
        xplanet_renderer::gif_codec::write_rgb,
    );
}

#[cfg(feature = "pnm-codec")]
#[test]
fn netpbm_file_output_and_map_input() {
    compare(
        "ppm",
        |b| xplanet_renderer::pnm_codec::read_rgb(Cursor::new(b), LIMIT),
        |file, image| {
            xplanet_renderer::pnm_codec::write(
                file,
                image,
                xplanet_renderer::pnm_codec::Kind::Color,
            )
        },
    );
}

#[cfg(feature = "jpeg-turbo-codec")]
#[test]
fn jpeg_file_output_and_map_input() {
    compare(
        "jpg",
        |b| xplanet_renderer::surface_codecs::read_jpeg_rgb(Cursor::new(b), LIMIT),
        |file, image| xplanet_renderer::surface_codecs::write_jpeg_rgb(file, image, 95),
    );
}
