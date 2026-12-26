# Notice

This file records where the code of lamelle-jxr comes from, and the licences that come with it.

## Origin

lamelle-jxr is derived from the jxr crates 0.5.3 (JPEG XR in Rust):

- Origin: [frames-sg/jxr](https://github.com/frames-sg/jxr), the crates `jxr-native` 0.5.3,
  `jxr-core` 0.5.1 and `jxr-math` 0.2.1 as published on crates.io (`src/native`, `src/types`,
  `src/math`), with the `Rect` and back-end types of `j2k-core` 0.15.0 (MIT OR Apache-2.0).
- Licence: MIT OR Apache-2.0, "Copyright (c) 2026 JXR contributors". The texts are kept in
  [licenses/jxr-LICENSE-MIT](licenses/jxr-LICENSE-MIT) and
  [licenses/jxr-LICENSE-APACHE](licenses/jxr-LICENSE-APACHE), with jxr's
  [third-party notices](licenses/jxr-THIRD_PARTY_NOTICES.md): its tables are transcribed from
  ITU-T T.832, and it includes no jxrlib code.

## Changes from jxr

- Decode path only: the encoder, the analysis and Annex A writer, the GPU back-ends (Metal, CUDA),
  the batch API and the `j2k-core` dependency are removed.
- No thread pool: rayon is replaced by an executor that runs every task on the calling thread.
- The `fearless_simd` kernels (transform, overlap filter, 8-bit stores) are replaced by
  `core::arch` kernels (module `simd`, feature `simd`): SSE2, AVX2 (eight blocks a vector),
  AVX-512 (sixteen, feature `avx512`), NEON and WebAssembly `simd128`, chosen at run time and
  capped by `LAMELLE_JXR_SIMD`, plus a YUV to RGB/BGR 8-bit store.
- Reduced-resolution decodes keep the low bands of each macroblock only, not a full-size
  macroblock array. High-pass prediction is resolved when coefficients are stored, and
  reconstruction reads them in place.
- Entropy decoding reads each coefficient's symbols from the bit cache with one bound check, and
  zero-width refinements are skipped.
- Tile readers, writers and quantizer tables reuse their storage from tile to tile and band to
  band.
- A colour image coded as luma alone (`INTERNAL_CLR_FMT` Y-only) is decoded, as jxrlib does; jxr
  refused its container format. A damaged index table is reported as corrupt data, not as an
  internal error.
- A lamelle API on top (`read_header`, `Decoder::decode_into`, `decode_into_u16`, `Limits`).
