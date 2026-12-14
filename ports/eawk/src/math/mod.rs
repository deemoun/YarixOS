// Selected f64 routines from rust-lang/libm, libm-v0.2.8.
macro_rules! force_eval {
    ($e:expr) => {
        core::hint::black_box($e)
    };
}
macro_rules! i {
    ($array:expr, $index:expr) => {
        *$array.get($index).unwrap()
    };
    ($array:expr, $index:expr, = , $rhs:expr) => {
        *$array.get_mut($index).unwrap() = $rhs;
    };
    ($array:expr, $index:expr, -= , $rhs:expr) => {
        *$array.get_mut($index).unwrap() -= $rhs;
    };
    ($array:expr, $index:expr, += , $rhs:expr) => {
        *$array.get_mut($index).unwrap() += $rhs;
    };
    ($array:expr, $index:expr, &= , $rhs:expr) => {
        *$array.get_mut($index).unwrap() &= $rhs;
    };
    ($array:expr, $index:expr, == , $rhs:expr) => {
        *$array.get_mut($index).unwrap() == $rhs
    };
}

mod atan;
pub(crate) use self::atan::atan;
mod atan2;
pub(crate) use self::atan2::atan2;
mod cos;
pub(crate) use self::cos::cos;
mod exp;
pub(crate) use self::exp::exp;
mod fabs;
pub(crate) use self::fabs::fabs;
mod floor;
pub(crate) use self::floor::floor;
mod k_cos;
use self::k_cos::k_cos;
mod k_sin;
use self::k_sin::k_sin;
mod log;
pub(crate) use self::log::log;
mod pow;
pub(crate) use self::pow::pow;
mod rem_pio2;
use self::rem_pio2::rem_pio2;
mod rem_pio2_large;
use self::rem_pio2_large::rem_pio2_large;
mod scalbn;
pub(crate) use self::scalbn::scalbn;
mod sin;
pub(crate) use self::sin::sin;
mod sqrt;
pub(crate) use self::sqrt::sqrt;
mod trunc;
pub(crate) use self::trunc::trunc;
#[inline]
fn get_high_word(x: f64) -> u32 {
    (x.to_bits() >> 32) as u32
}

#[inline]
fn with_set_high_word(f: f64, hi: u32) -> f64 {
    let mut tmp = f.to_bits();
    tmp &= 0x00000000_ffffffff;
    tmp |= (hi as u64) << 32;
    f64::from_bits(tmp)
}

#[inline]
fn with_set_low_word(f: f64, lo: u32) -> f64 {
    let mut tmp = f.to_bits();
    tmp &= 0xffffffff_00000000;
    tmp |= lo as u64;
    f64::from_bits(tmp)
}
