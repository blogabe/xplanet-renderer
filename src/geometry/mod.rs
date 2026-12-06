pub mod projection;
pub mod map_lens;
pub(crate) mod icosahedral;
pub mod view;
pub(crate) mod coordinates;

// Shared render-surface limit. Transport and asset decoders have independent
// byte limits; accepting a canvas here does not raise those limits.
pub(crate) const MAX_FRAME_PIXELS: u32 = 7680 * 4320;
const MAX_FRAME_SIDE: u32 = 32768;

pub(crate) fn valid_frame_dimensions(width: u32, height: u32) -> bool {
    width != 0
        && height != 0
        && width <= MAX_FRAME_SIDE
        && height <= MAX_FRAME_SIDE
        && width <= MAX_FRAME_PIXELS / height
}

#[cfg(test)]
mod tests {
    use super::valid_frame_dimensions;

    #[test]
    fn accepts_uhd_and_bounds_the_surface() {
        assert!(valid_frame_dimensions(7680, 4320));
        assert!(valid_frame_dimensions(4320, 7680));
        assert!(valid_frame_dimensions(7680, 3240));
        assert!(!valid_frame_dimensions(7680, 4321));
        assert!(!valid_frame_dimensions(8192, 4320));
        assert!(!valid_frame_dimensions(32769, 1));
        assert!(!valid_frame_dimensions(0, 1));
        assert!(!valid_frame_dimensions(1, 0));
    }
}
