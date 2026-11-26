mod preset;
use genesis_core::dsp::{Engine, Event, VOICES};
use genesis_core::ir::{compile, snapshot, Genome};
use genesis_instrument::{
    bank::{factory_patch, Patch},
    Instrument,
};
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

enum RenderEngine {
    Genome(Box<Engine>),
    Patch(Box<Instrument>),
}

impl RenderEngine {
    fn process(&mut self, block: &mut [[f32; 2]], events: &[Event]) -> Result<()> {
        match self {
            Self::Genome(engine) => engine
                .process(block, events)
                .map_err(|e| format!("{e:?}").into()),
            Self::Patch(instrument) => {
                let mut pending = events.iter().peekable();
                for (frame, out) in block.iter_mut().enumerate() {
                    while let Some(event) = pending.next_if(|e| e.frame == frame) {
                        instrument.midi(event.midi);
                    }
                    *out = instrument.frame();
                    if out.iter().any(|s| !s.is_finite() || s.abs() > 1.0) {
                        return Err("ecosystem produced invalid output".into());
                    }
                }
                Ok(())
            }
        }
    }

    fn guard_count(&self) -> String {
        match self {
            Self::Genome(engine) => engine.guarded_samples().to_string(),
            Self::Patch(_) => "unmeasured".into(),
        }
    }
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
            "--patch"
                | "--genome"
                | "--events"
                | "--seed"
                | "--sample-rate"
                | "--out"
                | "--block-size"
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

    let mut engine = match (options.get("--genome"), options.get("--patch")) {
        (Some(path), None) => {
            let genome: Genome = load(path)?;
            let plan = compile(&genome).map_err(|e| format!("{e:?}"))?;
            RenderEngine::Genome(Box::new(
                Engine::new(plan, rate, seed).map_err(|e| format!("{e:?}"))?,
            ))
        }
        (None, Some(path)) => {
            if options.contains_key("--seed") {
                return Err("patch rendering uses the versioned ecosystem seed".into());
            }
            let patch: Patch = load(path)?;
            patch.prepare_samples()?;
            let instrument =
                Instrument::from_patch(rate, patch).ok_or("invalid ecosystem or sample rate")?;
            RenderEngine::Patch(Box::new(instrument))
        }
        _ => return Err("specify exactly one of --genome or --patch".into()),
    };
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
        engine.process(block, &local)?;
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
        "{path:?} frames={frames} rate={rate} peak={peak:.6} rms={rms:.6} guarded={} block={block_size} pool={VOICES} p99_ns={} p999_ns={} max_ns={}",
        engine.guard_count(), percentile(990), percentile(999), percentile(1000)
    );
    Ok(())
}

fn breed(path: &str, seed: &str, output: &str, locks: Option<&str>) -> Result<()> {
    let patch: Patch = load(path)?;
    let constraints = locks.map(load).transpose()?.unwrap_or_default();
    let generation = genesis_instrument::colony::reproduce(&patch, seed.parse()?, &constraints)?;
    let lineage = generation
        .patch
        .lineage
        .last()
        .ok_or("missing birth record")?;
    let mut bytes = serde_json::to_vec_pretty(&generation.patch)?;
    bytes.push(b'\n');
    File::create_new(output)?.write_all(&bytes)?;
    eprintln!(
        "generation={} child={} parents={} retired={} energy={:?} parent_rms={:.6} rejected={:?}",
        lineage.generation,
        lineage.species,
        lineage.parents.join(" + "),
        lineage.retired.as_deref().unwrap_or("none"),
        generation.parent_energy,
        generation.parent_rms,
        generation.rejected
    );
    Ok(())
}

fn import_sample(
    input: &str,
    organism: &str,
    node: &str,
    wav: &str,
    root: &str,
    output: &str,
) -> Result<()> {
    use genesis_core::sample::{SampleError, MAX_WAV_BYTES};
    let mut patch: Patch = load(input)?;
    let mut source = Vec::new();
    File::open(wav)?
        .take((MAX_WAV_BYTES + 1) as u64)
        .read_to_end(&mut source)?;
    let id = patch.import_sample(organism.parse()?, node.parse()?, &source, root.parse()?)?;
    Instrument::from_patch(48_000, patch.clone()).ok_or(SampleError::InvalidPatch)?;
    let data = serde_json::to_vec_pretty(&patch)?;
    if data.len() as u64 > INPUT_LIMIT {
        return Err(SampleError::Size.into());
    }
    File::create_new(output)?.write_all(&data)?;
    println!("Embedded sample {id} at organism {organism} node {node}");
    Ok(())
}

fn run(args: &[String]) -> Result<()> {
    match args {
        [cmd,input,organism,node,wav,root,output] if cmd=="sample-import" => import_sample(input,organism,node,wav,root,output),
        [cmd, sub, input, seed, output] if cmd == "patch" && sub == "breed" => breed(input,seed,output,None),
        [cmd, sub, input, seed, output, locks] if cmd == "patch" && sub == "breed" => breed(input,seed,output,Some(locks)),
        [cmd, action, input, output] if cmd == "preset" => preset::run(action, input, output),
        [cmd, sub, index] if cmd == "patch" && sub == "export" => {
            let patch = factory_patch(index.parse()?).ok_or("factory patch index must be 1..6")?;
            serde_json::to_writer_pretty(std::io::stdout().lock(), &patch)?;
            println!();
            Ok(())
        }
        [cmd, sub, path] if cmd == "patch" && sub == "inspect" => {
            let patch: Patch = load(path)?;
            patch.prepare_samples()?;
            let instrument = Instrument::from_patch(48_000, patch.clone()).ok_or("invalid ecosystem")?;
            drop(instrument);
            println!("{}", patch.name);
            for organism in &patch.organisms {
                let genome = &organism.genome;
                let digest = snapshot(genome, 0).map_err(|e| format!("{e:?}"))?.genome_sha256;
                print!("{} nodes={} edges={} sha256=", genome.id, genome.graph.nodes.len(), genome.graph.edges.len());
                for byte in digest { print!("{byte:02x}"); }
                println!();
            }
            Ok(())
        }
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
        _ => Err("usage: genesis-cli sample-import PATCH ORGANISM_INDEX NODE_ID WAV ROOT_NOTE NEW_PATCH | preset pack|unpack INPUT OUTPUT | patch breed INPUT SEED NEW_PATCH [LOCKS_JSON] | patch export 1..6 | patch inspect PATCH | species phase|ring|offspring | validate GENOME | render (--genome GENOME | --patch PATCH) --events EVENTS --out WAV [--seed N] [--sample-rate HZ] [--block-size N]".into()),
    }
}

fn main() {
    if let Err(error) = run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        eprintln!("genesis-cli: {error}");
        std::process::exit(1);
    }
}
