use genesis_core::dsp::{Engine, Event, VOICES};
use genesis_core::ir::{compile, snapshot, Genome};
use serde::{de::DeserializeOwned, Deserialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::Path;
use std::time::Instant;

const INPUT_LIMIT: u64 = 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Timeline {
    sample_rate: u32,
    frames: usize,
    events: Vec<Event>,
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn load<T: DeserializeOwned>(path: &str) -> Result<T> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(INPUT_LIMIT + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > INPUT_LIMIT {
        return Err("JSON input exceeds 1 MiB".into());
    }
    Ok(serde_json::from_slice(&bytes)?)
}

fn render(args: &[String]) -> Result<()> {
    let mut options = BTreeMap::new();
    let pairs = args.chunks_exact(2);
    if !pairs.remainder().is_empty() {
        return Err("every render option requires a value".into());
    }
    for pair in pairs {
        let key = pair[0].as_str();
        if !matches!(
            key,
            "--genome" | "--events" | "--seed" | "--sample-rate" | "--out" | "--block-size"
        ) || options.insert(key, pair[1].as_str()).is_some()
        {
            return Err(format!("unknown or repeated option {key}").into());
        }
    }
    let required = |key| {
        options
            .get(key)
            .copied()
            .ok_or_else(|| format!("missing option {key}"))
    };
    let genome: Genome = load(required("--genome")?)?;
    let timeline: Timeline = load(required("--events")?)?;
    let seed = options.get("--seed").unwrap_or(&"42").parse()?;
    let rate = options
        .get("--sample-rate")
        .unwrap_or(&"48000")
        .parse::<u32>()?;
    let block_size = options
        .get("--block-size")
        .unwrap_or(&"128")
        .parse::<usize>()?;
    let path = Path::new(required("--out")?);
    if timeline.sample_rate == 0 || timeline.frames == 0 || !(1..=8192).contains(&block_size) {
        return Err("invalid timeline or block size".into());
    }
    if timeline.events.windows(2).any(|e| e[0].frame > e[1].frame)
        || timeline.events.iter().any(|e| e.frame >= timeline.frames)
    {
        return Err("timeline events must be sorted and inside the render".into());
    }

    let scale = |frames: usize| -> Result<usize> {
        Ok(usize::try_from(
            frames as u128 * u128::from(rate) / u128::from(timeline.sample_rate),
        )?)
    };
    let frames = scale(timeline.frames)?;
    if frames == 0 || frames > rate as usize * 600 {
        return Err("render duration must be between one sample and ten minutes".into());
    }
    let mut events = timeline.events;
    for event in &mut events {
        event.frame = scale(event.frame)?.min(frames - 1);
    }

    let plan = compile(&genome).map_err(|error| format!("{error:?}"))?;
    let mut engine = Engine::new(plan, rate, seed).map_err(|error| format!("{error:?}"))?;
    let mut audio = vec![[0.0; 2]; frames];
    let mut local = Vec::with_capacity(events.len());
    let mut next_event = 0;
    let mut timings = Vec::new();
    for (index, block) in audio.chunks_mut(block_size).enumerate() {
        let start = index * block_size;
        local.clear();
        while let Some(event) = events
            .get(next_event)
            .filter(|e| e.frame < start + block.len())
        {
            local.push(Event {
                frame: event.frame - start,
                midi: event.midi,
            });
            next_event += 1;
        }
        let before = Instant::now();
        engine
            .process(block, &local)
            .map_err(|error| format!("{error:?}"))?;
        timings.push(before.elapsed().as_nanos());
    }

    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    let mut writer = BufWriter::new(File::create_new(path)?);
    let data_size = u32::try_from(frames * 4)?;
    writer.write_all(b"RIFF")?;
    writer.write_all(&(36 + data_size).to_le_bytes())?;
    writer.write_all(b"WAVEfmt ")?;
    writer.write_all(&16_u32.to_le_bytes())?;
    writer.write_all(&[1, 0, 2, 0])?; // PCM, two channels
    writer.write_all(&rate.to_le_bytes())?;
    writer.write_all(&(rate * 4).to_le_bytes())?;
    writer.write_all(&[4, 0, 16, 0])?; // Four bytes per frame, 16 bits per sample
    writer.write_all(b"data")?;
    writer.write_all(&data_size.to_le_bytes())?;
    let mut peak = 0.0_f32;
    let mut energy = 0.0_f64;
    for sample in audio.into_iter().flatten() {
        peak = peak.max(sample.abs());
        energy += f64::from(sample).powi(2);
        writer.write_all(&((sample * 32_767.0).round() as i16).to_le_bytes())?;
    }
    writer.flush()?;
    let rms = (energy / (frames * 2) as f64).sqrt();
    timings.sort_unstable();
    let percentile = |per_mille: usize| timings[(timings.len() * per_mille).div_ceil(1000) - 1];
    println!(
        "{path:?} frames={frames} rate={rate} seed={seed} peak={peak:.6} rms={rms:.6} guarded={} block={block_size} pool={VOICES} p99_ns={} p999_ns={} max_ns={}",
        engine.guarded_samples(), percentile(990), percentile(999), percentile(1000)
    );
    Ok(())
}

fn run(args: &[String]) -> Result<()> {
    match args {
        [cmd, species] if cmd == "species" => {
            let programs = genesis_instrument::factory_programs().ok_or("invalid factory genomes")?;
            let genome = match species.as_str() {
                "phase" => &programs.phase,
                "ring" => &programs.ring,
                "offspring" => &programs.offspring.genome,
                _ => return Err("species expects phase, ring or offspring".into()),
            };
            let mut out = std::io::stdout().lock();
            serde_json::to_writer_pretty(&mut out, genome)?;
            writeln!(out)?;
            Ok(())
        }
        [cmd, path] if cmd == "validate" => {
            let genome: Genome = load(path)?;
            let snapshot = snapshot(&genome, 42).map_err(|error| format!("{error:?}"))?;
            print!("{} SHA-256 ", genome.id);
            for byte in snapshot.genome_sha256 {
                print!("{byte:02x}");
            }
            println!();
            Ok(())
        }
        [cmd, options @ ..] if cmd == "render" => render(options),
        _ => Err("usage: genesis-cli species phase|ring|offspring | validate GENOME | render --genome GENOME --events EVENTS --out WAV [--seed N] [--sample-rate HZ] [--block-size N]".into()),
    }
}

fn main() {
    if let Err(error) = run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        eprintln!("genesis-cli: {error}");
        std::process::exit(1);
    }
}
