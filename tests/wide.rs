//! `decode_into_u16` gives the samples in the image's own range: an 8-bit image gives the samples
//! of `decode_into`, widened; a deeper one is refused by `decode_into`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::goldens;
use lamelle_jxr::{DecodeOptions, Decoder, Error, Limits, PixelFormat, Region, SampleType, Scale};

const FORMATS: [PixelFormat; 7] = [
    PixelFormat::Native,
    PixelFormat::Gray,
    PixelFormat::GrayAlpha,
    PixelFormat::Rgb,
    PixelFormat::Bgr,
    PixelFormat::Rgba,
    PixelFormat::Bgra,
];

#[test]
fn eight_bits_through_u16_are_the_widened_u8() {
    let mut decoder = Decoder::new();
    let mut compared = 0;
    for (name, data, _) in goldens() {
        if decoder.read_header(&data).unwrap().sample != SampleType::U8 {
            continue;
        }
        for format in FORMATS {
            for scale in [Scale::Full, Scale::Quarter, Scale::Sixteenth] {
                for region in [
                    None,
                    Some(Region {
                        x: 5,
                        y: 3,
                        width: 17,
                        height: 21,
                    }),
                ] {
                    let options = DecodeOptions {
                        format,
                        scale,
                        region,
                        ..DecodeOptions::default()
                    };
                    let Ok(size) = decoder.output_size(&data, &options) else {
                        continue;
                    };
                    let row = size.width as usize * size.channels;
                    for pad in [0, 5] {
                        let stride = row + pad;
                        let len = (size.height as usize - 1) * stride + row;
                        let mut narrow = vec![0xab_u8; len];
                        let mut wide = vec![0xabcd_u16; len];
                        let a = decoder.decode_into(&data, &options, &mut narrow, stride);
                        let b = decoder.decode_into_u16(&data, &options, &mut wide, stride);
                        assert_eq!(a, b, "{name} {format:?} {scale:?}");
                        if a.is_err() {
                            continue;
                        }
                        compared += 1;
                        for (n, w) in narrow.chunks(stride).zip(wide.chunks(stride)) {
                            let (n, pad_n) = n.split_at(row.min(n.len()));
                            let (w, pad_w) = w.split_at(row.min(w.len()));
                            assert!(
                                n.iter().zip(w).all(|(&n, &w)| u16::from(n) == w),
                                "{name} {format:?} {scale:?} {region:?}"
                            );
                            assert!(pad_n.iter().all(|&it| it == 0xab));
                            assert!(pad_w.iter().all(|&it| it == 0xabcd), "padding written");
                        }
                    }
                }
            }
        }
    }
    assert!(compared > 100, "{compared} decodes compared");
}

#[test]
fn deep_images_stay_in_their_range_and_u8_refuses_them() {
    let mut decoder = Decoder::new();
    let mut seen = 0;
    for (name, data, _) in goldens() {
        let header = decoder.read_header(&data).unwrap();
        if header.sample != SampleType::U16 {
            continue;
        }
        assert_eq!(header.bits_per_sample, 16, "{name}");
        let options = DecodeOptions::default();
        let size = decoder.output_size(&data, &options).unwrap();
        let len = size.width as usize * size.channels * size.height as usize;
        let mut narrow = vec![0_u8; len];
        assert_eq!(
            decoder.decode_into(
                &data,
                &options,
                &mut narrow,
                size.width as usize * size.channels
            ),
            Err(Error::InvalidRequest),
            "{name}"
        );
        let mut wide = vec![0_u16; len];
        decoder
            .decode_into_u16(
                &data,
                &options,
                &mut wide,
                size.width as usize * size.channels,
            )
            .unwrap();
        // a 16-bit image goes from 0 to 65535, not scaled further
        assert!(wide.iter().any(|&it| it > 255), "{name}");
        seen += 1;
    }
    assert!(seen > 0);
}

#[test]
fn widening_keeps_nothing_over_the_cap() {
    let (_, data, _) = goldens()
        .into_iter()
        .find(|(_, data, _)| Decoder::new().read_header(data).unwrap().sample == SampleType::U8)
        .unwrap();
    let mut decoder = Decoder::new();
    let options = DecodeOptions::default();
    let size = decoder.output_size(&data, &options).unwrap();
    let row = size.width as usize * size.channels;
    let mut wide = vec![0_u16; row * size.height as usize];
    decoder
        .decode_into_u16(&data, &options, &mut wide, row)
        .unwrap();
    assert!(decoder.retained_bytes() >= row * size.height as usize);
    let capped = DecodeOptions {
        limits: Limits {
            max_retained: 0,
            ..Limits::default()
        },
        ..DecodeOptions::default()
    };
    decoder
        .decode_into_u16(&data, &capped, &mut wide, row)
        .unwrap();
    assert_eq!(decoder.retained_bytes(), 0);
}
