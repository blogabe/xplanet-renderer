use xplanet_renderer::{annotation::RgbaImage, projection::Rounding};

#[test]
fn legacy_icon_draw_order_and_coverage_are_exact() {
    let red = RgbaImage::from_rgba(1, 1, vec![255, 0, 0, 128]).unwrap();
    let blue = RgbaImage::from_rgba(1, 1, vec![0, 0, 255, 128]).unwrap();
    for mode in [Rounding::Shipping, Rounding::Diagnostic] {
        let mut image = RgbaImage::transparent(1, 1, 4).unwrap();
        image.draw_icon((0, 0), &red, None, mode);
        assert_eq!(image.rgba_bytes(), [128, 0, 0, 128]);
        image.draw_icon((0, 0), &blue, None, mode);
        assert_eq!(image.rgba_bytes(), [63, 0, 128, 255]);
        image.draw_icon((0, 0), &red, None, mode);
        image.draw_icon((0, 0), &blue, None, mode);
        assert_eq!(image.rgba_bytes(), [79, 0, 159, 255]);
    }
}

#[test]
fn explicit_chroma_key_replaces_png_alpha_and_clips() {
    let icon = RgbaImage::from_rgba(2, 1, vec![11, 44, 33, 255, 77, 128, 88, 0]).unwrap();
    let mut canvas = RgbaImage::transparent(2, 1, 8).unwrap();
    canvas.draw_icon((1, 0), &icon, Some([11, 44, 33]), Rounding::Shipping);
    assert_eq!(canvas.rgba_bytes(), [0, 0, 0, 0, 77, 128, 88, 255]);
    let original = canvas.clone();
    canvas.draw_icon((i32::MIN, 0), &icon, None, Rounding::Shipping);
    assert_eq!(canvas, original);
}
