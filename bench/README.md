# `bench/`: lamelle-jxr against other JPEG XR decoders

This is a crate of the workspace (`lamelle-jxr-bench`) that is never published. It keeps the
libraries that lamelle-jxr is compared with out of the decoder's dependencies. It holds:

- the benchmark (`lamelle-jxr-bench run`);
- the list of the corpora with their SHA-256 (`corpus-jxr.tsv`);
- `jxrlib/`: a small C program that decodes with jxrlib, and `build.sh`, which builds it from a
  jxrlib source tree;
- the benchmark site and the script that builds it (`pages/` and `ci/`);
- the reference run of [BENCH.md](../BENCH.md), from dedicated machines (`results/`). It is never
  compared with the results of GitHub's runners: the site never shows it.

## The decoders

| Id | What |
|---|---|
| `lamelle-jxr` | this repository, with the vector kernels chosen at run time, AVX2 at best (`LAMELLE_JXR_SIMD=avx2`) |
| `lamelle-jxr@avx512` | the same with the AVX-512 kernels (feature `avx512`); in every run on a processor that lamelle-jxr uses them on; on another, a run that names it says that it is skipped |
| `lamelle-jxr@scalar` | the same, capped at the scalar code (`LAMELLE_JXR_SIMD=scalar`) |
| `jxr` | jxr 0.6, a later release of the crates lamelle-jxr derives from (0.5.3), with its rayon pool on one thread (the reference of the pixels) |
| `petunia-jpeg-xr` | petunia-jpeg-xr (MPL-2.0; a dependency of this crate only) |
| `openreadout-jpegxr` | openreadout-jpegxr, lamelle's JPEG XR decoder today |

The competitors are at their latest release on crates.io. Other builds join a run as external
commands, with `--external <id>=<command>`: jxrlib, or the bench binary built for WebAssembly. A
command takes `-reps <n> [-scale <s>] <files>` and prints `median_ms=<ms>` (and `files=<n>` when
it decodes only some of the files). With `-fnv [-scale <s>] <files>` it prints the FNV-1a 64 of
each file's pixels (`failed` for a file it does not decode), which the run compares with jxr's.
An external's id is `<lib>` or `<lib>@<variant>` (the row's `lib` and `variant`), and it is left
out of the reduced scales unless its library decodes them (lamelle-jxr, jxr, jxrlib).
`lamelle-jxr-bench external <decoder>` makes the bench binary itself such a command.

## How it measures

- Every decoder decodes each file of a corpus into a buffer in the image's own pixel format, at
  full size, 1/4 and 1/16 (`--scales`).
- All the files of a corpus are in memory. A measurement is a child process, with
  `RAYON_NUM_THREADS=1`: one untimed decode of each file (to keep those the decoder reads), two warm-up passes, then `--reps` timed passes. The child reports the
  median pass and its peak resident memory.
- A run makes `--rounds` rounds. In each round, every decoder is measured once, in an order that
  rotates. The result is the median of the rounds.
- Before timing, every decoder's pixels are compared with jxr's. lamelle-jxr must be
  byte-identical at every scale, or the run fails; the differences of the others are recorded.
- `make bench` pins the run to one core (`taskset`).

- A row's scenario names the scale and the processor family: `1/1 x86_64`, `1/4 aarch64`,
  `1/16 wasm32`.
  Its `cpu` is the processor, and `level` the instruction set that lamelle-jxr says it used.
  GitHub's processors change from run to run: some runs have rows of AVX-512, others do not. A
  pull request's report has a kernel `avx512` too, where both builds have it.

Results go to `--out`: `cells.tsv` (one line per measured cell), `results.md` (the tables),
`summary.json` (the rows that the site reads: `lib`, `slide` (the corpus), `scenario`, `variant`,
and the metrics `ms_per_tile`, `mpx_per_s`, `x_vs_jxr` and `rss_peak_mib`) and `results.jsonl`.
The times are per file; `mpx_per_s` counts the pixels of the picture each scale gives, over the files the decoder decodes.

## The site

The history page and the page of one commit (`pages/`) show the runs that `ci/pages.py` stores.
Each run keeps what its runners recorded (processor, compiler and flags, rounds and passes) and
the versions of the other decoders from `Cargo.lock`. The pages show these in their section
"Measurement setup", and "not recorded" for a run without them. Both open on x86-64; the address
of a page keeps its filters.

## Pull requests

A pull request carrying the label `bench` runs `make bench-self` (and `make bench-self-wasm`)
instead of the comparison: lamelle-jxr of the pull request against its base (`BASE`, the merge
commit's first parent), no other library, on a few corpora (`BENCH_SELF_CORPORA`). Both builds are
externals of one `run`; each round measures base, pr, pr, base (rows `base-<kernel>`,
`pr-<kernel>`, and `.2` for the second pass), on one runner. `bench/ci/ab.py` reports PR / base per
corpus and kernel and flags a cell only past a noise bound; the `report` job puts it in the job
summary and in one comment on the pull request, replaced on each run. A run by hand takes the
inputs `mode`, `base` and `reps`.

## WebAssembly

`make bench-wasm` builds the bench binary for wasm32-wasip1 three times (with simd128, with
simd128 and relaxed-simd, and with neither) and runs it under Node.js 24 or newer
(`tools/wasi-run.mjs`). Each build is an external decoder of the native harness: `lamelle-jxr`
(variant `simd`, `relaxed` or `scalar`), `jxr`, `petunia-jpeg-xr` and `openreadout-jpegxr`, on the
same corpora, at the same scales (the last two at full size only). Their pixels are checked
against jxr's hashes. jxrlib is left out: it is C, and the benchmark does not ask for a C toolchain
for wasm32. The rows have the scenarios `1/1 wasm32`, `1/4 wasm32` and `1/16 wasm32`, and the
results go to `BENCH_WASM_OUT` (default `target/bench-wasm`).

## Corpora

`corpus-jxr.tsv` lists every file with its SHA-256, its size and where it comes from. The files
are in lamelle's test-slide bucket under `codecs/jxr/`, and `make pull-corpus` downloads and
checks them. The `zeiss-*` corpora are subblocks of the OpenSlide Zeiss CZI test files. The
`syn-*` corpora are `JxrEncApp` encodes of a tile of one of them, in Gray8, Gray16, RGB24, RGB48
and 4:2:x.

## `make` targets

| Target | What |
|---|---|
| `make pull-corpus` | downloads the corpora to `CORPUS_DIR` (default `.corpus`) and checks them; needs `R2_BUCKET` and the `AWS_*` variables |
| `make bench` | the run (`BENCH_CORPORA`) on core `BENCH_CPU`, results in `BENCH_OUT` (default `target/bench`); with `JXRLIB_DIR` (a jxrlib source tree), jxrlib too |
| `make bench-wasm` | the WebAssembly run under Node.js 24, results in `BENCH_WASM_OUT` |
| `make bench-site` | the site of `BENCH_OUT` alone, in `target/site` |
| `make bench-preview` | serves `target/site` on `PORT` (default 18767) |
| `make rules` | the tests of the site's script (`ci/test_pages.py`) |

`.github/workflows/bench.yml` runs `make bench` on GitHub's Arm and x86-64 runners and
`make bench-wasm` on the x86-64 runner. The tables go to each run's job summary and artifacts, and
a push to `develop` or a release publishes the three on the
[benchmark site](https://azavalon.github.io/lamelle-jxr/).
