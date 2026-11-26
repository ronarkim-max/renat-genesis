//! Preregistered offline comparison. Do not shift the criterion after observing results.
//! Train on 1..=10, evaluate on 101..=110, 32 compiled candidate renditions per
//! seed and arm. Pass only for strictly higher held-out median coverage than both
//! baselines, validity within 5 percentage points and node-frame cost within +10%.
use genesis_core::{
    evolution::{bin, Archive, Candidate, Policy, Protection, Sequence, ACTIONS},
    ir::Genome,
};
use serde::Serialize;
use std::{collections::BTreeMap, fs, path::Path, time::Instant};

const BUDGET: usize = 32;
const ATTEMPTS: usize = 1024;

#[derive(Clone, Copy, Debug)]
enum Strategy {
    RoundRobin,
    Uniform,
    Learned,
    Mixture(usize),
}

#[derive(Serialize)]
struct Report {
    seed: u64,
    strategy: String,
    rendered: usize,
    audio_frames: usize,
    proposals: usize,
    valid: usize,
    coverage: usize,
    minimum_bin_distance_mean: f64,
    node_frames: usize,
    elapsed_us: u128,
    process_cpu_ticks: Option<u64>,
    actions: [usize; 5],
    reasons: BTreeMap<String, usize>,
}

// Linux /proc uses _SC_CLK_TCK units. Other platforms omit the CPU counter.
fn process_cpu_ticks() -> Option<u64> {
    let record = fs::read_to_string("/proc/self/stat").ok()?;
    let mut fields = record.rsplit_once(") ")?.1.split_whitespace();
    let user: u64 = fields.nth(11)?.parse().ok()?;
    let system: u64 = fields.next()?.parse().ok()?;
    user.checked_add(system)
}

fn run(
    seed: u64,
    strategy: Strategy,
    training: bool,
    policy: &mut Policy,
    initial: &[Genome],
) -> (Report, Archive) {
    let before = Instant::now();
    let start_cpu = process_cpu_ticks();
    let mut rng = Sequence(seed);
    let mut selection = Sequence(seed ^ 0x862fe);
    let mut archive = Archive::default();
    let mut report = Report {
        seed,
        strategy: format!("{strategy:?}"),
        rendered: 0,
        audio_frames: 0,
        proposals: 0,
        valid: 0,
        coverage: 0,
        minimum_bin_distance_mean: 0.0,
        node_frames: 0,
        elapsed_us: 0,
        process_cpu_ticks: None,
        actions: [0; 5],
        reasons: BTreeMap::new(),
    };
    while report.rendered < BUDGET && report.proposals < ATTEMPTS {
        let index = match strategy {
            Strategy::RoundRobin => report.proposals % 5,
            Strategy::Uniform => selection.index(5),
            Strategy::Learned => policy.choose(&mut selection),
            Strategy::Mixture(i) => {
                let weights = MIXTURES[i];
                let mut draw = selection.index(weights.iter().sum());
                weights
                    .iter()
                    .position(|&w| {
                        if draw < w {
                            true
                        } else {
                            draw -= w;
                            false
                        }
                    })
                    .unwrap()
            }
        };
        let child = archive.propose(initial, ACTIONS[index], &mut rng, &Protection::default());
        report.actions[index] += 1;
        report.proposals += 1;
        let mut reward = -1.;
        let measured = child.and_then(|c: Candidate| {
            report.rendered += 1;
            report.audio_frames += 3 * 4096;
            // Conservative full-battery budget, including rejected renders.
            let graph_cost = c.genome.graph.nodes.len() * 4096 * 6;
            report.node_frames += graph_cost;
            let prior_bins: Vec<u8> = archive.bins.keys().copied().collect();
            archive.offer(c).map(|(features, improved)| {
                report.valid += 1;
                let key = bin(features);
                let distance = prior_bins
                    .iter()
                    .map(|&other| {
                        let (dx, dy) = (
                            i16::from(key % 8) - i16::from(other % 8),
                            i16::from(key / 8) - i16::from(other / 8),
                        );
                        f64::from(dx * dx + dy * dy).sqrt()
                    })
                    .min_by(f64::total_cmp)
                    .unwrap_or(0.);
                report.minimum_bin_distance_mean += distance;
                reward =
                    if improved { 1.0 } else { 0.0 } - graph_cost as f64 / (32. * 4096. * 6.) * 0.1;
            })
        });
        if let Err(reason) = measured {
            *report.reasons.entry(format!("{reason:?}")).or_default() += 1;
        }
        if training {
            policy.observe(index, reward);
        }
    }
    assert_eq!(
        report.rendered, BUDGET,
        "attempt ceiling reached; comparison cannot claim equal budget"
    );
    report.coverage = archive.bins.len();
    report.minimum_bin_distance_mean /= report.valid.max(1) as f64;
    report.elapsed_us = before.elapsed().as_micros();
    report.process_cpu_ticks = process_cpu_ticks()
        .zip(start_cpu)
        .and_then(|(end, start)| end.checked_sub(start));
    (report, archive)
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    (values[(n - 1) / 2] + values[n / 2]) / 2.
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let initial: Vec<Genome> = [
        include_str!("../../../fixtures/genomes/fm.json"),
        include_str!("../../../fixtures/genomes/ring.json"),
        include_str!("../../../fixtures/genomes/sine.json"),
    ]
    .iter()
    .map(|s| serde_json::from_str(s))
    .collect::<Result<_, _>>()?;
    let output = std::env::args_os()
        .nth(1)
        .ok_or("provide an unused evidence directory path")?;
    let output = Path::new(&output);
    fs::create_dir(output)?;
    if std::env::args().nth(2).as_deref() == Some("--portfolio") {
        return portfolio(output, &initial);
    }
    let mut policy = Policy::default();
    let baseline = serde_json::to_vec_pretty(&policy)?;
    fs::write(output.join("baseline-policy.json"), &baseline)?;
    let mut training = Vec::new();
    for seed in 1..=10 {
        let report = run(seed, Strategy::Learned, true, &mut policy, &initial).0;
        training.push((report, policy.clone()));
    }
    fs::write(
        output.join("training.json"),
        serde_json::to_vec_pretty(&training)?,
    )?;
    fs::write(
        output.join("policy.json"),
        serde_json::to_vec_pretty(&policy)?,
    )?;
    let mut heldout = Vec::new();
    for seed in 101..=110 {
        for strategy in [Strategy::RoundRobin, Strategy::Uniform, Strategy::Learned] {
            let (report, archive) = run(seed, strategy, false, &mut policy, &initial);
            if seed == 101 && matches!(strategy, Strategy::Learned) {
                let bytes = serde_json::to_vec_pretty(&archive)?;
                Archive::load(&bytes).map_err(|e| format!("archive validation: {e:?}"))?;
                fs::write(output.join("example-archive.json"), bytes)?;
            }
            heldout.push(report);
        }
    }
    fs::write(
        output.join("heldout.json"),
        serde_json::to_vec_pretty(&heldout)?,
    )?;
    let mut rows = Vec::new();
    for name in ["RoundRobin", "Uniform", "Learned"] {
        let arm: Vec<_> = heldout.iter().filter(|r| r.strategy == name).collect();
        let coverage = median(arm.iter().map(|r| r.coverage as f64).collect());
        let valid = arm.iter().map(|r| r.valid).sum::<usize>() as f64
            / arm.iter().map(|r| r.proposals).sum::<usize>() as f64;
        let cost = arm.iter().map(|r| r.node_frames).sum::<usize>() as f64;
        let micros = arm.iter().map(|r| r.elapsed_us).sum::<u128>();
        println!("{name}: median_bins={coverage:.1} overall_valid={valid:.4} total_node_frames={cost} us={micros}");
        rows.push((coverage, valid, cost));
    }
    let (c, v, k) = rows[2];
    let passed = rows[..2]
        .iter()
        .all(|&(base, valid, cost)| c > base && v >= valid - 0.05 && k <= cost * 1.10);
    println!("heldout criterion passed={passed}; cost gate uses conservative graph-node × frame budget; actual wall time reported separately");
    if !passed {
        policy = Policy::restore(&baseline).map_err(|e| format!("rollback: {e:?}"))?;
    }
    fs::write(
        output.join("active-policy.json"),
        serde_json::to_vec_pretty(&policy)?,
    )?;
    Ok(())
}

// v2 search-space and evaluation protocol frozen before using seeds 301..=310.
// Each row retains positive exploration for all structural edits.
const MIXTURES: [[usize; 5]; 10] = [
    [1, 1, 1, 1, 1],
    [1, 1, 4, 1, 3],
    [1, 1, 3, 1, 6],
    [2, 1, 3, 1, 3],
    [1, 2, 3, 2, 2],
    [2, 2, 2, 1, 3],
    [4, 1, 2, 1, 2],
    [2, 1, 5, 1, 1],
    [1, 3, 2, 2, 2],
    [1, 1, 2, 4, 2],
];

#[derive(Serialize)]
struct Arm {
    median_bins: f64,
    valid_fraction: f64,
    node_frames: usize,
    total_bins: usize,
}
fn metrics(reports: &[Report]) -> Arm {
    Arm {
        median_bins: median(reports.iter().map(|r| r.coverage as f64).collect()),
        valid_fraction: reports.iter().map(|r| r.valid).sum::<usize>() as f64
            / reports.iter().map(|r| r.proposals).sum::<usize>() as f64,
        node_frames: reports.iter().map(|r| r.node_frames).sum(),
        total_bins: reports.iter().map(|r| r.coverage).sum(),
    }
}
fn within_margins(a: &Arm, b: &Arm) -> bool {
    a.valid_fraction >= b.valid_fraction - 0.05
        && (a.node_frames as f64) <= b.node_frames as f64 * 1.10
}
fn portfolio(output: &Path, initial: &[Genome]) -> Result<(), Box<dyn std::error::Error>> {
    let mut state = Policy::default();
    let mut trial = |strategy, first| -> Vec<Report> {
        (first..first + 10)
            .map(|seed| run(seed, strategy, false, &mut state, initial).0)
            .collect()
    };
    let train_fixed = trial(Strategy::RoundRobin, 201);
    let train_uniform = trial(Strategy::Uniform, 201);
    let fixed = metrics(&train_fixed);
    let uniform = metrics(&train_uniform);
    let mut winner = None;
    let mut training = vec![train_fixed, train_uniform];
    for i in 0..MIXTURES.len() {
        let reports = trial(Strategy::Mixture(i), 201);
        let m = metrics(&reports);
        // Rank complete episodes by total occupied bins. Reject policy mixtures
        // violating the independent feasibility margins on training seeds.
        if within_margins(&m, &fixed)
            && within_margins(&m, &uniform)
            && winner.is_none_or(|(_, score)| m.total_bins > score)
        {
            winner = Some((i, m.total_bins));
        }
        training.push(reports);
    }
    let chosen = winner.map_or(0, |(i, _)| i);
    fs::write(
        output.join("training.json"),
        serde_json::to_vec_pretty(&training)?,
    )?;
    fs::write(
        output.join("mixtures.json"),
        serde_json::to_vec_pretty(&MIXTURES)?,
    )?;
    fs::write(
        output.join("trained-policy.json"),
        serde_json::to_vec_pretty(&MIXTURES[chosen])?,
    )?;
    let heldout = vec![
        trial(Strategy::RoundRobin, 301),
        trial(Strategy::Uniform, 301),
        trial(Strategy::Mixture(chosen), 301),
    ];
    let scores: Vec<_> = heldout.iter().map(|rows| metrics(rows)).collect();
    let learned = &scores[2];
    let passed = scores[..2].iter().all(|baseline| {
        learned.median_bins > baseline.median_bins && within_margins(learned, baseline)
    });
    let active = if passed { chosen } else { 0 };
    fs::write(
        output.join("heldout.json"),
        serde_json::to_vec_pretty(&heldout)?,
    )?;
    fs::write(
        output.join("active-policy.json"),
        serde_json::to_vec_pretty(&MIXTURES[active])?,
    )?;
    for (arm, m) in ["RoundRobin", "Uniform", "TrainedMixture"]
        .into_iter()
        .zip(scores)
    {
        println!(
            "{arm}: median_bins={:.1} total_bins={} valid_fraction={:.4} node_frames={}",
            m.median_bins, m.total_bins, m.valid_fraction, m.node_frames
        );
    }
    println!(
        "training winner={chosen} {:?} heldout criterion passed={passed} active={active}",
        MIXTURES[chosen]
    );
    Ok(())
}
