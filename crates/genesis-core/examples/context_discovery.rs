//! Run the version-3 discovery protocol into a fresh evidence directory.
use genesis_core::evolution::{
    bin, evaluate, Action, Archive, Candidate, Protection, Sequence, ACTIONS,
};
use genesis_core::ir::Genome;
use genesis_core::meta::{retained_proposal, Configuration, ContextPolicy, ContextSelector};
use serde::Serialize;
use std::{collections::BTreeMap, fs, path::Path, time::Instant};
type Error = Box<dyn std::error::Error>;
const BUDGET: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
enum Arm {
    Uniform,
    Fixed,
    RoundRobin,
    Context,
}
const BASELINES: [Arm; 3] = [Arm::Uniform, Arm::Fixed, Arm::RoundRobin];

#[derive(Serialize)]
struct Run {
    seed: u64,
    arm: Arm,
    config: Option<Configuration>,
    proposals: usize,
    structural_valid: usize,
    renders: usize,
    frames: usize,
    audio_valid: usize,
    bins: usize,
    node_frames: usize,
    wall_us: u128,
    cpu_ns: u64,
    selected: [usize; 5],
    new_bins: [usize; 5],
    reasons: BTreeMap<String, usize>,
    // Index of operator, descriptor cell (-1 = failed), and empty-bin reward.
    trace: Vec<(usize, i16, bool)>,
}

// In this single-threaded harness all benchmark work is on the calling thread.
// Linux's first schedstat field counts actual time on CPU in nanoseconds.
fn cpu() -> Result<u64, Error> {
    Ok(fs::read_to_string("/proc/thread-self/schedstat")?
        .split_whitespace()
        .next()
        .ok_or("missing Linux CPU counter")?
        .parse()?)
}

fn run(
    seed: u64,
    arm: Arm,
    policy: &ContextPolicy,
    config: Configuration,
    founders: &[Genome],
    mut training: Option<&mut ContextPolicy>,
    retain_founders: bool,
) -> Result<Run, Error> {
    let started = Instant::now();
    let cpu_start = cpu()?;
    let mut selector = ContextSelector::new(policy, config).map_err(|e| format!("{e:?}"))?;
    let mut pool = Sequence(seed);
    let mut choice = Sequence(seed ^ 0x862fe);
    let mut archive = Archive::default();
    let mut result = Run {
        seed,
        arm,
        config: (arm == Arm::Context).then_some(config),
        proposals: 0,
        structural_valid: 0,
        renders: 0,
        frames: 0,
        audio_valid: 0,
        bins: 0,
        node_frames: 0,
        wall_us: 0,
        cpu_ns: 0,
        selected: [0; 5],
        new_bins: [0; 5],
        reasons: BTreeMap::new(),
        trace: Vec::with_capacity(BUDGET),
    };
    for step in 0..BUDGET {
        let mut options = Vec::<(Action, Candidate)>::with_capacity(5);
        for a in ACTIONS {
            result.proposals += 1;
            let proposal = if retain_founders {
                retained_proposal(&archive, founders, a, &mut pool, &Protection::default())
            } else {
                archive.propose(founders, a, &mut pool, &Protection::default())
            };
            match proposal {
                Ok(c) => {
                    options.push((a, c));
                    result.structural_valid += 1;
                }
                Err(e) => {
                    *result
                        .reasons
                        .entry(format!("structure/{e:?}"))
                        .or_default() += 1
                }
            }
        }
        result.renders += 1;
        result.frames += 3 * 4096;
        if options.is_empty() {
            evaluate(&founders[0]).map_err(|e| format!("invalid fixture: {e:?}"))?;
            result.node_frames += founders[0].graph.nodes.len() * 6 * 4096;
            *result.reasons.entry("empty shortlist".into()).or_default() += 1;
            continue;
        }
        let selected = match arm {
            Arm::Uniform => choice.index(options.len()),
            Arm::Context => selector.choose(&options, &archive, &mut choice).unwrap(),
            Arm::Fixed | Arm::RoundRobin => {
                let start = if arm == Arm::Fixed { 2 } else { step % 5 };
                options
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, (op, _))| (*op as usize + 5 - start) % 5)
                    .unwrap()
                    .0
            }
        };
        let (a, c) = options.swap_remove(selected);
        let idx = a as usize;
        result.selected[idx] += 1;
        result.node_frames += c.genome.graph.nodes.len() * 6 * 4096;
        let before = archive.bins.len();
        let retained = training.is_some().then(|| c.clone());
        let class = match archive.offer(c) {
            Ok((f, _)) => {
                result.audio_valid += 1;
                Some(bin(f))
            }
            Err(e) => {
                *result.reasons.entry(format!("audio/{e:?}")).or_default() += 1;
                None
            }
        };
        let filled = archive.bins.len() > before;
        result.new_bins[idx] += usize::from(filled);
        result
            .trace
            .push((idx, class.map(i16::from).unwrap_or(-1), filled));
        if let (Some(t), Some(candidate)) = (training.as_deref_mut(), retained) {
            t.observe(&candidate, a, class)
                .map_err(|e| format!("training: {e:?}"))?;
        }
    }
    result.bins = archive.bins.len();
    result.cpu_ns = cpu()?.saturating_sub(cpu_start);
    result.wall_us = started.elapsed().as_micros();
    Ok(result)
}

fn median(values: &[usize]) -> f64 {
    let mut ordered = values.to_vec();
    ordered.sort_unstable();
    (ordered[(ordered.len() - 1) / 2] + ordered[ordered.len() / 2]) as f64 / 2.
}
#[derive(Debug, Serialize)]
struct Stats {
    median: f64,
    total_bins: usize,
    total_nodes: usize,
    cpu_ns: u64,
    wall_us: u128,
    valid_fraction: f64,
    structural_fraction: f64,
}
impl Stats {
    fn from(rows: &[Run]) -> Self {
        let values: Vec<_> = rows.iter().map(|r| r.bins).collect();
        Self {
            median: median(&values),
            total_bins: values.iter().sum(),
            total_nodes: rows.iter().map(|r| r.node_frames).sum(),
            cpu_ns: rows.iter().map(|r| r.cpu_ns).sum(),
            wall_us: rows.iter().map(|r| r.wall_us).sum(),
            valid_fraction: rows.iter().map(|r| r.audio_valid).sum::<usize>() as f64
                / rows.iter().map(|r| r.renders).sum::<usize>() as f64,
            structural_fraction: rows.iter().map(|r| r.structural_valid).sum::<usize>() as f64
                / rows.iter().map(|r| r.proposals).sum::<usize>() as f64,
        }
    }
    fn feasible_against(&self, b: &Self) -> bool {
        self.total_nodes as f64 <= 1.1 * b.total_nodes as f64
            && self.cpu_ns as f64 <= 1.25 * b.cpu_ns as f64
            && self.valid_fraction + 0.05 >= b.valid_fraction
            && self.structural_fraction + 0.05 >= b.structural_fraction
    }
}
#[derive(Serialize, Debug)]
struct Contrast {
    baseline: Arm,
    paired_differences: Vec<i32>,
    mean: f64,
    ci95: [f64; 2],
}
fn contrast(a: &[Run], b: &[Run]) -> Contrast {
    let diff: Vec<_> = a
        .iter()
        .zip(b)
        .map(|(x, y)| {
            assert_eq!(x.seed, y.seed);
            x.bins as i32 - y.bins as i32
        })
        .collect();
    let n = diff.len();
    let mut rng = Sequence(0xaf92703);
    let mut sampled: Vec<_> = (0..10_000)
        .map(|_| (0..n).map(|_| diff[rng.index(n)]).sum::<i32>() as f64 / n as f64)
        .collect();
    sampled.sort_by(f64::total_cmp);
    Contrast {
        baseline: b[0].arm,
        mean: diff.iter().sum::<i32>() as f64 / n as f64,
        paired_differences: diff,
        ci95: [sampled[249], sampled[9749]],
    }
}

fn write(out: &Path, name: &str, value: &impl Serialize) -> Result<(), Error> {
    fs::write(out.join(name), serde_json::to_vec(value)?)?;
    Ok(())
}

// Interleave arms cyclically per seed, so all timing arms experience cold/warm phases.
fn evaluate_arms(
    seeds: std::ops::RangeInclusive<u64>,
    arms: &[(Arm, Configuration)],
    policy: &ContextPolicy,
    founders: &[Genome],
    retain_founders: bool,
) -> Result<Vec<Vec<Run>>, Error> {
    let mut reports: Vec<Vec<Run>> = (0..arms.len()).map(|_| Vec::new()).collect();
    for seed in seeds {
        for offset in 0..arms.len() {
            let slot = (seed as usize + offset) % arms.len();
            let (arm, config) = arms[slot];
            reports[slot].push(run(
                seed,
                arm,
                policy,
                config,
                founders,
                None,
                retain_founders,
            )?);
        }
    }
    Ok(reports)
}

fn main() -> Result<(), Error> {
    let out = std::env::args_os()
        .nth(1)
        .ok_or("provide a fresh evidence directory")?;
    let out = Path::new(&out);
    let retain_founders = match std::env::args().nth(2).as_deref() {
        Some("--retain-founders") => true,
        None => false,
        _ => return Err("unknown protocol option".into()),
    };
    fs::create_dir(out)?;
    let founders: Vec<Genome> = [
        include_str!("../../../fixtures/genomes/sine.json"),
        include_str!("../../../fixtures/genomes/ring.json"),
        include_str!("../../../fixtures/genomes/fm.json"),
    ]
    .iter()
    .map(|s| serde_json::from_str(s))
    .collect::<Result<_, _>>()?;
    let default = Configuration {
        neighbors: 4,
        cost_penalty: 0.06,
    };
    let blank = ContextPolicy::default();
    let mut policy = ContextPolicy::default();
    let mut train = Vec::new();
    let train_seeds = if retain_founders {
        40001..=40020
    } else {
        10001..=10020
    };
    for seed in train_seeds {
        train.push(run(
            seed,
            Arm::Uniform,
            &blank,
            default,
            &founders,
            Some(&mut policy),
            retain_founders,
        )?);
    }
    write(out, "training.json", &train)?;
    write(out, "trained.json", &policy)?;
    write(out, "baseline.json", &blank)?;
    let policy = ContextPolicy::restore(&fs::read(out.join("trained.json"))?)
        .map_err(|e| format!("checkpoint: {e:?}"))?;
    let mut arms: Vec<_> = BASELINES.iter().map(|&arm| (arm, default)).collect();
    for k in [4, 12] {
        for cost in [0.06, 0.20] {
            arms.push((
                Arm::Context,
                Configuration {
                    neighbors: k,
                    cost_penalty: cost,
                },
            ));
        }
    }
    let val = if retain_founders {
        50001..=50020
    } else {
        20001..=20010
    };
    let validation = evaluate_arms(val, &arms, &policy, &founders, retain_founders)?;
    write(out, "validation.json", &validation)?;
    let stats: Vec<_> = validation.iter().map(|rows| Stats::from(rows)).collect();
    let (selected, feasible) = (3..arms.len())
        .map(|i| (i, stats[..3].iter().all(|b| stats[i].feasible_against(b))))
        .max_by_key(|&(i, f)| {
            (
                f,
                stats[i].total_bins,
                std::cmp::Reverse(stats[i].total_nodes),
                std::cmp::Reverse(i),
            )
        })
        .unwrap();
    let config = arms[selected].1;
    let mut test_arms = arms[..3].to_vec();
    test_arms.push((Arm::Context, config));
    let held_seeds = if retain_founders {
        60001..=60024
    } else {
        30001..=30024
    };
    let held = evaluate_arms(held_seeds, &test_arms, &policy, &founders, retain_founders)?;
    write(out, "heldout.json", &held)?;
    let measured: Vec<_> = held.iter().map(|rows| Stats::from(rows)).collect();
    let contrasts: Vec<_> = held[..3]
        .iter()
        .map(|rows| contrast(&held[3], rows))
        .collect();
    let pass = feasible
        && measured[..3].iter().zip(&contrasts).all(|(b, e)| {
            measured[3].median > b.median && measured[3].feasible_against(b) && e.ci95[0] > 0.
        });
    write(out, "heldout-stats.json", &measured)?;
    write(out, "contrasts.json", &contrasts)?;
    write(out, "validation-stats.json", &stats)?;
    write(out, "config.json", &config)?;
    write(out, "active.json", if pass { &policy } else { &blank })?;
    println!(
        "training observations={} cpu_ms={} wall_ms={}",
        policy.len(),
        Stats::from(&train).cpu_ns / 1_000_000,
        Stats::from(&train).wall_us / 1000
    );
    println!("validation selected={config:?} feasible={feasible}; heldout arms use {} renders and {} proposals each across 24 seeds",24*BUDGET,24*BUDGET*5);
    for (i, m) in measured.iter().enumerate() {
        println!("{:?} median={} coverage_sum={} node_frames={} cpu_ms={} wall_ms={} valid={:.4} structural_valid={:.4}",test_arms[i].0,m.median,m.total_bins,m.total_nodes,m.cpu_ns/1_000_000,m.wall_us/1000,m.valid_fraction,m.structural_fraction);
    }
    for delta in contrasts {
        println!(
            "paired vs {:?}: mean={:.3} 95%CI={:?}",
            delta.baseline, delta.mean, delta.ci95
        );
    }
    println!("heldout_gate_passed={pass}");
    Ok(())
}
