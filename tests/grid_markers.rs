use std::{f64::consts::FRAC_PI_2, io::Cursor};
use xplanet_renderer::{grid::Grid, markers};

#[test]
fn grid_preserves_default_caps_extreme_and_supports_zero() {
    let mut grid = Grid::default();
    assert_eq!(grid.steps(), Some((FRAC_PI_2 / 6.0, FRAC_PI_2 / 90.0)));
    grid.major = 90;
    grid.minor = i32::MAX as u32;
    assert_eq!(
        grid.steps(),
        Some((FRAC_PI_2 / 90.0, FRAC_PI_2 / (90.0 * 16.0)))
    );
    grid.minor = 0;
    assert_eq!(grid.steps().unwrap().1, f64::INFINITY);
    grid.major = 91;
    assert!(grid.steps().is_none());
}

#[test]
fn icon_syntax_and_legacy_coordinate_order() {
    let input = b"# marker\n-1 -2 position=pixel image=dot.png transparent={255,0,0}\n-1 -2 position=absolute image=dot.png\n23 -11 image=dot.png";
    let list = markers::read_icons(Cursor::new(input)).unwrap();
    assert_eq!(list[0].chroma_key, Some([255, 0, 0]));
    assert_eq!(
        list[0].pixel_center(240, 121, |_, _| None),
        Some((238, 120))
    );
    assert_eq!(list[1].pixel_center(240, 121, |_, _| None), Some((-2, -1)));
    assert_eq!(
        list[2].pixel_center(240, 121, |lon, lat| {
            assert_eq!(lon, (-11.0_f64).to_radians());
            assert_eq!(lat, 23.0_f64.to_radians());
            Some((10.5, 42.49))
        }),
        Some((11, 42))
    );
    for bad in [
        "0 0 color=red",
        "0 0 image=a.png label",
        "NaN 0 image=a.png",
        "91 0 image=a.png",
        "0 0 image=a.png transparent={300,1,2}",
    ] {
        assert!(markers::read_icons(Cursor::new(bad)).is_err(), "{bad}");
    }
}

#[test]
fn text_marker_keeps_spaces_hash_and_explicit_alignment() {
    let data = b"45 135 position=pixel image=none \"Clouds #1\" color={220, 215, 117} align=center opacity=75 # comment";
    let result = markers::read_markers(Cursor::new(data)).unwrap();
    let label = result[0].label.as_ref().unwrap();
    assert_eq!(label.text, "Clouds #1");
    assert_eq!(label.color, [220, 215, 117]);
    assert_eq!(label.align.offset((41, 9), (0, 0)), (-20, 0));
    assert_eq!(label.opacity, 0.75);
    let auto = markers::read_markers(Cursor::new(b"0 0 image=none \"auto label\"")).unwrap();
    assert_eq!(auto[0].label.as_ref().unwrap().align, markers::Align::Auto);
}
