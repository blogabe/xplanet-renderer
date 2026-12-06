//! Host C numeric and sorting primitives needed for reference parity.
#[cfg(all(feature = "runtime-fma-resize", target_arch = "x86_64"))]
mod resize;
#[cfg(all(feature = "runtime-fma-resize", target_arch = "x86_64"))]
pub use resize::resize_rgb8_fma;
#[cfg_attr(not(windows), link(name = "m"))]
unsafe extern "C" {
    #[link_name = "erfc"]
    fn host_erfc(x: f64) -> f64;
}

/// Evaluate the host libm complementary error function.
pub fn erfc(x: f64) -> f64 {
    // SAFETY: erfc takes a C double by value, returns a double and has no pointer arguments.
    unsafe { host_erfc(x) }
}

/// Sort packed RGB5 cells as 1.6.2 sorted its pointer array.
///
/// Only the selected channel is compared. Equal-component ordering depends
/// on the host C runtime, and affects median cuts for historical GIF output.
pub fn sort_palette_cells(cells: &mut [usize], axis: usize) {
    use core::ffi::{c_int, c_void};
    type Compare = unsafe extern "C" fn(*const c_void, *const c_void) -> c_int;
    unsafe extern "C" {
        fn qsort(base: *mut c_void, count: usize, stride: usize, compare: Compare);
    }

    unsafe extern "C" fn compare<const SHIFT: usize>(a: *const c_void, b: *const c_void) -> c_int {
        // qsort supplies pointers to in-bounds, aligned elements of the slice.
        let (a, b) = unsafe { (a.cast::<usize>().read(), b.cast::<usize>().read()) };
        ((a >> SHIFT) & 31) as c_int - ((b >> SHIFT) & 31) as c_int
    }
    let comparator: Compare = match axis {
        0 => compare::<10>,
        1 => compare::<5>,
        2 => compare::<0>,
        _ => return,
    };
    if cells.len() < 2 {
        return;
    }
    // The mutable slice is exclusively borrowed throughout this C call. Its
    // element width matches the legacy pointer table, and the callbacks are
    // read-only, non-panicking, and independent of any mutable global state.
    unsafe {
        qsort(
            cells.as_mut_ptr().cast(),
            cells.len(),
            size_of::<usize>(),
            comparator,
        )
    };
}

/// Explicit fused arithmetic in the renderer's 1.6.2 compatibility profile.
pub trait LegacyFma {
    fn legacy_fma(self, b: f64, c: f64) -> f64;
}

impl LegacyFma for f64 {
    #[inline]
    fn legacy_fma(self, b: f64, c: f64) -> f64 {
        // The MinGW fallback differed from hardware FMA in the native Windows
        // pixel gate. Use software fusion without a minimum CPU instruction set.
        #[cfg(all(windows, target_env = "gnu"))]
        return libm::fma(self, b, c);
        #[cfg(not(all(windows, target_env = "gnu")))]
        self.mul_add(b, c)
    }
}

#[cfg(test)]
mod tests {
    use super::LegacyFma;

    #[test]
    fn compatibility_fma_rounds_once() {
        let e = f64::EPSILON;
        assert_eq!((1.0 + e).legacy_fma(1.0 - e, -1.0), -(e * e));
        assert_eq!(f64::MAX.legacy_fma(2.0, -f64::MAX), f64::MAX);
        assert_eq!(
            (-0.0_f64).legacy_fma(1.0, -0.0).to_bits(),
            (-0.0_f64).to_bits()
        );
    }
}
