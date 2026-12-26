# lamelle-jxr

[![CI](https://github.com/AzAvalon/lamelle-jxr/actions/workflows/ci.yml/badge.svg?branch=develop)](https://github.com/AzAvalon/lamelle-jxr/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

lamelle-jxr is a JPEG XR (ITU-T T.832) decoder written in Rust. It is made for the tiles of
whole-slide images, such as the subblocks of Zeiss CZI files, as
[lamelle](https://github.com/AzAvalon/lamelle) reads them. It derives from the decode path of the
[jxr](https://github.com/frames-sg/jxr) crates 0.5.3 and gives the same pixels, which are
jxrlib's at full size.

```no_run
use lamelle_jxr::{DecodeOptions, Decoder, Scale};

fn thumbnail(tile: &[u8]) -> lamelle_jxr::Result<Vec<u8>> {
    let mut decoder = Decoder::new();
    let options = DecodeOptions { scale: Scale::Sixteenth, ..DecodeOptions::default() };
    let size = decoder.output_size(tile, &options)?;
    let stride = size.width as usize * size.channels;
    let mut pixels = vec![0; stride * size.height as usize];
    decoder.decode_into(tile, &options, &mut pixels, stride)?;
    Ok(pixels)
}
```

## What it reads

It reads gray, RGB and BGR images of 8 and 16 bits, with or without alpha (interleaved or
planar), with any chroma sampling, overlap 0, 1 or 2, in spatial or frequency mode, tiled or not.
Other pixel formats (1-bit, fixed point, half, float, packed RGB, RGBE, YUV output, CMYK,
n-component) are refused with `Error::Unsupported`, and `read_header` reports them as
`SampleType::Other`.

- `read_header` gives the size, pixel format, sample type, alpha, tiling, overlap and bitstream
  mode without decoding anything.
- `Decoder::decode_into` writes 8-bit samples (and refuses deeper images). `Decoder::decode_into_u16`
  writes `u16` samples of an image of any depth (BGR48, Gray16, RGBA64, and BGR24 too), in the
  image's own range: `b` bits give 0 to `2^b - 1`, not scaled to 16 bits. An 8-bit image comes out
  as `decode_into`'s samples widened, scales and regions included. Both write into your buffer,
  with a stride.
- `DecodeOptions::region` decodes a region. Reduced scales of 1/4 (DC and low-pass bands) and 1/16
  (DC band) read and keep only those bands, in frequency-mode streams. They are jxr's: a sample
  stands for a block or a macroblock. jxrlib's thumbnails use another filter, and on Zeiss tiles
  the two differ by at most 3 levels of 255.
- A `Decoder` keeps its working memory between decodes, up to `Limits::max_retained` (256 MiB by
  default): a decode that leaves more, or that fails, frees it. `Decoder::shrink` frees it on
  demand and `Decoder::retained_bytes` tells what is kept. It never starts a thread: tiles are
  independent, so you decode them in parallel with one `Decoder` per thread.
- Orientation is not applied: the pixels come in coded order.

## Untrusted input

`Limits` bound the pixels and the memory of a decode, checked from the headers before the decode
allocates for the image. Reading the headers takes memory in proportion to the input, not to what
the headers declare. Arithmetic is checked, and no input may make the decoder panic; fuzz targets
check it.

lamelle-jxr refuses what breaks the syntax, where jxrlib often decodes on. For example, a
coefficient whose bits run past the end of its tile packet ends in `Error::CorruptData`, as in jxr,
where jxrlib reads on into whatever follows the packet. A colour image coded as luma alone
(`INTERNAL_CLR_FMT` Y-only, jxrlib's `JxrEncApp -d 0`) is decoded as jxrlib decodes it.

## Features

| Feature | What it adds |
|---|---|
| `simd` (default) | The vector kernels: SSE2 and AVX2 on x86-64 (chosen at run time), NEON on aarch64, `simd128` on WebAssembly. `LAMELLE_JXR_SIMD=scalar` (or `sse2`) caps them; a level that the processor lacks changes nothing. This is the only code with `unsafe`: without the feature, the crate forbids `unsafe` and gives the same pixels, more slowly. |
| `avx512` | AVX-512 kernels besides those of `simd`, for the x86-64 processors that have it (Ice Lake, Zen 4 and later). Off by default. It gives the same pixels, a little faster on some images, and the processor is still checked at run time: the others keep AVX2. `LAMELLE_JXR_SIMD=avx2` caps it. |
| `fuzzing` | The entry points of the fuzz targets. They are not part of the API. |

## Speed

At full size, lamelle-jxr decodes 1.4 to 2.0 times as fast as jxrlib on an AWS x86-64 machine
(AMD EPYC), and about as fast to 1.4 times as fast on Graviton3. [BENCH.md](https://github.com/AzAvalon/lamelle-jxr/blob/develop/BENCH.md)
gives the numbers for both machines and how they were measured.

## Support

lamelle-jxr needs Rust 1.99 or later (edition 2024). CI tests it on Linux (x86-64 and aarch64)
and macOS (Apple silicon), on 32-bit x86, and on WebAssembly (`wasm32-wasip1`). Report a
vulnerability as [SECURITY.md](https://github.com/AzAvalon/lamelle-jxr/blob/develop/SECURITY.md)
explains, and read [CONTRIBUTING.md](https://github.com/AzAvalon/lamelle-jxr/blob/develop/CONTRIBUTING.md)
to build, test and send changes.

## License

lamelle-jxr is licensed under the MIT license or the Apache License, Version 2.0, at your option.
It derives from the jxr crates (MIT OR Apache-2.0), whose tables are transcribed from ITU-T T.832;
it includes no jxrlib code.
[NOTICE.md](https://github.com/AzAvalon/lamelle-jxr/blob/develop/NOTICE.md) gives the origins and
the licences that come with them. Unless you state otherwise, a contribution you submit is
licensed the same way, without any other terms.
