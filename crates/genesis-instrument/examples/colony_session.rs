//! Reproduce a bounded three-generation performance and its frozen reference.
use genesis_core::dsp::{Event, Midi};
use genesis_instrument::{
    bank::factory_patch,
    colony::{
        schedule::{Budget, Policy, Session},
        Constraints,
    },
    ecology::{Activity, Response, Rule, RuleGenome, Sensor},
};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::Path,
    sync::atomic::AtomicBool,
};

fn write_wave(path: &Path, audio: &[[f32; 2]], rate: u32) -> io::Result<()> {
    let mut file = io::BufWriter::new(File::create_new(path)?);
    let size = audio.len() as u32 * 4;
    file.write_all(b"RIFF")?;
    file.write_all(&(36 + size).to_le_bytes())?;
    file.write_all(b"WAVEfmt ")?;
    file.write_all(&16u32.to_le_bytes())?;
    file.write_all(&[1, 0, 2, 0])?;
    file.write_all(&rate.to_le_bytes())?;
    file.write_all(&(rate * 4).to_le_bytes())?;
    file.write_all(&[4, 0, 16, 0])?;
    file.write_all(b"data")?;
    file.write_all(&size.to_le_bytes())?;
    for &frame in audio {
        for x in frame {
            file.write_all(&((x * 32767.).round() as i16).to_le_bytes())?;
        }
    }
    file.flush()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() != 3 || args[1] != "--autonomous" {
        return Err("usage: colony_session --autonomous NEW_DIRECTORY".into());
    }
    let out = Path::new(&args[2]);
    fs::create_dir(out)?;
    let mut original = factory_patch(1).unwrap();
    original.rules = original
        .organisms
        .iter()
        .map(|_| RuleGenome {
            version: 1,
            activity: Activity::RisingCrossings,
            rules: vec![Rule {
                sensor: Sensor::Neighbours,
                response: Response::ReceiveDepth,
                threshold: 0.2,
                weight: 0.9,
            }],
        })
        .collect();
    let budget = Budget {
        sample_rate: 24000,
        interval_frames: 24000,
        generations: 3,
        proposals_per_generation: 32,
        wall_limit_ms: 120000,
    };
    let mut session = Session::new(
        original.clone(),
        Policy::Autonomous,
        budget.clone(),
        42,
        Constraints::default(),
    )?;
    let frozen = Session::new(
        original,
        Policy::Frozen,
        budget.clone(),
        42,
        Constraints::default(),
    )?;
    session.advance(72000, false, &AtomicBool::new(false))?;
    for event in session.events() {
        let birth = event.patch.lineage.last().unwrap();
        println!("sample={} generation={} population={} child={} retirement={:?} behavior_rules={} rejected={:?}",
            event.sample,birth.generation,event.patch.organisms.len(),birth.species,birth.retired,
            birth.inherited_rules.as_ref().map_or(0,|r|r.rules.len()),event.rejected);
    }
    let log = session.save()?;
    File::create_new(out.join("adoptions.json"))?.write_all(&log)?;
    let reopened = Session::load(&log)?;
    let mut score = Vec::new();
    for (i, note) in [
        52, 59, 62, 67, 50, 57, 60, 69, 55, 62, 65, 71, 48, 55, 60, 64,
    ]
    .into_iter()
    .enumerate()
    {
        score.push(Event {
            frame: i * 6000,
            midi: Midi::NoteOn {
                note,
                velocity: (80 + i % 32) as u8,
            },
        });
        score.push(Event {
            frame: i * 6000 + 5200,
            midi: Midi::NoteOff { note },
        });
    }
    File::create_new(out.join("score.json"))?.write_all(&serde_json::to_vec_pretty(&score)?)?;
    let render = |s: &Session| -> Result<Vec<_>, String> {
        let mut audio = Vec::new();
        s.render(110000, &score, |f| audio.push(f))?;
        Ok(audio)
    };
    let audio = render(&reopened)?;
    assert_eq!(audio, render(&session)?);
    let reference = render(&frozen)?;
    assert_eq!(&audio[..24000], &reference[..24000]);
    let mut diffs = Vec::new();
    for section in [24000..48000, 48000..72000, 72000..96000] {
        let nr = section.len();
        let diff = audio[section.clone()]
            .iter()
            .zip(&reference[section])
            .flat_map(|(a, b)| [a[0] - b[0], a[1] - b[1]])
            .map(|x| f64::from(x).powi(2))
            .sum::<f64>();
        let rms = (diff / (2 * nr) as f64).sqrt();
        if rms < 1e-5 {
            return Err("inaudible generation comparison".into());
        }
        diffs.push(rms);
    }
    write_wave(&out.join("replay.wav"), &audio, budget.sample_rate)?;
    write_wave(&out.join("frozen.wav"), &reference, budget.sample_rate)?;
    println!("Repeated save/reopen bounce equal. Pre-adoption prefix equal. Difference RMS by section: {diffs:?}");
    Ok(())
}
