//! The working memory a decoder keeps: bounded by `Limits::max_retained`, freed by `shrink`,
//! and without effect on the pixels of the next decode.
#![allow(clippy::unwrap_used)]

mod common;

use common::{decode, goldens};
use lamelle_jxr::{DecodeOptions, Decoder, Limits};

fn options(max_retained: u64) -> DecodeOptions {
    DecodeOptions {
        limits: Limits {
            max_retained,
            ..Limits::default()
        },
        ..DecodeOptions::default()
    }
}

/// The largest fixture, by its coded size.
fn largest() -> Vec<u8> {
    goldens()
        .into_iter()
        .max_by_key(|(_, data, _)| data.len())
        .unwrap()
        .1
}

#[test]
fn a_decode_over_the_cap_keeps_nothing() {
    let data = largest();
    let mut decoder = Decoder::new();
    decode(&mut decoder, &data, &options(u64::MAX), 0).unwrap();
    let kept = decoder.retained_bytes();
    assert!(kept > 0, "the default keeps the working memory");
    decode(&mut decoder, &data, &options(kept as u64 - 1), 0).unwrap();
    assert_eq!(decoder.retained_bytes(), 0);
    // at the cap exactly, it is kept
    decode(&mut decoder, &data, &options(u64::MAX), 0).unwrap();
    decode(&mut decoder, &data, &options(kept as u64), 0).unwrap();
    assert_eq!(decoder.retained_bytes(), kept);
    decode(&mut decoder, &data, &options(0), 0).unwrap();
    assert_eq!(decoder.retained_bytes(), 0);
}

#[test]
fn a_failed_decode_keeps_nothing() {
    let data = largest();
    let mut decoder = Decoder::new();
    decode(&mut decoder, &data, &options(u64::MAX), 0).unwrap();
    assert!(decoder.retained_bytes() > 0);
    let truncated = &data[..data.len() * 2 / 3];
    let options = options(u64::MAX);
    let size = decoder.output_size(&data, &options).unwrap();
    let mut out = vec![0u8; size.width as usize * size.height as usize * size.channels * 2];
    let failed = decoder.decode_into(
        truncated,
        &options,
        &mut out,
        size.width as usize * size.channels,
    );
    assert!(failed.is_err());
    assert_eq!(decoder.retained_bytes(), 0);
}

#[test]
fn shrink_frees_and_the_next_decode_is_the_same() {
    for (name, data, hash) in goldens() {
        let mut decoder = Decoder::new();
        let options = options(u64::MAX);
        let first = decode(&mut decoder, &data, &options, 0).unwrap();
        assert_eq!(common::fnv1a64(&first), hash, "{name}");
        decoder.shrink();
        assert_eq!(decoder.retained_bytes(), 0, "{name}");
        let again = decode(&mut decoder, &data, &options, 0).unwrap();
        assert_eq!(again, first, "{name}: after shrink");
    }
}
