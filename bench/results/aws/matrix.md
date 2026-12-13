# lamelle-jxr full matrix: PR #3 (f314c47) vs develop (6103175)

Sandbox: x86-64 AMD EPYC 7R13 (m6a.2xlarge), arm64 Graviton3 (m7g.2xlarge), wasm32 = Node 24.23 on the x86 pod. One pinned core, competitors in the same pod, 3 alternating rounds x 5 passes (owner cut from 7), median of rounds. **Only 3 rounds: ratios within ~5% are noise.** Rust 1.99.1, repo flags. Times are ms per image (all files of the corpus, per BENCH.md). Ratios = competitor ms / lamelle(PR) ms: x<1 (marked *) means lamelle(PR) is slower. PR÷dev: develop ms / PR ms (>1 = PR faster). Competitors were run in the PR-tree runs; develop rows ran lamelle only. Parity is each decoder's pixels vs jxr 0.5.3 (cell text as reported by the bench; "same" = byte identical). jxrlib is C: native only, scales 1, 1/4, 1/16 (only jxr/jxrlib/lamelle decode reduced scales).


## x86-64

| corpus | scale | lamelle-jxr PR | lamelle-jxr dev | jxr | petunia-jpeg-xr | openreadout-jpegxr | jxrlib | PR÷jxr | PR÷petunia-jpeg-xr | PR÷openreadout-jpegxr | PR÷jxrlib | PR÷dev | parity (lamelle / others) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| zeiss-2056 (54) | full | 52.02 | 53.07 | 63.94 | 67.00 | 143.64 | 102.67 | 1.23 | 1.29 | 2.76 | 1.97 | 1.02 | same / others same |
| zeiss-2056 (54) | 1/4 | 18.74 | 18.81 | 61.72 | — | — | 18.19 | 3.29 | — | — | 0.97* | 1.00 | same / jxrlib:54 differ from jxr |
| zeiss-2056 (54) | 1/16 | 3.27 | 3.31 | 40.35 | — | — | 4.32 | 12.34 | — | — | 1.32 | 1.01 | same / jxrlib:54 differ from jxr |
| zeiss-1024 (58) | full | 11.69 | 11.84 | 13.93 | 12.28 | 30.03 | 21.69 | 1.19 | 1.05 | 2.57 | 1.86 | 1.01 | same / others same |
| zeiss-1024 (58) | 1/4 | 3.58 | 3.59 | 5.40 | — | — | 3.63 | 1.51 | — | — | 1.01 | 1.00 | same / jxrlib:58 differ from jxr |
| zeiss-1024 (58) | 1/16 | 0.62 | 0.62 | 1.95 | — | — | 0.83 | 3.13 | — | — | 1.33 | 1.00 | same / jxrlib:58 differ from jxr |
| zeiss-small (38) | full | 4.11 | 4.24 | 5.71 | 4.25 | 12.99 | 8.63 | 1.39 | 1.03 | 3.16 | 2.10 | 1.03 | same / others same |
| zeiss-small (38) | 1/4 | 1.39 | 1.40 | 2.78 | — | — | 1.08 | 2.00 | — | — | 0.77* | 1.01 | same / jxrlib:38 differ from jxr |
| zeiss-small (38) | 1/16 | 0.31 | 0.31 | 3.42 | — | — | 0.39 | 11.16 | — | — | 1.29 | 1.00 | same / jxrlib:38 differ from jxr |
| zeiss-bgr48 (1) | full | 26.34 | 26.29 | 26.95 | 32.38 | 42.41 | 38.04 | 1.02 | 1.23 | 1.61 | 1.44 | 1.00 | same / others same |
| zeiss-bgr48 (1) | 1/4 | 3.01 | 2.96 | 8.54 | — | — | 3.61 | 2.84 | — | — | 1.20 | 0.99 | same / jxrlib:1 differ from jxr |
| zeiss-bgr48 (1) | 1/16 | 0.44 | 0.45 | 1.22 | — | — | 0.67 | 2.78 | — | — | 1.51 | 1.01 | same / jxrlib:1 differ from jxr |
| syn-gray8 (11) | full | 17.06 | 16.70 | 17.94 | 18.02 | 34.13 | 27.73 | 1.05 | 1.06 | 2.00 | 1.63 | 0.98 | same / petunia:0 differ (max byte diff 0), 3 refused |
| syn-gray8 (11) | 1/4 | 2.26 | 2.27 | 3.23 | — | — | 2.66 | 1.43 | — | — | 1.17 | 1.00 | same / jxrlib:11 differ from jxr |
| syn-gray8 (11) | 1/16 | 0.43 | 0.44 | 1.08 | — | — | 0.52 | 2.50 | — | — | 1.22 | 1.01 | same / jxrlib:11 differ from jxr |
| syn-gray16 (11) | full | 20.31 | 20.23 | 21.00 | 24.34 | 38.08 | 31.99 | 1.03 | 1.20 | 1.88 | 1.58 | 1.00 | same / petunia:0 differ (max byte diff 0), 3 refused |
| syn-gray16 (11) | 1/4 | 2.39 | 2.38 | 3.31 | — | — | 2.77 | 1.38 | — | — | 1.16 | 1.00 | same / jxrlib:11 differ from jxr |
| syn-gray16 (11) | 1/16 | 0.44 | 0.44 | 1.20 | — | — | 0.54 | 2.72 | — | — | 1.23 | 1.01 | same / jxrlib:11 differ from jxr |
| syn-rgb24 (11) | full | 35.02 | 34.68 | 38.64 | 38.74 | 70.40 | 56.24 | 1.10 | 1.11 | 2.01 | 1.61 | 0.99 | same / petunia:0 differ (max byte diff 0), 3 refused |
| syn-rgb24 (11) | 1/4 | 6.25 | 6.21 | 11.15 | — | — | 6.63 | 1.78 | — | — | 1.06 | 0.99 | same / jxrlib:11 differ from jxr |
| syn-rgb24 (11) | 1/16 | 1.03 | 1.06 | 5.08 | — | — | 1.22 | 4.91 | — | — | 1.18 | 1.02 | same / jxrlib:11 differ from jxr |
| syn-rgb48 (11) | full | 58.59 | 58.76 | 60.94 | 71.54 | 101.24 | 88.27 | 1.04 | 1.22 | 1.73 | 1.51 | 1.00 | same / petunia:0 differ (max byte diff 0), 3 refused |
| syn-rgb48 (11) | 1/4 | 6.74 | 6.73 | 15.31 | — | — | 7.16 | 2.27 | — | — | 1.06 | 1.00 | same / jxrlib:11 differ from jxr |
| syn-rgb48 (11) | 1/16 | 1.06 | 1.07 | 5.00 | — | — | 1.22 | 4.71 | — | — | 1.15 | 1.00 | same / jxrlib:11 differ from jxr |
| syn-chroma (4) | full | 19.38 | 19.14 | 22.22 | nan | 41.70 | 31.50 | 1.15 | nan | 2.15 | 1.63 | 0.99 | same / petunia:0 differ (max byte diff 0), 4 refused |
| syn-chroma (4) | 1/4 | 3.47 | 3.43 | 11.37 | — | — | 3.76 | 3.28 | — | — | 1.08 | 0.99 | same / jxrlib:4 differ from jxr |
| syn-chroma (4) | 1/16 | 1.01 | 1.01 | 8.20 | — | — | 0.66 | 8.15 | — | — | 0.66* | 1.01 | same / jxrlib:4 differ from jxr |

lamelle-jxr@scalar (PR, full size, ms): zeiss-2056 110.27, zeiss-1024 23.47, zeiss-small 10.10, zeiss-bgr48 30.29, syn-gray8 23.42, syn-gray16 26.22, syn-rgb24 53.67, syn-rgb48 76.98, syn-chroma 27.36


## arm64

| corpus | scale | lamelle-jxr PR | lamelle-jxr dev | jxr | petunia-jpeg-xr | openreadout-jpegxr | jxrlib | PR÷jxr | PR÷petunia-jpeg-xr | PR÷openreadout-jpegxr | PR÷jxrlib | PR÷dev | parity (lamelle / others) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| zeiss-2056 (54) | full | 77.40 | 78.38 | 80.93 | 89.93 | 154.86 | 107.93 | 1.05 | 1.16 | 2.00 | 1.39 | 1.01 | same / others same |
| zeiss-2056 (54) | 1/4 | 21.14 | 20.89 | 51.26 | — | — | 20.43 | 2.42 | — | — | 0.97* | 0.99 | same / jxrlib:54 differ from jxr |
| zeiss-2056 (54) | 1/16 | 3.41 | 3.41 | 30.27 | — | — | 3.92 | 8.88 | — | — | 1.15 | 1.00 | same / jxrlib:54 differ from jxr |
| zeiss-1024 (58) | full | 17.10 | 17.48 | 17.94 | 17.53 | 32.77 | 23.40 | 1.05 | 1.03 | 1.92 | 1.37 | 1.02 | same / others same |
| zeiss-1024 (58) | 1/4 | 4.00 | 3.94 | 6.17 | — | — | 3.80 | 1.54 | — | — | 0.95* | 0.98 | same / jxrlib:58 differ from jxr |
| zeiss-1024 (58) | 1/16 | 0.66 | 0.66 | 2.14 | — | — | 0.77 | 3.24 | — | — | 1.17 | 1.00 | same / jxrlib:58 differ from jxr |
| zeiss-small (38) | full | 6.46 | 6.65 | 7.30 | 5.83 | 13.97 | 9.12 | 1.13 | 0.90* | 2.16 | 1.41 | 1.03 | same / others same |
| zeiss-small (38) | 1/4 | 1.55 | 1.53 | 3.13 | — | — | 1.17 | 2.02 | — | — | 0.75* | 0.98 | same / jxrlib:38 differ from jxr |
| zeiss-small (38) | 1/16 | 0.33 | 0.32 | 2.59 | — | — | 0.38 | 7.95 | — | — | 1.15 | 1.00 | same / jxrlib:38 differ from jxr |
| zeiss-bgr48 (1) | full | 30.89 | 45.12 | 46.35 | 37.58 | 48.63 | 43.48 | 1.50 | 1.22 | 1.57 | 1.41 | 1.46 | same / others same |
| zeiss-bgr48 (1) | 1/4 | 3.39 | 3.32 | 6.85 | — | — | 3.87 | 2.02 | — | — | 1.14 | 0.98 | same / jxrlib:1 differ from jxr |
| zeiss-bgr48 (1) | 1/16 | 0.49 | 0.48 | 1.30 | — | — | 0.61 | 2.67 | — | — | 1.25 | 0.99 | same / jxrlib:1 differ from jxr |
| syn-gray8 (11) | full | 22.21 | 26.23 | 26.78 | 23.01 | 39.77 | 32.68 | 1.21 | 1.04 | 1.79 | 1.47 | 1.18 | same / petunia:0 differ (max byte diff 0), 3 refused |
| syn-gray8 (11) | 1/4 | 2.57 | 2.53 | 3.43 | — | — | 2.87 | 1.34 | — | — | 1.12 | 0.98 | same / jxrlib:11 differ from jxr |
| syn-gray8 (11) | 1/16 | 0.48 | 0.47 | 1.18 | — | — | 0.58 | 2.44 | — | — | 1.20 | 0.98 | same / jxrlib:11 differ from jxr |
| syn-gray16 (11) | full | 26.37 | 34.13 | 34.84 | 28.13 | 40.64 | 37.37 | 1.32 | 1.07 | 1.54 | 1.42 | 1.29 | same / petunia:0 differ (max byte diff 0), 3 refused |
| syn-gray16 (11) | 1/4 | 2.71 | 2.69 | 3.68 | — | — | 2.95 | 1.35 | — | — | 1.09 | 0.99 | same / jxrlib:11 differ from jxr |
| syn-gray16 (11) | 1/16 | 0.50 | 0.49 | 1.21 | — | — | 0.59 | 2.42 | — | — | 1.18 | 0.98 | same / jxrlib:11 differ from jxr |
| syn-rgb24 (11) | full | 46.76 | 51.96 | 53.19 | 50.89 | 79.13 | 62.49 | 1.14 | 1.09 | 1.69 | 1.34 | 1.11 | same / petunia:0 differ (max byte diff 0), 3 refused |
| syn-rgb24 (11) | 1/4 | 7.06 | 6.99 | 10.72 | — | — | 7.40 | 1.52 | — | — | 1.05 | 0.99 | same / jxrlib:11 differ from jxr |
| syn-rgb24 (11) | 1/16 | 1.09 | 1.08 | 4.18 | — | — | 1.12 | 3.83 | — | — | 1.03 | 0.99 | same / jxrlib:11 differ from jxr |
| syn-rgb48 (11) | full | 77.02 | 99.10 | 100.83 | 83.85 | 107.31 | 102.21 | 1.31 | 1.09 | 1.39 | 1.33 | 1.29 | same / petunia:0 differ (max byte diff 0), 3 refused |
| syn-rgb48 (11) | 1/4 | 7.66 | 7.56 | 11.28 | — | — | 7.88 | 1.47 | — | — | 1.03 | 0.99 | same / jxrlib:11 differ from jxr |
| syn-rgb48 (11) | 1/16 | 1.11 | 1.11 | 3.35 | — | — | 1.12 | 3.01 | — | — | 1.01 | 1.00 | same / jxrlib:11 differ from jxr |
| syn-chroma (4) | full | 24.86 | 30.63 | 32.31 | nan | 45.87 | 35.57 | 1.30 | nan | 1.85 | 1.43 | 1.23 | same / petunia:0 differ (max byte diff 0), 4 refused |
| syn-chroma (4) | 1/4 | 4.02 | 3.94 | 9.44 | — | — | 4.31 | 2.35 | — | — | 1.07 | 0.98 | same / jxrlib:4 differ from jxr |
| syn-chroma (4) | 1/16 | 1.10 | 1.06 | 5.78 | — | — | 0.67 | 5.27 | — | — | 0.62* | 0.96 | same / jxrlib:4 differ from jxr |

lamelle-jxr@scalar (PR, full size, ms): zeiss-2056 104.52, zeiss-1024 22.72, zeiss-small 9.26, zeiss-bgr48 32.78, syn-gray8 25.23, syn-gray16 29.27, syn-rgb24 55.57, syn-rgb48 86.00, syn-chroma 28.57


## wasm32 (Node 24, x86 pod)

| corpus | scale | lamelle-jxr@simd PR | lamelle-jxr@simd dev | lamelle-jxr@relaxed PR | lamelle-jxr@relaxed dev | jxr | petunia-jpeg-xr | openreadout-jpegxr | PR÷jxr | PR÷petunia-jpeg-xr | PR÷openreadout-jpegxr | PR÷dev | parity (lamelle / others) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| zeiss-2056 (54) | full | 88.84 | 88.89 | 88.83 | 89.16 | 92.81 | 109.59 | 225.01 | 1.04 | 1.23 | 2.53 | 1.00 | same / others same |
| zeiss-2056 (54) | 1/4 | 26.68 | 26.63 | 26.53 | 26.56 | 40.35 | — | — | 1.51 | — | — | 1.00 | same / others same |
| zeiss-2056 (54) | 1/16 | 4.46 | 4.44 | 4.46 | 4.47 | 11.58 | — | — | 2.60 | — | — | 1.00 | same / others same |
| zeiss-1024 (58) | full | 19.60 | 19.80 | 19.59 | 19.81 | 20.54 | 20.87 | 47.64 | 1.05 | 1.06 | 2.43 | 1.01 | same / others same |
| zeiss-1024 (58) | 1/4 | 5.13 | 5.13 | 5.14 | 5.15 | 7.24 | — | — | 1.41 | — | — | 1.00 | same / others same |
| zeiss-1024 (58) | 1/16 | 0.96 | 0.96 | 0.95 | 0.96 | 2.33 | — | — | 2.43 | — | — | 1.00 | same / others same |
| zeiss-small (38) | full | 7.54 | 7.59 | 7.54 | 7.58 | 8.11 | 6.99 | 20.34 | 1.08 | 0.93* | 2.70 | 1.01 | same / others same |
| zeiss-small (38) | 1/4 | 2.08 | 2.10 | 2.09 | 2.10 | 3.56 | — | — | 1.72 | — | — | 1.01 | same / others same |
| zeiss-small (38) | 1/16 | 0.53 | 0.54 | 0.53 | 0.53 | 1.59 | — | — | 2.97 | — | — | 1.01 | same / others same |
| zeiss-bgr48 (1) | full | 37.47 | 40.02 | 37.08 | 40.23 | 39.86 | 47.18 | 70.17 | 1.06 | 1.26 | 1.87 | 1.07 | same / others same |
| zeiss-bgr48 (1) | 1/4 | 4.46 | 4.35 | 4.36 | 5.80 | 5.96 | — | — | 1.33 | — | — | 0.98 | same / others same |
| zeiss-bgr48 (1) | 1/16 | 0.74 | 0.92 | 0.76 | 0.78 | 1.75 | — | — | 2.35 | — | — | 1.25 | same / others same |
| syn-gray8 (11) | full | 24.38 | 25.36 | 24.24 | 25.19 | 25.62 | 28.09 | 56.05 | 1.05 | 1.15 | 2.30 | 1.04 | same / petunia:3 differ from jxr |
| syn-gray8 (11) | 1/4 | 3.25 | 3.24 | 3.24 | 3.23 | 4.19 | — | — | 1.29 | — | — | 1.00 | same / others same |
| syn-gray8 (11) | 1/16 | 0.63 | 0.67 | 0.63 | 0.63 | 1.28 | — | — | 2.03 | — | — | 1.05 | same / others same |
| syn-gray16 (11) | full | 28.80 | 30.89 | 28.81 | 30.80 | 31.86 | 34.51 | 61.71 | 1.11 | 1.20 | 2.14 | 1.07 | same / petunia:3 differ from jxr |
| syn-gray16 (11) | 1/4 | 3.42 | 3.42 | 3.43 | 3.43 | 4.30 | — | — | 1.26 | — | — | 1.00 | same / others same |
| syn-gray16 (11) | 1/16 | 0.64 | 0.65 | 0.68 | 0.64 | 1.32 | — | — | 2.05 | — | — | 1.01 | same / others same |
| syn-rgb24 (11) | full | 54.06 | 55.32 | 53.92 | 55.57 | 56.05 | 61.10 | 112.89 | 1.04 | 1.13 | 2.09 | 1.02 | same / petunia:3 differ from jxr |
| syn-rgb24 (11) | 1/4 | 9.00 | 9.00 | 8.96 | 8.93 | 12.38 | — | — | 1.38 | — | — | 1.00 | same / others same |
| syn-rgb24 (11) | 1/16 | 1.42 | 1.43 | 1.41 | 1.42 | 3.66 | — | — | 2.58 | — | — | 1.01 | same / others same |
| syn-rgb48 (11) | full | 84.87 | 90.17 | 84.57 | 90.54 | 90.84 | 102.56 | 166.00 | 1.07 | 1.21 | 1.96 | 1.06 | same / petunia:3 differ from jxr |
| syn-rgb48 (11) | 1/4 | 9.52 | 9.57 | 9.58 | 9.55 | 12.82 | — | — | 1.35 | — | — | 1.00 | same / others same |
| syn-rgb48 (11) | 1/16 | 1.44 | 1.44 | 1.43 | 1.43 | 3.54 | — | — | 2.46 | — | — | 1.00 | same / others same |
| syn-chroma (4) | full | 30.52 | 32.11 | 30.40 | 31.89 | 32.83 | nan | 65.77 | 1.08 | nan | 2.16 | 1.05 | same / petunia:4 differ from jxr |
| syn-chroma (4) | 1/4 | 5.18 | 5.31 | 5.30 | 5.23 | 6.88 | — | — | 1.33 | — | — | 1.03 | same / others same |
| syn-chroma (4) | 1/16 | 1.50 | 1.47 | 1.47 | 1.50 | 2.81 | — | — | 1.87 | — | — | 0.98 | same / others same |

## Cells where lamelle-jxr(PR) is slower than a competitor (worst first; wasm = simd128 build)


### x86-64 (3 cells)

| ratio | corpus | scale | competitor | lamelle ms | competitor ms |
|---|---|---|---|---|---|
| 0.66 | syn-chroma | 1/16 | jxrlib | 1.01 | 0.66 |
| 0.77 | zeiss-small | 1/4 | jxrlib | 1.39 | 1.08 |
| 0.97 | zeiss-2056 | 1/4 | jxrlib | 18.74 | 18.19 |

### arm64 (5 cells)

| ratio | corpus | scale | competitor | lamelle ms | competitor ms |
|---|---|---|---|---|---|
| 0.62 | syn-chroma | 1/16 | jxrlib | 1.10 | 0.67 |
| 0.75 | zeiss-small | 1/4 | jxrlib | 1.55 | 1.17 |
| 0.90 | zeiss-small | full | petunia-jpeg-xr | 6.46 | 5.83 |
| 0.95 | zeiss-1024 | 1/4 | jxrlib | 4.00 | 3.80 |
| 0.97 | zeiss-2056 | 1/4 | jxrlib | 21.14 | 20.43 |

### wasm32 (Node 24, x86 pod) (1 cells)

| ratio | corpus | scale | competitor | lamelle ms | competitor ms |
|---|---|---|---|---|---|
| 0.93 | zeiss-small | full | petunia-jpeg-xr | 7.54 | 6.99 |
