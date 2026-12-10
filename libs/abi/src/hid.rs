//! USB HID boot-report conversion to native input events.
use super::input::*;
pub fn keyboard(old: &[u8; 8], r: &[u8], mut push: impl FnMut(u16, i32)) {
    if r.len() != 8 || r[2..].iter().any(|v| matches!(v, 1..=3)) {
        return;
    }
    for (i, key) in [29, 42, 56, 125, 97, 54, 100, 126].into_iter().enumerate() {
        if (old[0] ^ r[0]) & (1 << i) != 0 {
            push(key, ((r[0] >> i) & 1) as i32)
        }
    }
    for (from, to, value) in [(&old[2..], &r[2..], 0), (&r[2..], &old[2..], 1)] {
        for (i, &k) in from.iter().enumerate() {
            if !from[..i].contains(&k)
                && !to.contains(&k)
                && let Some(&code) = KEYS.get(k as usize)
                && code != 0
            {
                push(code, value)
            }
        }
    }
}
pub fn mouse(previous: u8, r: &[u8], mut push: impl FnMut(u16, u16, i32)) {
    if r.len() < 3 {
        return;
    }
    for i in 0..3 {
        if (previous ^ r[0]) & (1 << i) != 0 {
            push(EV_KEY, BTN_LEFT + i, ((r[0] >> i) & 1) as i32)
        }
    }
    for i in 1..=2 {
        if r[i] != 0 {
            push(EV_REL, (i - 1) as u16, r[i] as i8 as i32)
        }
    }
    // Some boot mice append a signed wheel delta after X and Y.
    if let Some(&wheel) = r.get(3)
        && wheel != 0
    {
        push(EV_REL, REL_WHEEL, wheel as i8 as i32);
    }
}
#[rustfmt::skip]
const KEYS:&[u16]=&[
0,0,0,0,30,48,46,32,18,33,34,35,23,36,37,38,50,49,24,25,16,19,31,20,22,47,17,45,21,44,
2,3,4,5,6,7,8,9,10,11,28,1,14,15,57,12,13,26,27,43,43,39,40,41,51,52,53,58,
59,60,61,62,63,64,65,66,67,68,87,88,99,70,119,110,102,104,111,107,109,106,105,108,103,
69,98,55,74,78,96,79,80,81,75,76,77,71,72,73,82,83,86,127];
