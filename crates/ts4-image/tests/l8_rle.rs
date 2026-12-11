#![cfg(game_fixtures)]
//! L8 RLE2 variant (EP04 pet pelt mask), real sample.
#[test]
fn decodes_l8_rle2_pelt_mask() {
    let bytes = include_bytes!("data/rle2_l8_pelt.bin");
    assert_eq!(ts4_image::detect(bytes), Some(ts4_image::TextureFormat::Rle2));
    let img = ts4_image::decode(bytes).unwrap();
    assert_eq!((img.width, img.height), (2048, 1024));
    // mip 0: each block row is 496 full blocks (op 2) then 16 zero blocks (op 0).
    assert_eq!(img.pixel(0, 0), [255, 255, 255, 255]);
    assert_eq!(img.pixel(2040, 0), [0, 0, 0, 255]);
    assert_eq!(img.pixel(100, 500), [255, 255, 255, 255]);
}
