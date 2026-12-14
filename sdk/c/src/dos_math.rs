//! Freestanding C math for DOSBox and the optional native SDK on both targets.
#[allow(unused_imports, dead_code)]
#[path = "../../../ports/eawk/src/math/mod.rs"]
mod math;
#[unsafe(no_mangle)]
extern "C" fn sin(x: f64) -> f64 {
    math::sin(x)
}
#[unsafe(no_mangle)]
extern "C" fn cos(x: f64) -> f64 {
    math::cos(x)
}
#[unsafe(no_mangle)]
extern "C" fn tan(x: f64) -> f64 {
    math::sin(x) / math::cos(x)
}
#[unsafe(no_mangle)]
extern "C" fn atan2(y: f64, x: f64) -> f64 {
    math::atan2(y, x)
}
#[unsafe(no_mangle)]
extern "C" fn pow(x: f64, y: f64) -> f64 {
    math::pow(x, y)
}
#[unsafe(no_mangle)]
extern "C" fn log(x: f64) -> f64 {
    math::log(x)
}
#[unsafe(no_mangle)]
extern "C" fn expf(x: f32) -> f32 {
    math::exp(x as f64) as f32
}
#[unsafe(no_mangle)]
extern "C" fn sinf(x: f32) -> f32 {
    math::sin(x as f64) as f32
}
#[unsafe(no_mangle)]
extern "C" fn cosf(x: f32) -> f32 {
    math::cos(x as f64) as f32
}
#[unsafe(no_mangle)]
extern "C" fn logf(x: f32) -> f32 {
    math::log(x as f64) as f32
}
#[unsafe(no_mangle)]
extern "C" fn log10f(x: f32) -> f32 {
    (math::log(x as f64) * core::f64::consts::LOG10_E) as f32
}
#[unsafe(no_mangle)]
extern "C" fn powf(x: f32, y: f32) -> f32 {
    math::pow(x as f64, y as f64) as f32
}
#[unsafe(no_mangle)]
extern "C" fn ldexpf(x: f32, n: i32) -> f32 {
    math::scalbn(x as f64, n) as f32
}

#[cfg(feature = "port-math")]
mod native {
    use super::math;
    #[unsafe(no_mangle)]
    extern "C" fn floor(x: f64) -> f64 {
        math::floor(x)
    }
    #[unsafe(no_mangle)]
    extern "C" fn ceil(x: f64) -> f64 {
        -math::floor(-x)
    }
    #[unsafe(no_mangle)]
    extern "C" fn ldexp(x: f64, n: i32) -> f64 {
        math::scalbn(x, n)
    }
    #[unsafe(no_mangle)]
    extern "C" fn fmod(x: f64, y: f64) -> f64 {
        if !x.is_finite() || y.is_nan() || y == 0.0 {
            return f64::NAN;
        }
        let mut rest = x.abs();
        let mut divisor = y.abs();
        if rest < divisor {
            return x;
        }
        while divisor <= rest * 0.5 && divisor * 2.0 <= rest {
            divisor *= 2.0;
        }
        loop {
            if rest >= divisor {
                rest -= divisor;
            }
            if divisor == y.abs() {
                break;
            }
            divisor *= 0.5;
        }
        rest.copysign(x)
    }
    #[unsafe(no_mangle)]
    extern "C" fn sqrt(x: f64) -> f64 {
        math::sqrt(x)
    }
    #[unsafe(no_mangle)]
    extern "C" fn asin(x: f64) -> f64 {
        math::atan2(x, math::sqrt((1.0 - x) * (1.0 + x)))
    }
    #[unsafe(no_mangle)]
    extern "C" fn acos(x: f64) -> f64 {
        math::atan2(math::sqrt((1.0 - x) * (1.0 + x)), x)
    }
    #[unsafe(no_mangle)]
    extern "C" fn log2(x: f64) -> f64 {
        math::log(x) * core::f64::consts::LOG2_E
    }
    #[unsafe(no_mangle)]
    extern "C" fn log10(x: f64) -> f64 {
        math::log(x) * core::f64::consts::LOG10_E
    }
    #[unsafe(no_mangle)]
    extern "C" fn exp(x: f64) -> f64 {
        math::exp(x)
    }

    // Keep decimal formatting out of executables that only use integer printf.
    #[unsafe(no_mangle)]
    extern "C" fn yarix_format_number(dst: *mut u8, size: usize, x: f64) -> i32 {
        let string = if x != 0.0 && (x.abs() < 1e-4 || x.abs() >= 1e14) {
            alloc::format!("{x:e}")
        } else {
            alloc::format!("{x}")
        };
        if size > 0 {
            let len = string.len().min(size - 1);
            // SAFETY: the C caller supplies a writable buffer of size bytes.
            unsafe {
                core::ptr::copy_nonoverlapping(string.as_ptr(), dst, len);
                dst.add(len).write(0);
            }
        }
        string.len() as i32
    }
}
