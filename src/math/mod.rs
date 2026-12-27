//! Exact compatibility arithmetic for both 1.6.2 profiles.

use xplanet_native_math::LegacyFma;

/// Rounding behavior of the selected 1.6.2 reference build.
///
/// Production parity and diagnostic parity are tested separately.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rounding {
    /// Contraction enabled at known sites in the shipping build.
    Shipping,
    /// Separate rounding for each arithmetic operation.
    Diagnostic,
}

#[inline(always)]
pub(crate) fn multiply_add(rounding: Rounding, a: f64, b: f64, c: f64) -> f64 {
    match rounding {
        Rounding::Shipping => a.legacy_fma(b, c),
        Rounding::Diagnostic => a * b + c,
    }
}

// The order here is part of the measured floating-point contract.
#[inline(always)]
pub(crate) fn dot3(a: [f64; 3], b: [f64; 3], mode: Rounding) -> f64 {
    multiply_add(
        mode,
        a[2],
        b[2],
        multiply_add(mode, a[0], b[0], a[1] * b[1]),
    )
}
