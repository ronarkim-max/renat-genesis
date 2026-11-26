//! Non-RT archive browser and species editor. Run without arguments for usage.
//! Audition uses the same genesis-cli renderer and MIDI timelines as P0.
use genesis_core::evolution::{
    Archive, Elite, History, PreferenceMemory, Protection, Sequence, ACTIONS,
};
use genesis_core::ir::{compile, Genome};
use serde::{de::DeserializeOwned, Serialize};
use std::error::Error;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
type Result<T> = std::result::Result<T, Box<dyn Error>>;
const LIMIT: u64 = 2 * 1024 * 1024;

fn read(path: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err("input exceeds 2 MiB".into());
    }
    Ok(bytes)
}
fn decode<T: DeserializeOwned>(path: &str) -> Result<T> {
    Ok(serde_json::from_slice(&read(path)?)?)
}
fn archive(path: &str) -> Result<Archive> {
    Archive::load(&read(path)?).map_err(|e| format!("invalid archive: {e:?}").into())
}
fn history(path: &str) -> Result<History> {
    History::load(&read(path)?).map_err(|e| format!("invalid project: {e:?}").into())
}
fn get<'a>(a: &'a Archive, key: &str) -> Result<&'a Elite> {
    a.bins
        .get(&key.parse::<u8>()?)
        .ok_or_else(|| format!("empty bin {key}").into())
}

struct TempDir(PathBuf);
impl TempDir {
    fn new(parent: &Path) -> Result<Self> {
        for attempt in 0..100 {
            let path = parent.join(format!(".genesis-{}-{attempt}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        Err("cannot allocate a unique working directory".into())
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0.join("species.json"));
        let _ = fs::remove_dir(&self.0);
    }
}
fn save(path: &str, value: &impl Serialize) -> Result<()> {
    let dest = Path::new(path);
    let dir = TempDir::new(
        dest.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?;
    let tmp = dir.0.join("species.json");
    let mut f = File::create_new(&tmp)?;
    serde_json::to_writer_pretty(&mut f, value)?;
    f.write_all(b"\n")?;
    f.sync_all()?;
    drop(f);
    // Complete-file publication, including concurrent attempts, with no overwrite.
    fs::hard_link(&tmp, dest)?;
    Ok(())
}
fn audition(genome: &Genome, events: &str, wav: &str) -> Result<()> {
    let dir = TempDir::new(&std::env::temp_dir())?;
    let json = dir.0.join("species.json");
    fs::write(&json, serde_json::to_vec(genome)?)?;
    let cmd = std::env::var_os("GENESIS_CLI").unwrap_or_else(|| "genesis-cli".into());
    let status = Command::new(cmd)
        .arg("render")
        .arg("--genome")
        .arg(json)
        .args(["--events", events, "--out", wav])
        .status()
        .map_err(|e| format!("set GENESIS_CLI to the built genesis-cli executable: {e}"))?;
    if !status.success() {
        return Err(format!("WAV renderer failed: {status}").into());
    }
    Ok(())
}
fn discover(parent: &str, donor: &str, seed: u64, weights: &str, out: &str) -> Result<()> {
    let parents: [Genome; 2] = [decode(parent)?, decode(donor)?];
    for g in &parents {
        compile(g).map_err(|e| format!("invalid parent: {e:?}"))?;
    }
    let weights: [u16; 5] = if weights == "-" {
        [1; 5]
    } else {
        decode(weights)?
    };
    if weights.contains(&0) {
        return Err("all operators need a positive exploration probability".into());
    }
    let total: usize = weights.iter().map(|&w| usize::from(w)).sum();
    let mut draws = Sequence(seed);
    let mut decisions = Sequence(seed ^ 0x862fe);
    let mut archive = Archive::default();
    let mut rendered = 0;
    let mut rejected = std::collections::BTreeMap::new();
    for _ in 0..1024 {
        let mut draw = decisions.index(total);
        let i = weights
            .iter()
            .position(|&w| {
                if draw < usize::from(w) {
                    true
                } else {
                    draw -= usize::from(w);
                    false
                }
            })
            .unwrap();
        let result = archive
            .propose(&parents, ACTIONS[i], &mut draws, &Protection::default())
            .and_then(|candidate| {
                rendered += 1;
                archive.offer(candidate)
            });
        if let Err(e) = result {
            *rejected.entry(format!("{e:?}")).or_insert(0) += 1;
        }
        if rendered == 32 {
            break;
        }
    }
    if archive.bins.is_empty() {
        return Err(format!("no admissible candidate: {rejected:?}").into());
    }
    save(out, &archive)?;
    println!(
        "candidate renders={rendered} occupied bins={} rejected={rejected:?}",
        archive.bins.len()
    );
    Ok(())
}
const USAGE: &str = r#"species discover PARENT DONOR SEED MIXTURE_JSON|- NEW_ARCHIVE
species list ARCHIVE
species inspect ARCHIVE BIN
species export ARCHIVE BIN NEW_GENOME
species audition ARCHIVE BIN MIDI_EVENTS NEW_WAV
species new GENOME NEW_PROJECT
species adopt PROJECT ARCHIVE BIN NEW_PROJECT
species checkout PROJECT INDEX NEW_PROJECT
species undo PROJECT NEW_PROJECT
species edit PROJECT EDITED_GENOME NEW_PROJECT
species extract PROJECT NEW_GENOME
species rate ARCHIVE BIN like|dislike OLD_MEMORY|- NEW_MEMORY
species rank ARCHIVE MEMORY
species forget MEMORY
For audition, place genesis-cli on PATH or set GENESIS_CLI to its executable."#;

fn execute(a: &[String]) -> Result<()> {
    match a {
        [cmd, parent, donor, seed, weights, out] if cmd == "discover" => {
            discover(parent, donor, seed.parse()?, weights, out)?
        }
        [cmd] if cmd == "--help" => println!("{USAGE}"),
        [cmd, p] if cmd == "list" => {
            for (k, e) in archive(p)?.bins {
                println!(
                    "{k:02} {} {:.1}Hz flatness={:.5} nodes={}",
                    e.candidate.genome.id,
                    e.features.centroid_hz,
                    e.features.flatness,
                    e.candidate.genome.graph.nodes.len()
                );
            }
        }
        [cmd, p, k] if cmd == "inspect" => {
            println!("{}", serde_json::to_string_pretty(get(&archive(p)?, k)?)?)
        }
        [cmd, p, k, out] if cmd == "export" => save(out, &get(&archive(p)?, k)?.candidate.genome)?,
        [cmd, p, k, events, out] if cmd == "audition" => {
            audition(&get(&archive(p)?, k)?.candidate.genome, events, out)?
        }
        [cmd, p, out] if cmd == "new" => save(
            out,
            &History::new(decode(p)?).map_err(|e| format!("{e:?}"))?,
        )?,
        [cmd, p, ap, k, out] if cmd == "adopt" => {
            let mut h = history(p)?;
            let slot = h
                .adopt_external(&get(&archive(ap)?, k)?.candidate)
                .map_err(|e| format!("{e:?}"))?;
            save(out, &h)?;
            println!("adopted at {slot}");
        }
        [cmd, p, i, out] if cmd == "checkout" => {
            let mut h = history(p)?;
            if !h.checkout(i.parse()?) {
                return Err("unknown snapshot index".into());
            }
            save(out, &h)?;
        }
        [cmd, p, out] if cmd == "undo" => {
            let mut h = history(p)?;
            if !h.undo() {
                return Err("at the original genome".into());
            }
            save(out, &h)?;
        }
        [cmd, p, genome, out] if cmd == "edit" => {
            let mut h = history(p)?;
            let slot = h
                .edit(decode(genome)?, &Protection::default())
                .map_err(|e| format!("{e:?}"))?;
            save(out, &h)?;
            println!("manual edit at {slot}");
        }
        [cmd, p, out] if cmd == "extract" => save(out, history(p)?.active())?,
        [cmd, p, k, v, old, out] if cmd == "rate" => {
            let mut mem: PreferenceMemory = if old == "-" {
                PreferenceMemory::default()
            } else {
                decode(old)?
            };
            let liked = match v.as_str() {
                "like" => true,
                "dislike" => false,
                _ => return Err("expected like or dislike".into()),
            };
            mem.rate(get(&archive(p)?, k)?.features, liked);
            save(out, &mem)?;
        }
        [cmd, p, memory] if cmd == "rank" => {
            let mem: PreferenceMemory = decode(memory)?;
            let mut scores: Vec<_> = archive(p)?
                .bins
                .into_iter()
                .map(|(bin, elite)| (bin, mem.score(elite.features), elite.candidate.genome.id))
                .collect();
            scores.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            for (bin, s, id) in scores {
                println!("{bin:02} preference={s:.4} {id}");
            }
        }
        [cmd, p] if cmd == "forget" => {
            let _: PreferenceMemory = decode(p)?;
            fs::remove_file(p)?;
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}
fn main() {
    if let Err(e) = execute(&std::env::args().skip(1).collect::<Vec<_>>()) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
