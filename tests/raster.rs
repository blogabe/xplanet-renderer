use std::f64::consts::{FRAC_PI_2, PI};
use xplanet_renderer::raster::RgbImage;

#[test]
fn seam_and_poles() {
    let image =
        RgbImage::from_rgb_bytes(2, 2, vec![255, 0, 0, 0, 0, 255, 0, 255, 0, 0, 0, 0]).unwrap();
    assert_eq!(image.sample_global(-PI, FRAC_PI_2), Some([255, 0, 0]));
    assert_eq!(image.sample_global(PI, FRAC_PI_2), Some([127, 0, 127]));
    assert_eq!(image.sample_global(-PI, -FRAC_PI_2), Some([0, 254, 0]));
    assert_eq!(image.sample_global(f64::NAN, 0.0), None);
    assert!(RgbImage::from_rgb_bytes(2, 2, vec![0; 11]).is_none());
}

#[cfg(feature = "png-codec")]
#[test]
fn png_roundtrip_preserves_rgb_and_rejects_over_budget() {
    use std::io::Cursor;
    use xplanet_renderer::png_codec::{read_rgb8, write_rgb8};

    let image = RgbImage::from_rgb_bytes(2, 1, vec![0, 127, 255, 255, 42, 80]).unwrap();
    let mut png = Vec::new();
    write_rgb8(&mut png, &image).unwrap();
    assert!(read_rgb8(Cursor::new(&png), 5).is_err());
    assert_eq!(read_rgb8(Cursor::new(&png), 6).unwrap(), image);
    assert!(read_rgb8(Cursor::new(&png[..png.len() / 2]), 6).is_err());
}

#[test]
fn equivalent_center_longitudes_retain_legacy_seam_sampling() {
    use std::f64::consts::TAU;
    use xplanet_renderer::projection::Rounding;
    use xplanet_renderer::earth_geometry::{body_scene_at, Geographic, SceneBody};
    use xplanet_renderer::raster::render_body_rectangular;

    let image = RgbImage::from_rgb_bytes(2, 1, vec![255, 0, 0, 0, 0, 255]).unwrap();
    let render = |center| {
        let mut geometry = body_scene_at(
            SceneBody::Earth,
            "20261204.030200".parse().unwrap(),
            Geographic {
                latitude: 0.0,
                longitude: 0.0,
            },
            Rounding::Shipping,
        )
        .unwrap();
        geometry.observer.longitude = center;
        render_body_rectangular(
            &image,
            2.try_into().unwrap(),
            1.try_into().unwrap(),
            geometry,
            Rounding::Shipping,
            6,
        )
        .unwrap()
    };
    assert_eq!(&render(0.0).rgb_bytes()[..3], &[255, 0, 0]);
    assert_eq!(&render(TAU).rgb_bytes()[..3], &[127, 0, 127]);
}

#[cfg(feature = "png-codec")]
#[test]
fn gray_map_reduces_exact_pixel_centers_with_a_bounded_output() {
    use std::io::Cursor;
    use xplanet_renderer::png_codec::read_map_rgb;

    let mut file = Vec::new();
    let input: Vec<_> = (0..32).collect();
    let mut encoder = png::Encoder::new(&mut file, 8, 4);
    encoder.set_color(png::ColorType::Grayscale);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&input).unwrap();
    writer.finish().unwrap();

    let reduced = read_map_rgb(Cursor::new(&file), Some((2, 1)), 6).unwrap();
    assert_eq!(reduced.dimensions(), (2, 1));
    assert_eq!(reduced.rgb_bytes(), &[0, 0, 0, 4, 4, 4]);
    assert!(read_map_rgb(Cursor::new(&file), Some((3, 2)), 6).is_err());
    assert!(read_map_rgb(Cursor::new(&file), Some((2, 1)), 5).is_err());
    assert!(read_map_rgb(Cursor::new(&file[..file.len() - 14]), Some((2, 1)), 6).is_err());
}

#[test]
fn cyclic_longitude_shift_keeps_each_scanline_independent() {
    let data = [[10; 3], [20; 3], [30; 3], [40; 3], [50; 3], [60; 3]];
    let mut image =
        xplanet_renderer::raster::RgbImage::from_rgb_bytes(3, 2, data.concat()).unwrap();
    image.rotate_longitude(4);
    assert_eq!(
        image.rgb_bytes(),
        [data[1], data[2], data[0], data[4], data[5], data[3]].concat()
    );
    image.rotate_longitude(-1);
    assert_eq!(image.rgb_bytes(), data.concat());
}

#[test]
fn linear_surface_sampling_preserves_white_without_changing_the_legacy_path() {
    use xplanet_renderer::raster::MapQuality;

    let white = RgbImage::from_rgb_bytes(2, 2, vec![255; 12]).unwrap();
    let linear = white.clone().with_map_quality(MapQuality::Linear);
    let longitude = -PI / 3.;
    let latitude = FRAC_PI_2 / 3.;
    let old = white.sample_global(longitude, latitude).unwrap();
    assert!(old.iter().all(|&channel| channel < 255));
    assert_eq!(linear.sample_global(longitude, latitude), Some([255; 3]));
    assert_eq!(linear.sample_global(PI, FRAC_PI_2), Some([255; 3]));
    assert_eq!(linear.sample_global(-PI, -FRAC_PI_2), Some([255; 3]));
}

#[test]
fn area_filter_uses_linear_light_and_fractional_coverage() {
    let image = RgbImage::from_rgb_bytes(3, 1, [[0; 3], [255; 3], [255; 3]].concat()).unwrap();
    // First cell covers one black pixel and a half white pixel. The second
    // covers one and a half white pixels. Do not gamma-average the codes.
    let down = image.resized_linear_area(2, 1, 6).unwrap();
    assert_eq!(down.rgb_bytes(), &[[156; 3], [255; 3]].concat());
    assert!(image.resized_linear_area(2, 1, 5).is_none());
    assert!(image.resized_linear_area(0, 1, 100).is_none());

    // Test the same odd fractional coverage vertically in a two-axis box.
    let input = [[0; 3], [255; 3], [255; 3]]
        .map(|pixel| pixel.repeat(3))
        .concat();
    let tall = RgbImage::from_rgb_bytes(3, 3, input).unwrap();
    let down = tall.resized_linear_area(1, 2, 6).unwrap();
    assert_eq!(down.rgb_bytes(), &[[156; 3], [255; 3]].concat());

    // Enlarging by an odd ratio gives a single mixed middle box.
    let small = RgbImage::from_rgb_bytes(2, 1, [[0; 3], [255; 3]].concat()).unwrap();
    assert_eq!(
        small.resized_linear_area(3, 1, 9).unwrap().rgb_bytes(),
        &[[0; 3], [188; 3], [255; 3]].concat()
    );
}
