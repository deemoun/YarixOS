//! `f32` helpers: `core` has no `floor`/`sin`/... without `std`.

#[inline]
pub(crate) fn floor(x: f32) -> f32 {
    if !(x.abs() < 8_388_608.0) {
        return x;
    }
    let t = x as i32 as f32;
    if t > x { t - 1.0 } else { t }
}

#[inline]
pub(crate) fn ceil(x: f32) -> f32 {
    -floor(-x)
}

#[inline]
pub(crate) fn round(x: f32) -> f32 {
    floor(x + 0.5)
}

/// Rounds to the nearest integer pixel.
#[inline]
pub(crate) fn iround(x: f32) -> i32 {
    round(x) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding() {
        assert_eq!(floor(-1.5), -2.0);
        assert_eq!(ceil(1.2), 2.0);
        assert_eq!(iround(2.5), 3);
        assert_eq!(iround(-0.4), 0);
    }
}
