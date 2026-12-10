//! C math symbols for freestanding x86 guests, using the bundled libm routines.
#[allow(unused_imports, dead_code)]
#[path = "../../../ports/eawk/src/math/mod.rs"]
mod math;
#[unsafe(no_mangle)]
extern "C" fn sin(x: f64) -> f64 { math::sin(x) }
#[unsafe(no_mangle)]
extern "C" fn cos(x: f64) -> f64 { math::cos(x) }
#[unsafe(no_mangle)]
extern "C" fn tan(x: f64) -> f64 { math::sin(x)/math::cos(x) }
#[unsafe(no_mangle)]
extern "C" fn atan2(y: f64, x: f64) -> f64 { math::atan2(y,x) }
#[unsafe(no_mangle)]
extern "C" fn pow(x: f64, y: f64) -> f64 { math::pow(x,y) }
#[unsafe(no_mangle)]
extern "C" fn log(x: f64) -> f64 { math::log(x) }
#[unsafe(no_mangle)]
extern "C" fn expf(x: f32) -> f32 { math::exp(x as f64) as f32 }
#[unsafe(no_mangle)]
extern "C" fn sinf(x: f32) -> f32 { math::sin(x as f64) as f32 }
#[unsafe(no_mangle)]
extern "C" fn cosf(x: f32) -> f32 { math::cos(x as f64) as f32 }
#[unsafe(no_mangle)]
extern "C" fn logf(x: f32) -> f32 { math::log(x as f64) as f32 }
#[unsafe(no_mangle)]
extern "C" fn log10f(x: f32) -> f32 { (math::log(x as f64) * core::f64::consts::LOG10_E) as f32 }
#[unsafe(no_mangle)]
extern "C" fn powf(x: f32, y: f32) -> f32 { math::pow(x as f64,y as f64) as f32 }
#[unsafe(no_mangle)]
extern "C" fn ldexpf(x: f32, n: i32) -> f32 { math::scalbn(x as f64,n) as f32 }
