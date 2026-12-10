//! A2DP SBC, 48 kHz stereo, 16 blocks, 4 subbands, SNR, bitpool 24.
//! Bluetooth A2DP v1.0 Appendix B, analysis filter and Table 12.23.
//! Q20 Proto_4_40[n] * cos((m+0.5) * (n%8-2) * pi/4).
const FILTER: [[i32; 40]; 4] = [
    [
        0, 520, 1564, 2648, 2845, 1562, 0, 1228, 8092, 19800, 30278, 31188, 19186, 2461, 0, 31157,
        100536, 188896, 258617, 273023, 218222, 113090, 0, -78243, -100536, -75221, -30222, 5941,
        19186, 12919, 0, -8201, -8092, -2965, 1956, 3770, 2845, 1097, 0, -215,
    ],
    [
        0, 215, 1564, 1097, -2845, -3770, 0, -2965, -8092, 8201, 30278, 12919, -19186, -5941, 0,
        -75221, -100536, 78243, 258617, 113090, -218222, -273023, 0, 188896, 100536, -31157,
        -30222, 2461, -19186, -31188, 0, 19800, 8092, -1228, 1956, 1562, -2845, -2648, 0, 520,
    ],
    [
        0, -215, 1564, -1097, -2845, 3770, 0, 2965, -8092, -8201, 30278, -12919, -19186, 5941, 0,
        75221, -100536, -78243, 258617, -113090, -218222, 273023, 0, -188896, 100536, 31157,
        -30222, -2461, -19186, 31188, 0, -19800, 8092, 1228, 1956, -1562, -2845, 2648, 0, -520,
    ],
    [
        0, -520, 1564, -2648, 2845, -1562, 0, -1228, 8092, -19800, 30278, -31188, 19186, -2461, 0,
        -31157, 100536, -188896, 258617, -273023, 218222, -113090, 0, 78243, -100536, 75221,
        -30222, -5941, 19186, -12919, 0, 8201, -8092, 2965, 1956, -3770, 2845, -1097, 0, 215,
    ],
];
pub struct Encoder {
    history: [[i32; 40]; 2],
}
impl Encoder {
    pub const fn new() -> Self {
        Self {
            history: [[0; 40]; 2],
        }
    }
    pub fn encode(&mut self, pcm: &[u8], gain: u8) -> [u8; 56] {
        let mut bands = [0i32; 128];
        let mut peak = 0;
        for block in 0..16 {
            for ch in 0..2 {
                let h = &mut self.history[ch];
                h.copy_within(..36, 4);
                for j in 0..4 {
                    let i = (block * 4 + j) * 4 + ch * 2;
                    h[3 - j] = pcm.get(i..i + 2).map_or(0, |s| {
                        i16::from_le_bytes([s[0], s[1]]) as i32 * gain.min(100) as i32 / 100
                    })
                }
                for (band, row) in FILTER.iter().enumerate() {
                    let v = (h
                        .iter()
                        .zip(row)
                        .map(|(&x, &k)| x as i64 * k as i64)
                        .sum::<i64>()
                        >> 20) as i32;
                    let v = v.clamp(-65535, 65535);
                    peak = peak.max(v.abs());
                    bands[block * 8 + ch * 4 + band] = v
                }
            }
        }
        // A common exponent gives each band exactly three bits under SNR allocation.
        let scale = peak.max(1).ilog2();
        let mut out = [0u8; 56];
        out[..3].copy_from_slice(&[0x9c, 0xfa, 24]);
        out[4..8].fill(scale as u8 * 17);
        let mut crc = 15u8;
        for &v in out[1..3].iter().chain(&out[4..8]) {
            crc ^= v;
            for _ in 0..8 {
                crc = (crc << 1) ^ if crc & 128 != 0 { 29 } else { 0 }
            }
        }
        out[3] = crc;
        for (i, group) in bands.chunks_exact(8).enumerate() {
            let mut word = 0u32;
            for &s in group {
                word = (word << 3) | (((s + (2 << scale)) * 7) >> (scale + 2)) as u32
            }
            out[8 + 3 * i..11 + 3 * i].copy_from_slice(&word.to_be_bytes()[1..])
        }
        out
    }
}
#[test]
fn silence() {
    let frame = Encoder::new().encode(&[], 100);
    assert_eq!(&frame[8..11], &[0x6d, 0xb6, 0xdb]);
    assert_eq!(frame, Encoder::new().encode(&[127; 256], 0));
}
