//! The JPEG XR benchmark: lamelle-jxr against jxr, petunia-jpeg-xr, openreadout-jpegxr and
//! jxrlib (an external C program, bench/jxrlib/), at full size and at 1/4 and 1/16.
//!
//!   lamelle-jxr-bench run --corpus <name>=<dir> ... [--decoders a,b] [--external <id>=<command>]
//!                         [--rounds 9] [--reps 5] [--scales 1,4,16] [--scenario <name>]
//!                         [--flags <text>] --out <dir>
//!   lamelle-jxr-bench time --decoder <id> --dir <dir> --scale <s> --reps <n>   (one measurement, a child)
//!   lamelle-jxr-bench external <id> -reps <n> [-scale <s>] <files> | -fnv [-scale <s>] <files>
//!   lamelle-jxr-bench level      (the instruction set lamelle-jxr uses here)
//!
//! Every file of a corpus is in memory. A measurement is a child process, with
//! `RAYON_NUM_THREADS=1` (jxr's pool on one thread): one untimed decode of each
//! file, two warm-up passes, then `reps` timed passes,
//! the median kept, and the child's peak memory. The parent runs `rounds` rounds, each decoder once
//! per round, the order rotating, and keeps the median of the rounds.
//!
//! Before timing, each decoder's pixels are compared with jxr's (the reference here: byte-exact
//! with jxrlib at full size on the corpora, and lamelle-jxr's reduced scales are jxr's):
//! lamelle-jxr must be byte-identical at every scale, or the run fails; the others' differences
//! are recorded. An external decoder takes `-reps <n> [-scale <s>] <files>` and prints
//! `median_ms=<ms>` (and `files=<n>`, the files it decodes, when not all), and
//! `-fnv [-scale <s>] <files>` prints the FNV-1a 64 of each file's pixels (`failed` for a file
//! it does not decode), which are compared with jxr's (full size: must match for lamelle-jxr's
//! sake too). `external` makes this binary one: on WebAssembly (wasm32-wasip1, run by Node.js:
//! `make bench-wasm`) it is what it is for. An external's id is `<lib>@<variant>` or `<lib>`;
//! `--scenario` names the processor family of the rows (default: this machine's), after the
//! scale: `1/4 x86_64`, `1/1 wasm32`.

use lamelle_jxr_bench::Error;
use lamelle_jxr_bench::jxr::{Scale, Unjxr, decoder};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|it| it == name)
        .and_then(|at| args.get(at + 1))
        .cloned()
}

fn read(files: &[PathBuf]) -> Result<Vec<Vec<u8>>, Error> {
    Ok(files.iter().map(std::fs::read).collect::<Result<_, _>>()?)
}

/// The largest resident set of this process, in MiB (Linux).
fn peak_mib() -> Option<f64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|it| it.starts_with("VmHWM:"))?;
    let kib: f64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib / 1024.0)
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(f64::NAN)
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(1_469_598_103_934_665_603, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn scale_of(args: &[String]) -> Result<Scale, Error> {
    let name = arg(args, "--scale").unwrap_or_else(|| "1".into());
    Scale::named(&name).ok_or_else(|| format!("--scale {name}").into())
}

/// One untimed decode of each file, two warm-up passes, then `reps` timed passes over the files
/// `decoder` decodes (the others are counted out): the median and the least pass in ms, and the number of files decoded.
fn timed(
    decoder: &mut dyn Unjxr,
    all: &[Vec<u8>],
    scale: Scale,
    reps: usize,
) -> Result<(f64, f64, usize), Error> {
    let mut out = Vec::new();
    let data: Vec<&Vec<u8>> = all
        .iter()
        .filter(|file| decoder.decode(file, scale, &mut out).is_ok())
        .collect();
    let mut pass = || -> Result<f64, Error> {
        let start = Instant::now();
        for file in &data {
            decoder.decode(file, scale, &mut out)?;
            std::hint::black_box(&out);
        }
        Ok(start.elapsed().as_secs_f64() * 1e3)
    };
    pass()?;
    pass()?;
    let mut times = (0..reps).map(|_| pass()).collect::<Result<Vec<_>, _>>()?;
    let min = times.iter().copied().fold(f64::INFINITY, f64::min);
    Ok((median(&mut times), min, data.len()))
}

/// One measurement: prints `<median ms> <min ms> <peak MiB> <files>` for a pass over the corpus.
fn time(args: &[String]) -> Result<(), Error> {
    let id = arg(args, "--decoder").ok_or("--decoder")?;
    let dir = PathBuf::from(arg(args, "--dir").ok_or("--dir")?);
    let reps: usize = arg(args, "--reps").unwrap_or_else(|| "5".into()).parse()?;
    let scale = scale_of(args)?;
    let all = read(&files(&dir)?)?;
    let (median, min, count) = timed(decoder(&id)?.as_mut(), &all, scale, reps)?;
    println!(
        "{median} {min} {} {count} {}",
        peak_mib().unwrap_or(f64::NAN),
        level_of(&id)
    );
    Ok(())
}

/// The `.jxr` files of `dir`, sorted.
fn files(dir: &std::path::Path) -> Result<Vec<PathBuf>, Error> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
        .map(|it| it.map(|entry| entry.path()))
        .collect::<Result<_, _>>()?;
    files.retain(|it| it.extension().is_some_and(|ext| ext == "jxr"));
    files.sort();
    if files.is_empty() {
        return Err(format!("no .jxr file in {}", dir.display()).into());
    }
    Ok(files)
}

/// This binary as an external decoder (the commands of `--external`).
fn external(args: &[String]) -> Result<(), Error> {
    const USAGE: &str = "external <id> -reps <n> [-scale <s>] <files> | -fnv [-scale <s>] <files>";
    let id = args.get(2).ok_or(USAGE)?;
    let mut rest = args.iter().skip(3);
    let (mut reps, mut fnv, mut scale) = (None, false, Scale::Full);
    let mut names = Vec::new();
    while let Some(word) = rest.next() {
        match word.as_str() {
            "-fnv" => fnv = true,
            "-reps" => reps = Some(rest.next().ok_or(USAGE)?.parse::<usize>()?),
            "-scale" => {
                scale = Scale::named(rest.next().ok_or(USAGE)?).ok_or(USAGE)?;
            }
            _ => names.push(PathBuf::from(word)),
        }
    }
    let mut decoder = decoder(id)?;
    let all = read(&names)?;
    if fnv {
        let mut out = Vec::new();
        for file in &all {
            match decoder.decode(file, scale, &mut out) {
                Ok(()) => println!("{:016x}", fnv1a64(&out)),
                Err(_) => println!("failed"),
            }
        }
        return Ok(());
    }
    let (median, _, count) = timed(decoder.as_mut(), &all, scale, reps.ok_or(USAGE)?)?;
    println!("median_ms={median}");
    println!("files={count}");
    println!("level={}", level_of(id));
    Ok(())
}

/// The instruction set of a decoder in this process: lamelle-jxr says it, the others do not.
fn level_of(id: &str) -> &'static str {
    if id.contains("lamelle") {
        lamelle_jxr::simd_level()
    } else {
        "-"
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let result = match args.get(1).map(String::as_str) {
        Some("time") => time(&args).map(|()| true),
        Some("external") => external(&args).map(|()| true),
        Some("level") => {
            println!("{}", lamelle_jxr::simd_level());
            Ok(true)
        }
        #[cfg(not(target_family = "wasm"))]
        Some("run") => native::run(&args),
        _ => Err("usage: lamelle-jxr-bench run|time|external|level (see the source)".into()),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => {
            eprintln!("lamelle-jxr failed the pixel check against jxr, or while timed: failed");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("lamelle-jxr-bench: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_family = "wasm"))]
mod native {
    use super::{arg, files, fnv1a64, median};
    use lamelle_jxr_bench::Error;
    use lamelle_jxr_bench::jxr::{AVX512, DECODERS, Scale, decoder, lib, pixels, scales};
    use std::fmt::Write as _;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    fn args_of(args: &[String], name: &str) -> Vec<String> {
        args.windows(2)
            .filter(|pair| pair[0] == name)
            .map(|pair| pair[1].clone())
            .collect()
    }

    fn pairs(args: &[String], name: &str) -> Result<Vec<(String, String)>, Error> {
        args_of(args, name)
            .into_iter()
            .map(|it| {
                it.split_once('=')
                    .map(|(a, b)| (a.to_string(), b.to_string()))
                    .ok_or_else(|| format!("{name} {it}: <name>=<value>").into())
            })
            .collect()
    }

    /// How `id`'s pixels compare with `reference`'s: `same`, or the files that differ and the largest
    /// difference of a sample.
    fn parity(
        id: &str,
        data: &[Vec<u8>],
        reference: &[Vec<u8>],
        scale: Scale,
    ) -> Result<(String, Vec<bool>), Error> {
        let mut decoder = decoder(id)?;
        let mut decoded = Vec::new();
        let (mut differ, mut largest, mut failed) = (0, 0_i64, 0);
        let mut out = Vec::new();
        for (file, expected) in data.iter().zip(reference) {
            let ok = decoder.decode(file, scale, &mut out).is_ok();
            decoded.push(ok);
            if !ok {
                failed += 1;
                continue;
            }
            if out != *expected {
                differ += 1;
                largest = largest.max(
                    out.iter()
                        .zip(expected)
                        .map(|(&a, &b)| (i64::from(a) - i64::from(b)).abs())
                        .max()
                        .unwrap_or(i64::MAX),
                );
            }
        }
        let text = if differ == 0 && failed == 0 {
            "same".into()
        } else {
            format!("{differ} differ (max byte diff {largest}), {failed} refused")
        };
        Ok((text, decoded))
    }

    pub fn run(args: &[String]) -> Result<bool, Error> {
        let out = PathBuf::from(arg(args, "--out").ok_or("--out")?);
        let rounds: usize = arg(args, "--rounds")
            .unwrap_or_else(|| "9".into())
            .parse()?;
        let reps = arg(args, "--reps").unwrap_or_else(|| "5".into());
        let scale_names = arg(args, "--scales").unwrap_or_else(|| "1,4,16".into());
        let scales_run = scale_names
            .split(',')
            .map(|it| Scale::named(it).ok_or_else(|| Error::from(format!("--scales {it}"))))
            .collect::<Result<Vec<_>, _>>()?;
        let corpora = pairs(args, "--corpus")?;
        let externals = pairs(args, "--external")?;
        let flags = arg(args, "--flags").unwrap_or_default();
        let wanted = arg(args, "--decoders");
        let has_avx512 = lamelle_jxr::simd_level() == "avx512";
        if !has_avx512
            && wanted
                .as_deref()
                .is_some_and(|it| it.split(',').any(|want| want == AVX512))
        {
            eprintln!("{AVX512}: skipped, lamelle-jxr does not use AVX-512 on this processor");
        }
        let own: Vec<(&str, Option<&str>)> = DECODERS
            .iter()
            .copied()
            .filter(|(id, _)| {
                wanted
                    .as_deref()
                    .is_none_or(|it| it.split(',').any(|want| want == *id))
            })
            .filter(|(id, _)| *id != AVX512 || has_avx512)
            .collect();
        // the scenario of the rows names the scale and the processor family
        let platform = arg(args, "--scenario").unwrap_or_else(|| std::env::consts::ARCH.into());
        std::fs::create_dir_all(&out)?;
        let exe = std::env::current_exe()?;
        let mut ok = true;
        let mut cells =
            String::from("corpus\tfiles\tdecoder\tscale\tmedian_ms\tmin_ms\tpeak_mib\tparity\n");
        let mut rows = Vec::new();
        let cpu = cpu_model().replace('"', "");
        let mut table = format!(
            "# JPEG XR, {}\n\n{flags}\n\n| corpus | scale | decoder | ms | × jxr | parity |\n|---|---|---|---|---|---|\n",
            cpu_model()
        );
        for (name, dir) in &corpora {
            let all = files(Path::new(dir))?;
            for &scale in &scales_run {
                // The files jxr decodes at this scale (reduced scales need the frequency mode).
                let (mut list, mut data, mut reference) = (Vec::new(), Vec::new(), Vec::new());
                let mut jxr = decoder("jxr")?;
                for path in &all {
                    let file = std::fs::read(path)?;
                    let mut pixels = Vec::new();
                    if jxr.decode(&file, scale, &mut pixels).is_ok() {
                        list.push(path.clone());
                        data.push(file);
                        reference.push(pixels);
                    }
                }
                if data.is_empty() {
                    continue;
                }
                let dir = &stage(&out, name, scale, &list)?;
                let mut ids: Vec<(String, Option<&str>, Option<String>)> = own
                    .iter()
                    .filter(|(id, _)| scale == Scale::Full || scales(id))
                    .map(|&(id, cap)| (id.to_string(), cap, None))
                    .collect();
                ids.extend(
                    externals
                        .iter()
                        .filter(|(id, _)| scale == Scale::Full || scales(id))
                        .map(|(id, cmd)| (id.clone(), None, Some(cmd.clone()))),
                );
                let mut parities = Vec::new();
                // the files each decoder decodes
                let mut decodes = Vec::new();
                for (id, _, command) in &ids {
                    let (parity, decoded) = match command {
                        None => parity(id, &data, &reference, scale)?,
                        Some(command) => external_parity(command, &list, &reference, scale)?,
                    };
                    if id.starts_with("lamelle-jxr") && parity != "same" {
                        eprintln!("{name} {} {id}: {parity}", scale.name());
                        ok = false;
                    }
                    parities.push(parity);
                    decodes.push(decoded);
                }
                let mut times = vec![Vec::new(); ids.len()];
                // the instruction set each decoder says it used
                let mut levels = vec!["-".to_string(); ids.len()];
                let mut peaks = vec![0.0_f64; ids.len()];
                let mut mins = vec![f64::INFINITY; ids.len()];
                // the decoders that failed while timed
                let mut broken = vec![false; ids.len()];
                for round in 0..rounds {
                    for k in 0..ids.len() {
                        let at = (round + k) % ids.len();
                        let (id, cap, command) = &ids[at];
                        let line = match command {
                            None => {
                                let mut child = Command::new(&exe);
                                child
                                    .args(["time", "--decoder", id, "--reps", &reps, "--dir", dir])
                                    .args(["--scale", scale_arg(scale)])
                                    .env("RAYON_NUM_THREADS", "1");
                                match cap {
                                    Some(cap) => child.env("LAMELLE_JXR_SIMD", cap),
                                    None => child.env_remove("LAMELLE_JXR_SIMD"),
                                };
                                let output = child.output()?;
                                if !output.status.success() {
                                    Err(Error::from(
                                        String::from_utf8_lossy(&output.stderr).into_owned(),
                                    ))
                                } else {
                                    Ok(String::from_utf8(output.stdout)?)
                                }
                            }
                            Some(command) => external_time(command, &list, &reps, scale),
                        };
                        let line = match line {
                            Ok(line) => line,
                            Err(error) => {
                                eprintln!("{name} {id}: round {round} failed: {error}");
                                broken[at] = true;
                                continue;
                            }
                        };
                        if let Some(level) = line.split_whitespace().nth(4) {
                            levels[at] = level.into();
                        }
                        let mut values = line
                            .split_whitespace()
                            .map(|it| it.parse::<f64>().unwrap_or(f64::NAN));
                        // a pass over the files the decoder decodes: per file
                        let ms = values.next().unwrap_or(f64::NAN);
                        let min = values.next().unwrap_or(f64::NAN);
                        peaks[at] = peaks[at].max(values.next().unwrap_or(f64::NAN));
                        // none decoded: no time
                        let count = values.next().unwrap_or(f64::NAN);
                        let count = if count > 0.0 { count } else { f64::NAN };
                        mins[at] = mins[at].min(min / count);
                        times[at].push(ms / count);
                    }
                }
                for (at, (id, ..)) in ids.iter().enumerate() {
                    if !broken[at] {
                        continue;
                    }
                    times[at].clear();
                    if parities[at] == "same" {
                        parities[at] = "timing failed".into();
                    }
                    if id.starts_with("lamelle-jxr") {
                        eprintln!("{name} {} {id}: timing failed", scale.name());
                        ok = false;
                    }
                }
                let times_by_round = times.clone();
                let medians: Vec<f64> = times.iter_mut().map(|it| median(it)).collect();
                // the first jxr, native or external, is the reference of the ratios
                let jxr_at = ids.iter().position(|(id, ..)| lib(id) == "jxr");
                let sizes = data
                    .iter()
                    .map(|file| pixels(file, scale).map(|it| it as f64 / 1e6))
                    .collect::<Result<Vec<_>, _>>()?;
                let mpix = sizes.iter().sum();
                for (at, (id, _, command)) in ids.iter().enumerate() {
                    let per_file = medians[at];
                    let (decoded, decoded_mpix) = of_decoded(&sizes, &decodes[at]);
                    let x_jxr = ratio(jxr_at, at, &decodes, &medians);
                    rows.push(row(&Row {
                        id,
                        command: command.is_some(),
                        cpu: &cpu,
                        level: &levels[at],
                        corpus: name,
                        scenario: &format!("{} {platform}", scale.fraction()),
                        files: data.len(),
                        mpix,
                        decoded,
                        decoded_mpix,
                        per_file,
                        ratio: x_jxr,
                        peak: peaks[at],
                        rounds: &times_by_round[at],
                        pixels: &parities[at],
                    }));
                    writeln!(
                        cells,
                        "{name}\t{}\t{id}\t{}\t{:.4}\t{:.4}\t{:.1}\t{}",
                        data.len(),
                        scale.name(),
                        per_file,
                        mins[at],
                        peaks[at],
                        parities[at]
                    )?;
                    writeln!(
                        table,
                        "| {name} ({}) | {} | {id} | {per_file:.2} | {:.2} | {} |",
                        data.len(),
                        scale.name(),
                        x_jxr,
                        parities[at]
                    )?;
                }
            }
        }
        std::fs::write(out.join("cells.tsv"), cells)?;
        std::fs::write(out.join("results.md"), &table)?;
        let meta = format!(
            r#"{{"arch":"{}","os":"{}","cpu":"{}","rounds":{rounds},"reps":{reps},"flags":"{}"}}"#,
            std::env::consts::ARCH,
            std::env::consts::OS,
            cpu_model().replace('"', ""),
            flags.replace('"', ""),
        );
        // what the site reads (bench/pages/, bench/ci/pages.py)
        let summary = format!(
            "{{\"meta\":{meta},\"rows\":[\n{}\n],\"verify\":[]}}\n",
            rows.join(",\n")
        );
        std::fs::write(out.join("summary.json"), summary)?;
        std::fs::write(out.join("results.jsonl"), rows.join("\n") + "\n")?;
        print!("{table}");
        Ok(ok)
    }

    /// A cell of the run, for one decoder.
    struct Row<'a> {
        id: &'a str,
        cpu: &'a str,
        level: &'a str,
        command: bool,
        corpus: &'a str,
        scenario: &'a str,
        files: usize,
        mpix: f64,
        /// The files the decoder decodes, and their pixels.
        decoded: usize,
        decoded_mpix: f64,
        per_file: f64,
        ratio: f64,
        peak: f64,
        rounds: &'a [f64],
        pixels: &'a str,
    }

    fn json_number(value: f64) -> String {
        if value.is_finite() {
            format!("{value:.3}")
        } else {
            "null".into()
        }
    }

    /// The summary row of a cell, as the site reads it: the times are per file, the rounds' as
    /// a pass over the corpus.
    fn row(cell: &Row) -> String {
        let lib = lib(cell.id);
        let variant = match cell.id.split_once('@') {
            Some((_, variant)) => variant,
            None if lib == "lamelle-jxr" && !cell.command => "simd",
            None => "plain",
        };
        let head = format!(
            r#""lib":"{lib}","decoder":"{}","slide":"{}","scenario":"{}","storage":"mem","variant":"{variant}","cpu":"{}","level":"{}","threads":1,"pass":"warm""#,
            cell.id, cell.corpus, cell.scenario, cell.cpu, cell.level
        );
        let check = cell.pixels.replace('"', "");
        if !cell.per_file.is_finite() {
            return format!(r#"{{{head},"status":"failed","pixels":"{check}"}}"#);
        }
        let files = cell.files as f64;
        let rounds = cell
            .rounds
            .iter()
            .map(|it| format!("{:.3}", it * files))
            .collect::<Vec<_>>()
            .join(",");
        // an external's peak memory is not measured (0 here)
        let peak = if cell.command || cell.peak == 0.0 {
            f64::NAN
        } else {
            cell.peak
        };
        format!(
            r#"{{{head},"status":"ok","tiles":{},"decoded":{},"mpix":{:.3},"corpus_ms":{:.3},"ms_per_tile":{:.4},"mpx_per_s":{:.1},"x_vs_jxr":{},"rss_peak_mib":{},"rounds_ms":[{rounds}],"pixels":"{check}"}}"#,
            cell.files,
            cell.decoded,
            cell.mpix,
            cell.per_file * files,
            cell.per_file,
            cell.decoded_mpix / cell.decoded as f64 / cell.per_file * 1e3,
            json_number(cell.ratio),
            json_number(peak),
        )
    }

    /// A directory of links to the files `list` (those a scale decodes), for the children.
    fn stage(out: &Path, name: &str, scale: Scale, list: &[PathBuf]) -> Result<String, Error> {
        let dir = out
            .join("staged")
            .join(format!("{name}-{}", scale_arg(scale)));
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
        std::fs::create_dir_all(&dir)?;
        for path in list {
            let file = path.file_name().ok_or("file name")?;
            std::os::unix::fs::symlink(std::fs::canonicalize(path)?, dir.join(file))?;
        }
        Ok(dir.to_string_lossy().into_owned())
    }

    fn external_time(
        command: &str,
        files: &[PathBuf],
        reps: &str,
        scale: Scale,
    ) -> Result<String, Error> {
        let output = Command::new("sh")
            .arg("-c")
            .arg(format!("{command} \"$@\""))
            .arg("external")
            .args(["-reps", reps, "-scale", scale_arg(scale)])
            .args(files)
            .output()?;
        let text = String::from_utf8(output.stdout)?;
        let ms = text
            .lines()
            .find_map(|it| it.strip_prefix("median_ms="))
            .ok_or_else(|| format!("{command}: no median_ms in {text}"))?;
        // `files=<n>`: the files the command decodes, when it skips some
        let count = text
            .lines()
            .find_map(|it| it.strip_prefix("files="))
            .and_then(|it| it.trim().parse().ok())
            .unwrap_or(files.len());
        // `level=<level>`: the instruction set, if the command says it
        let level = text
            .lines()
            .find_map(|it| it.strip_prefix("level="))
            .map_or("-", str::trim);
        Ok(format!("{ms} {ms} NaN {count} {level}"))
    }

    fn scale_arg(scale: Scale) -> &'static str {
        match scale {
            Scale::Full => "1",
            Scale::Quarter => "4",
            Scale::Sixteenth => "16",
        }
    }

    fn external_parity(
        command: &str,
        files: &[PathBuf],
        reference: &[Vec<u8>],
        scale: Scale,
    ) -> Result<(String, Vec<bool>), Error> {
        let output = Command::new("sh")
            .arg("-c")
            .arg(format!("{command} \"$@\""))
            .arg("external")
            .args(["-fnv", "-scale", scale_arg(scale)])
            .args(files)
            .output()?;
        let text = String::from_utf8(output.stdout)?;
        let hashes: Vec<&str> = text.lines().collect();
        // a file without a line differs; `failed`: refused
        let decoded: Vec<bool> = (0..reference.len())
            .map(|at| hashes.get(at).is_none_or(|hash| hash.trim() != "failed"))
            .collect();
        let refused = decoded.iter().filter(|ok| !**ok).count();
        let differ = reference
            .iter()
            .enumerate()
            .filter(|&(at, pixels)| {
                decoded[at]
                    && hashes
                        .get(at)
                        .is_none_or(|hash| format!("{:016x}", fnv1a64(pixels)) != hash.trim())
            })
            .count();
        let text = if differ == 0 && refused == 0 {
            "same".into()
        } else {
            format!("{differ} differ from jxr, {refused} refused")
        };
        Ok((text, decoded))
    }

    /// The number of files a decoder decodes, and their total of `sizes`.
    fn of_decoded(sizes: &[f64], decoded: &[bool]) -> (usize, f64) {
        let of: Vec<f64> = sizes
            .iter()
            .zip(decoded)
            .filter_map(|(&size, &ok)| ok.then_some(size))
            .collect();
        (of.len(), of.iter().sum())
    }

    /// The time of decoder `reference` over that of decoder `at`, if both decode the same files;
    /// NaN otherwise.
    fn ratio(reference: Option<usize>, at: usize, decodes: &[Vec<bool>], medians: &[f64]) -> f64 {
        reference
            .filter(|&it| decodes[it] == decodes[at])
            .map_or(f64::NAN, |it| medians[it] / medians[at])
    }

    fn cpu_model() -> String {
        let info = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        info.lines()
            .find(|it| it.starts_with("model name") || it.starts_with("CPU part"))
            .and_then(|it| it.split(':').nth(1))
            .map_or_else(|| "unknown".into(), |it| it.trim().to_string())
    }
}
