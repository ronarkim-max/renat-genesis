//! Non-real-time contextual operator selection, independent of personal feedback.
//! Training records contain numeric structure summaries and observed descriptor
//! classes. The caller owns the policy checkpoint, the archive and all genomes.
use crate::evolution::{
    Action, Archive, Candidate, EvolutionError, Protection, Sequence, FEATURE_VERSION,
};
use crate::ir::{Genome, Operator, MAX_NODES};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const POLICY_VERSION: u16 = 3;
const MAX_RECORDS: usize = 2048;
const CONTEXT_SIZE: usize = 24;
type Context = [i16; CONTEXT_SIZE];

/// Quantized operator counts, transfer-path depth, parameter and connectivity
/// summaries. Names, hashes, samples, historical IDs and user choices are absent.
fn context(genome: &Genome, action: Action) -> Context {
    let mut x = [0; CONTEXT_SIZE];
    let graph = &genome.graph;
    // Account for stereo output routing. Trace bounded shortest distances back
    // from the outputs, excluding dormant/disconnected nodes.
    let mut distance = BTreeMap::new();
    let mut queue =
        std::collections::VecDeque::from([(graph.stereo[0], 0i16), (graph.stereo[1], 0)]);
    while let Some((id, depth)) = queue.pop_front() {
        if distance.contains_key(&id) {
            continue;
        }
        distance.insert(id, depth);
        for e in graph.edges.iter().filter(|e| e.to == id) {
            queue.push_back((e.from, depth + 1));
        }
    }
    for node in &graph.nodes {
        let Some(&depth) = distance.get(&node.id) else {
            continue;
        };
        let weight = 16 / (1 + depth / 2);
        match node.operator {
            Operator::Sine { ratio } | Operator::Triangle { ratio } => {
                let triangle = matches!(node.operator, Operator::Triangle { .. });
                x[usize::from(triangle)] += 16;
                x[2 + usize::from(triangle)] += weight;
                let pitch = (ratio.log2() * 8.).round() as i16;
                x[4] += pitch * weight / 8;
                x[5] = x[5].max(pitch);
            }
            Operator::PhaseMod { radians } => {
                x[6] += 16;
                x[7] += (radians * weight as f32 * 0.5).round() as i16;
            }
            Operator::Ring => {
                x[8] += 16;
                x[9] += weight;
            }
            Operator::Mix | Operator::Add => {
                x[10] += 16;
            }
            Operator::LowPass { hz } => {
                x[11] += 12;
                x[12] += ((hz / 1000.).log2() * 6.).round() as i16;
            }
            Operator::Gain { linear } => x[13] += (linear * 8.).round() as i16,
            Operator::Noise => x[14] += 24,
            Operator::Neighbor => x[15] += 16,
            Operator::Vca => x[16] += 3,
            Operator::Pitch | Operator::Velocity | Operator::Gate | Operator::Adsr { .. } => {}
            _ => x[17] += 16,
        }
        x[18] = x[18].max(depth * 3);
    }
    x[19] = graph.edges.len() as i16;
    x[20] = graph.nodes.len() as i16;
    x[21] = ((action as u8) as i16) * 2;
    x[22] = graph
        .edges
        .iter()
        .filter(|e| {
            graph
                .edges
                .iter()
                .filter(|other| other.from == e.from)
                .count()
                > 1
        })
        .count() as i16
        * 2;
    x[23] = i16::from(graph.stereo[0] != graph.stereo[1]) * 4;
    x
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    context: Context,
    bin: Option<u8>,
}

#[derive(Clone, Serialize)]
pub struct ContextPolicy {
    version: u16,
    feature_version: u16,
    observations: Vec<Observation>,
}

impl Default for ContextPolicy {
    fn default() -> Self {
        Self {
            version: POLICY_VERSION,
            feature_version: FEATURE_VERSION,
            observations: Vec::new(),
        }
    }
}

impl ContextPolicy {
    pub fn observe(
        &mut self,
        c: &Candidate,
        a: Action,
        class: Option<u8>,
    ) -> Result<(), EvolutionError> {
        if class.is_some_and(|id| id >= 64)
            || self.observations.len() >= MAX_RECORDS
            || c.genome.graph.nodes.len() > MAX_NODES
        {
            return Err(EvolutionError::InvalidRecord);
        }
        crate::ir::compile(&c.genome)?;
        self.observations.push(Observation {
            context: context(&c.genome, a),
            bin: class,
        });
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.observations.len()
    }
    pub fn is_empty(&self) -> bool {
        self.observations.is_empty()
    }

    pub fn restore(bytes: &[u8]) -> Result<Self, EvolutionError> {
        if bytes.len() > 1024 * 1024 {
            return Err(EvolutionError::InvalidRecord);
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Stored {
            version: u16,
            feature_version: u16,
            observations: Vec<Observation>,
        }
        let stored: Stored =
            serde_json::from_slice(bytes).map_err(|_| EvolutionError::InvalidRecord)?;
        let p = Self {
            version: stored.version,
            feature_version: stored.feature_version,
            observations: stored.observations,
        };
        if p.version != POLICY_VERSION
            || p.feature_version != FEATURE_VERSION
            || p.observations.len() > MAX_RECORDS
            || p.observations.iter().any(|o| {
                o.bin.is_some_and(|b| b >= 64)
                    || o.context.iter().any(|&v| !(-8192..=8192).contains(&v))
            })
        {
            return Err(EvolutionError::InvalidRecord);
        }
        Ok(p)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Configuration {
    pub neighbors: usize,
    pub cost_penalty: f32,
}

pub struct ContextSelector<'a> {
    policy: &'a ContextPolicy,
    config: Configuration,
    // Cached distributions depend only on the frozen policy; scores use the
    // live archive at each decision. Bound the session-local scratch cache.
    predictions: BTreeMap<Context, Vec<(Option<u8>, f32)>>,
}

impl<'a> ContextSelector<'a> {
    pub fn new(policy: &'a ContextPolicy, config: Configuration) -> Result<Self, EvolutionError> {
        if !(1..=32).contains(&config.neighbors) || !(0.0..=1.0).contains(&config.cost_penalty) {
            return Err(EvolutionError::InvalidRecord);
        }
        Ok(Self {
            policy,
            config,
            predictions: BTreeMap::new(),
        })
    }

    fn forecast(&mut self, key: Context) -> &[(Option<u8>, f32)] {
        if self.predictions.len() >= 4096 {
            self.predictions.clear();
        }
        self.predictions.entry(key).or_insert_with(|| {
            let mut ds: Vec<_> = self
                .policy
                .observations
                .iter()
                .enumerate()
                .map(|(i, o)| {
                    let d: u64 = key
                        .iter()
                        .zip(o.context)
                        .map(|(&a, b)| {
                            let dx = i64::from(a) - i64::from(b);
                            (dx * dx) as u64
                        })
                        .sum();
                    (d, i)
                })
                .collect();
            let k = self.config.neighbors.min(ds.len());
            if k < ds.len() {
                ds.select_nth_unstable(k);
            }
            ds[..k]
                .iter()
                .map(|&(distance, i)| {
                    (
                        self.policy.observations[i].bin,
                        1. / (1. + (distance as f32).sqrt()),
                    )
                })
                .collect()
        })
    }

    /// The exploration floor is applied to the complete shortlist of validated
    /// proposals. No candidate may bypass its independent audio safety gate.
    pub fn choose(
        &mut self,
        choices: &[(Action, Candidate)],
        archive: &Archive,
        random: &mut Sequence,
    ) -> Option<usize> {
        if choices.is_empty() {
            return None;
        }
        if self.policy.is_empty() || random.index(8) == 0 {
            return Some(random.index(choices.len()));
        }
        let visited = archive.bins.keys().fold(0u64, |mask, &i| {
            mask | (1u64.checked_shl(u32::from(i)).unwrap_or(0))
        });
        let penalty = self.config.cost_penalty;
        let start = random.index(choices.len());
        let mut best = (start, f32::NEG_INFINITY);
        for n in 0..choices.len() {
            let i = (n + start) % choices.len();
            let (action, cand) = &choices[i];
            let neighbors = self.forecast(context(&cand.genome, *action));
            let denominator: f32 = neighbors.iter().map(|(_, w)| w).sum();
            let unseen: f32 = neighbors
                .iter()
                .filter(|(label, _)| label.is_some_and(|b| visited & (1u64 << b) == 0))
                .map(|(_, w)| w)
                .sum();
            let utility = unseen / denominator.max(f32::MIN_POSITIVE)
                - penalty * cand.genome.graph.nodes.len() as f32 / MAX_NODES as f32;
            if utility > best.1 {
                best = (i, utility);
            }
        }
        Some(best.0)
    }
}

/// Version 4 emitter: keep an explicit probability of drawing from the seed
/// bank as archive occupancy increases. Parent and donor draws are independent.
pub fn retained_proposal(
    archive: &Archive,
    founders: &[Genome],
    action: Action,
    rng: &mut Sequence,
    locks: &Protection,
) -> Result<Candidate, EvolutionError> {
    if founders.is_empty() {
        return Err(EvolutionError::InvalidRecord);
    }
    let mut source = || -> &Genome {
        if archive.bins.is_empty() || rng.index(2) == 0 {
            &founders[rng.index(founders.len())]
        } else {
            &archive
                .bins
                .values()
                .nth(rng.index(archive.bins.len()))
                .unwrap()
                .candidate
                .genome
        }
    };
    crate::evolution::propose(source(), source(), action, rng.draw(), locks)
}
