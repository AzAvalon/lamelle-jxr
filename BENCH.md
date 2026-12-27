# Benchmarks

This page shows how fast lamelle-jxr decodes JPEG XR files, compared with jxr 0.5.3 (the crates it
derives from), petunia-jpeg-xr, openreadout-jpegxr (lamelle's decoder today) and jxrlib, the
reference C library. The numbers come from one run on dedicated AWS EC2 machines, on the code of
version 0.1.0 before its release. They are the reference that this page keeps.

The full table, one line per measured cell, is
[bench/results/aws/cells.tsv](bench/results/aws/cells.tsv). The benchmark also runs on GitHub's
runners on every push to `develop` (see [How to run it](#how-to-run-it)). Those machines are
shared and noisier, so their results are never compared with the numbers on this page.

## How we measured

- **Machines:** an AWS EC2 m6a.2xlarge (AMD EPYC 7R13, 8 vCPUs) for x86-64 and an m7g.2xlarge
  (Graviton3, 8 vCPUs) for arm64, on Linux. Nothing else ran on a machine during a run, and the
  run was pinned to one core whose SMT sibling stays idle.
- **Build:** the release profile (thin LTO), Rust 1.99.0, with the repository's flags
  (`.cargo/config.toml`). jxrlib is a source tree of 4creators/jxrlib, built by
  `bench/jxrlib/build.sh` with gcc -O2 and `-march=x86-64-v3` (x86-64) or `-mcpu=native` (arm64).
- **Decoders:** lamelle-jxr, which picks its kernels at run time, and the same capped at its
  scalar code (`LAMELLE_JXR_SIMD=scalar`). jxr 0.5.3 with its rayon pool held to one thread
  (`RAYON_NUM_THREADS=1`), petunia-jpeg-xr 0.1.2 and openreadout-jpegxr 0.4.0, each the latest release
  at the time of the run. jxrlib through `PKImageDecode::Copy`, as an external command.
- **Method:** every file of a corpus is in memory and is decoded into a buffer in the image's own
  pixel format. Each measurement runs in its own process: two warm-up passes, then 5 timed passes,
  and the median pass counts. A run makes 9 rounds, with the decoders in turn, and the result is
  the median of the rounds.
- **Corpora:** the JPEG XR subblocks of the OpenSlide Zeiss CZI test files (`zeiss-*`: 54 tiles of
  2056 x 2464, 58 of 1024 x 1024, 38 smaller ones, and the BGR48 slide preview), and `JxrEncApp`
  encodes of a tile of one of them (`syn-*`: sizes 256 to 2048, several qualities, overlap 0 and
  2, tiles, spatial mode, 4:2:0 and 4:2:2). [bench/corpus-jxr.tsv](bench/corpus-jxr.tsv) gives
  the SHA-256 of every file.
- **Pixels:** before timing, each decoder's pixels are compared with jxr's. lamelle-jxr gives
  jxr's pixels on every file at every scale, and jxrlib's at full size. petunia-jpeg-xr refuses the
  4:2:x files and some spatial-mode files, so its sets are timed on what it decodes.

## Results

Milliseconds per image, lower is better. In brackets: the speed against jxrlib on the same
machine.

### x86-64 (AMD EPYC 7R13), full size

| Corpus | lamelle-jxr | lamelle-jxr@scalar | jxr | petunia-jpeg-xr | openreadout-jpegxr | jxrlib | lamelle ÷ jxr | lamelle ÷ petunia |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| zeiss-2056 (54) | 53.21 (×1.94) | 111.19 (×0.93) | 64.27 (×1.60) | 68.25 (×1.51) | 144.11 (×0.72) | 103.12 (×1.00) | ×1.21 | ×1.28 |
| zeiss-1024 (58) | 11.92 (×1.83) | 23.86 (×0.91) | 14.26 (×1.53) | 13.29 (×1.64) | 29.99 (×0.73) | 21.75 (×1.00) | ×1.20 | ×1.12 |
| zeiss-small (38) | 4.24 (×2.02) | 10.23 (×0.84) | 5.80 (×1.48) | 4.30 (×2.00) | 12.93 (×0.66) | 8.58 (×1.00) | ×1.37 | ×1.01 |
| zeiss-bgr48 (1) | 26.91 (×1.43) | 30.86 (×1.24) | 27.62 (×1.39) | 34.13 (×1.12) | 42.70 (×0.90) | 38.36 (×1.00) | ×1.03 | ×1.27 |
| syn-gray8 (11) | 17.08 (×1.64) | 23.18 (×1.21) | 18.07 (×1.55) | 18.12 (×1.54) | 34.21 (×0.82) | 27.96 (×1.00) | ×1.06 | ×1.06 |
| syn-gray16 (11) | 20.72 (×1.55) | 26.80 (×1.20) | 21.33 (×1.51) | 24.67 (×1.30) | 38.24 (×0.84) | 32.19 (×1.00) | ×1.03 | ×1.19 |
| syn-rgb24 (11) | 35.20 (×1.60) | 54.10 (×1.04) | 39.19 (×1.44) | 40.12 (×1.41) | 70.32 (×0.80) | 56.43 (×1.00) | ×1.11 | ×1.14 |
| syn-rgb48 (11) | 59.88 (×1.48) | 78.25 (×1.13) | 62.13 (×1.43) | 73.16 (×1.21) | 101.88 (×0.87) | 88.78 (×1.00) | ×1.04 | ×1.22 |
| syn-chroma (4) | 19.94 (×1.59) | 27.98 (×1.13) | 22.71 (×1.40) | — | 41.31 (×0.77) | 31.69 (×1.00) | ×1.14 | — |

### x86-64, reduced scales (lamelle-jxr, jxr and jxrlib only)

| Corpus | scale | lamelle-jxr | jxr | jxrlib | lamelle ÷ jxrlib | lamelle ÷ jxr |
|---|---|---:|---:|---:|---:|---:|
| zeiss-2056 | 1/4 | 20.36 | 64.06 | 18.30 | ×0.90 | ×3.15 |
| zeiss-2056 | 1/16 | 3.32 | 41.99 | 4.39 | ×1.32 | ×12.66 |
| zeiss-1024 | 1/4 | 3.75 | 5.83 | 3.62 | ×0.97 | ×1.55 |
| zeiss-1024 | 1/16 | 0.62 | 2.07 | 0.83 | ×1.33 | ×3.33 |
| zeiss-small | 1/4 | 1.70 | 2.77 | 1.09 | ×0.64 | ×1.63 |
| zeiss-small | 1/16 | 0.52 | 3.64 | 0.40 | ×0.77 | ×6.98 |
| zeiss-bgr48 | 1/4 | 2.96 | 9.24 | 3.65 | ×1.23 | ×3.12 |
| zeiss-bgr48 | 1/16 | 0.44 | 1.31 | 0.67 | ×1.53 | ×2.98 |
| syn-gray8 | 1/4 | 2.49 | 3.43 | 2.64 | ×1.06 | ×1.38 |
| syn-gray8 | 1/16 | 0.50 | 1.18 | 0.53 | ×1.07 | ×2.39 |
| syn-gray16 | 1/4 | 2.59 | 3.46 | 2.77 | ×1.07 | ×1.33 |
| syn-gray16 | 1/16 | 0.50 | 1.25 | 0.53 | ×1.07 | ×2.51 |
| syn-rgb24 | 1/4 | 6.92 | 15.39 | 6.77 | ×0.98 | ×2.22 |
| syn-rgb24 | 1/16 | 1.25 | 5.33 | 1.21 | ×0.97 | ×4.26 |
| syn-rgb48 | 1/4 | 7.56 | 15.81 | 7.39 | ×0.98 | ×2.09 |
| syn-rgb48 | 1/16 | 1.29 | 5.37 | 1.24 | ×0.96 | ×4.15 |
| syn-chroma | 1/4 | 3.93 | 12.24 | 3.79 | ×0.96 | ×3.11 |
| syn-chroma | 1/16 | 1.22 | 8.73 | 0.66 | ×0.54 | ×7.13 |

### arm64 (Graviton3), full size

| Corpus | lamelle-jxr | lamelle-jxr@scalar | jxr | petunia-jpeg-xr | openreadout-jpegxr | jxrlib | lamelle ÷ jxr | lamelle ÷ petunia |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| zeiss-2056 (54) | 79.18 (×1.37) | 104.09 (×1.04) | 81.29 (×1.34) | 90.38 (×1.20) | 156.20 (×0.69) | 108.55 (×1.00) | ×1.03 | ×1.14 |
| zeiss-1024 (58) | 17.55 (×1.33) | 22.74 (×1.03) | 17.97 (×1.30) | 17.96 (×1.30) | 33.27 (×0.70) | 23.38 (×1.00) | ×1.02 | ×1.02 |
| zeiss-small (38) | 6.71 (×1.37) | 9.32 (×0.99) | 7.36 (×1.25) | 5.88 (×1.56) | 14.12 (×0.65) | 9.18 (×1.00) | ×1.10 | ×0.88 |
| zeiss-bgr48 (1) | 44.99 (×0.97) | 46.81 (×0.93) | 46.29 (×0.94) | 38.12 (×1.14) | 48.25 (×0.90) | 43.60 (×1.00) | ×1.03 | ×0.85 |
| syn-gray8 (11) | 26.20 (×1.24) | 29.06 (×1.12) | 26.90 (×1.21) | 23.09 (×1.41) | 39.85 (×0.82) | 32.61 (×1.00) | ×1.03 | ×0.88 |
| syn-gray16 (11) | 34.06 (×1.10) | 36.87 (×1.02) | 34.85 (×1.08) | 28.39 (×1.32) | 40.67 (×0.92) | 37.50 (×1.00) | ×1.02 | ×0.83 |
| syn-rgb24 (11) | 52.06 (×1.20) | 60.33 (×1.04) | 53.46 (×1.17) | 51.22 (×1.22) | 79.52 (×0.79) | 62.61 (×1.00) | ×1.03 | ×0.98 |
| syn-rgb48 (11) | 98.91 (×1.03) | 107.30 (×0.95) | 100.87 (×1.01) | 84.04 (×1.22) | 108.53 (×0.94) | 102.28 (×1.00) | ×1.02 | ×0.85 |
| syn-chroma (4) | 31.02 (×1.15) | 34.53 (×1.03) | 32.43 (×1.10) | — | 46.01 (×0.77) | 35.57 (×1.00) | ×1.05 | — |

### arm64, reduced scales

| Corpus | scale | lamelle-jxr | jxr | jxrlib | lamelle ÷ jxrlib | lamelle ÷ jxr |
|---|---|---:|---:|---:|---:|---:|
| zeiss-2056 | 1/4 | 23.73 | 52.29 | 20.47 | ×0.86 | ×2.20 |
| zeiss-2056 | 1/16 | 3.49 | 31.69 | 3.88 | ×1.11 | ×9.08 |
| zeiss-1024 | 1/4 | 4.37 | 6.23 | 3.82 | ×0.88 | ×1.43 |
| zeiss-1024 | 1/16 | 0.67 | 2.16 | 0.77 | ×1.16 | ×3.24 |
| zeiss-small | 1/4 | 2.04 | 2.98 | 1.17 | ×0.57 | ×1.46 |
| zeiss-small | 1/16 | 0.66 | 2.79 | 0.38 | ×0.57 | ×4.23 |
| zeiss-bgr48 | 1/4 | 3.31 | 7.24 | 3.89 | ×1.18 | ×2.19 |
| zeiss-bgr48 | 1/16 | 0.48 | 1.29 | 0.61 | ×1.27 | ×2.68 |
| syn-gray8 | 1/4 | 2.87 | 3.46 | 2.87 | ×1.00 | ×1.21 |
| syn-gray8 | 1/16 | 0.56 | 1.13 | 0.58 | ×1.04 | ×2.02 |
| syn-gray16 | 1/4 | 3.07 | 3.68 | 2.95 | ×0.96 | ×1.20 |
| syn-gray16 | 1/16 | 0.58 | 1.22 | 0.59 | ×1.01 | ×2.11 |
| syn-rgb24 | 1/4 | 8.09 | 13.07 | 7.41 | ×0.92 | ×1.62 |
| syn-rgb24 | 1/16 | 1.41 | 6.65 | 1.12 | ×0.80 | ×4.72 |
| syn-rgb48 | 1/4 | 8.83 | 11.40 | 7.88 | ×0.89 | ×1.29 |
| syn-rgb48 | 1/16 | 1.45 | 4.29 | 1.13 | ×0.78 | ×2.96 |
| syn-chroma | 1/4 | 4.67 | 9.94 | 4.32 | ×0.93 | ×2.13 |
| syn-chroma | 1/16 | 1.36 | 6.24 | 0.68 | ×0.50 | ×4.60 |

Reduced scales are jxr's filter, not jxrlib's: on the Zeiss tiles the two pictures differ by at
most 3 levels of 255. lamelle-jxr's 1/16 is DC-only and keeps no full-size buffer; it is slower
than jxrlib on the small Zeiss tiles and on images with overlap 2 (whose DC is filtered).

## Latest run: x86-64, arm64 and WebAssembly against every decoder

A later run on the same machines (3 rounds, so differences under about 5% are noise) measured the
code after the aarch64 work, with lamelle-jxr from `develop` beside it. The whole matrix, with the
bytes check of every cell, is [bench/results/aws/matrix.md](bench/results/aws/matrix.md). On x86-64
and WebAssembly, `develop` and the new code are the same speed; on aarch64, bgr48, gray16, rgb48,
chroma and gray8 decode 11% to 46% faster. lamelle-jxr's bytes equal jxr's in every cell.

lamelle-jxr is faster than jxr, petunia-jpeg-xr and openreadout-jpegxr in every cell except these:

| Platform | Corpus | Scale | Against | lamelle-jxr | Competitor | Ratio |
|---|---|---|---|---:|---:|---:|
| x86-64 | syn-chroma | 1/16 | jxrlib | 1.01 ms | 0.66 ms | x0.66 |
| x86-64 | zeiss-small | 1/4 | jxrlib | 1.39 ms | 1.08 ms | x0.77 |
| arm64 | syn-chroma | 1/16 | jxrlib | 1.10 ms | 0.67 ms | x0.62 |
| arm64 | zeiss-small | 1/4 | jxrlib | 1.55 ms | 1.17 ms | x0.75 |
| arm64 | zeiss-small | full | petunia-jpeg-xr | 6.46 ms | 5.83 ms | x0.90 |
| WebAssembly (simd128) | zeiss-small | full | petunia-jpeg-xr | 7.54 ms | 6.99 ms | x0.93 |

The cells within noise (x0.95 to x0.97 against jxrlib at 1/4 on the large Zeiss tiles) are left
out. These gaps are on small images and at reduced scales; they are the next thing to improve.

## How to run it

`make pull-corpus` downloads the corpora (it needs read access to the bucket, `R2_BUCKET` and the
`AWS_*` variables). `make bench` then runs the benchmark; with `JXRLIB_DIR` set to a jxrlib source
tree, it also builds and times jxrlib; `make bench-wasm` runs the decoders built for WebAssembly under
Node.js 24 (lamelle-jxr with simd128, with relaxed-simd and without SIMD, jxr, petunia-jpeg-xr and
openreadout-jpegxr; jxrlib is C and is not built for wasm32). [bench/README.md](bench/README.md)
explains the options. On GitHub, `.github/workflows/bench.yml` runs them on every push to `develop`
and on every release; the results are in each run's job summary and artifacts, and on the
[benchmark site](https://azavalon.github.io/lamelle-jxr/).
