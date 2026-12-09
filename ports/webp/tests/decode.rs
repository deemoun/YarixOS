#[test]
fn red_frames() {
    for (file, alpha) in [
        (include_bytes!("lossless.webp").as_slice(), 255),
        (include_bytes!("lossy.webp").as_slice(), 255),
        (include_bytes!("alpha.webp").as_slice(), 128),
    ] {
        let (w, h, p) = yarix_webp::decode(file, 120 * 88).unwrap();
        assert_eq!((w, h), (120, 88));
        for pixel in p.chunks_exact(4) {
            assert!(
                pixel[0] > 230 && pixel[1] < 25 && pixel[2] < 25 && pixel[3] == alpha,
                "{pixel:?}"
            );
        }
        assert!(yarix_webp::decode(file, 120 * 88 - 1).is_none());
        assert!(yarix_webp::decode(&file[..file.len() / 2], 120 * 88).is_none());
    }
}
