//! Non-realtime structural breeding and acoustic evaluation of versioned genomes.
//! All candidate construction, rendering and persistence belong off the audio thread.
use crate::dsp::{Engine, Event, Midi};
use crate::ir::{
    compile, snapshot, CompileError, Edge, Genome, Graph, Node, NodeId, Operator, Port,
    OPERATOR_VERSION,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

type Digest = [u8; 32];

#[derive(Clone, Debug, PartialEq)]
pub enum EvolutionError {
    Graph(CompileError),
    MissingRoot(NodeId),
    IncompatiblePorts,
    Locked,
    Disconnected,
    NoEdit,
    Silent,
    Overload,
    InvalidRecord,
}

impl From<CompileError> for EvolutionError {
    fn from(error: CompileError) -> Self {
        Self::Graph(error)
    }
}

/// A node lock protects its parameters, all upstream dependencies and paths
/// that carry its output to the speakers. An edge lock additionally freezes
/// its source and the connection to the specified destination pin.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Protection {
    pub nodes: Vec<NodeId>,
    pub edges: Vec<Edge>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Edit {
    Manual {
        added: Vec<NodeId>,
        removed: Vec<NodeId>,
        changed: Vec<NodeId>,
        added_edges: Vec<Edge>,
        removed_edges: Vec<Edge>,
        stereo_before: [NodeId; 2],
        stereo_after: [NodeId; 2],
    },
    Import {
        source_parent: Digest,
        source_donor: Option<Digest>,
        source_edit: Box<Edit>,
    },
    Graft {
        replaced: NodeId,
        donor_root: NodeId,
        mapping: BTreeMap<NodeId, NodeId>,
    },
    Insert {
        edge: Edge,
        node: Node,
    },
    Delete {
        node: NodeId,
        replacement: NodeId,
    },
    Replace {
        id: NodeId,
        operator: Operator,
    },
    Rewire {
        edge: Edge,
        source: NodeId,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    pub genome: Genome,
    pub recipient: Digest,
    pub donor: Option<Digest>,
    pub edit: Edit,
    pub seed: u64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Action {
    Insert,
    Delete,
    Replace,
    Rewire,
    Graft,
}
pub const ACTIONS: [Action; 5] = [
    Action::Insert,
    Action::Delete,
    Action::Replace,
    Action::Rewire,
    Action::Graft,
];

fn hash(genome: &Genome) -> Result<Digest, EvolutionError> {
    Ok(snapshot(genome, 0)?.genome_sha256)
}

fn find(graph: &Graph, id: NodeId) -> Result<Node, EvolutionError> {
    graph
        .nodes
        .iter()
        .find(|node| node.id == id)
        .copied()
        .ok_or(EvolutionError::MissingRoot(id))
}

fn closure(graph: &Graph, roots: &[NodeId], upstream: bool) -> BTreeSet<NodeId> {
    let mut seen = BTreeSet::new();
    let mut stack = roots.to_vec();
    while let Some(id) = stack.pop() {
        if seen.insert(id) {
            for edge in &graph.edges {
                if upstream && edge.to == id {
                    stack.push(edge.from);
                }
                if !upstream && edge.from == id {
                    stack.push(edge.to);
                }
            }
        }
    }
    seen
}

impl Protection {
    fn check(&self, parent: &Graph, child: &Graph) -> Result<(), EvolutionError> {
        if self.nodes.is_empty() && self.edges.is_empty() {
            return Ok(());
        }
        if self
            .edges
            .iter()
            .any(|edge| !parent.edges.contains(edge) || !child.edges.contains(edge))
        {
            return Err(EvolutionError::Locked);
        }
        let mut roots = self.nodes.clone();
        roots.extend(self.edges.iter().map(|edge| edge.from));
        let inputs = closure(parent, &roots, true);
        for &id in &inputs {
            if find(parent, id)? != find(child, id).map_err(|_| EvolutionError::Locked)? {
                return Err(EvolutionError::Locked);
            }
        }
        roots.extend(self.edges.iter().map(|edge| edge.to));
        let downstream = closure(parent, &roots, false);
        for edge in &parent.edges {
            if (inputs.contains(&edge.to) || downstream.contains(&edge.from))
                && !child.edges.contains(edge)
            {
                return Err(EvolutionError::Locked);
            }
        }
        for (a, b) in parent.stereo.iter().zip(child.stereo) {
            if downstream.contains(a) && *a != b {
                return Err(EvolutionError::Locked);
            }
        }
        Ok(())
    }
}

fn fresh(graph: &Graph) -> NodeId {
    // At most MAX_NODES real nodes plus one donor cone while constructing a candidate.
    (0..=u32::MAX)
        .find(|id| !graph.nodes.iter().any(|node| node.id == *id))
        .unwrap()
}

fn redirect(graph: &mut Graph, old: NodeId, new: NodeId) {
    for edge in &mut graph.edges {
        if edge.from == old {
            edge.from = new;
        }
    }
    for output in &mut graph.stereo {
        if *output == old {
            *output = new;
        }
    }
}

fn finish(
    parent: &Genome,
    donor: Option<&Genome>,
    mut graph: Graph,
    edit: Edit,
    seed: u64,
    locks: &Protection,
) -> Result<Candidate, EvolutionError> {
    let before = closure(&parent.graph, &parent.graph.stereo, true);
    let after = closure(&graph, &graph.stereo, true);
    // Drop orphaned dependencies of this edit, preserving pre-existing unused nodes.
    graph
        .nodes
        .retain(|node| !before.contains(&node.id) || after.contains(&node.id));
    graph.edges.retain(|e| {
        (!before.contains(&e.from) || after.contains(&e.from))
            && (!before.contains(&e.to) || after.contains(&e.to))
    });
    locks.check(&parent.graph, &graph)?;
    let mut genome = Genome {
        schema_version: parent.schema_version,
        id: String::new(),
        graph,
    };
    let signature = hash(&genome)?;
    use std::fmt::Write;
    genome.id = "species.".to_owned();
    for byte in &signature {
        write!(&mut genome.id, "{byte:02x}").unwrap();
    }
    Ok(Candidate {
        genome,
        recipient: hash(parent)?,
        donor: donor.map(hash).transpose()?,
        edit,
        seed,
    })
}

/// Graft the complete donor signal feeding donor_root onto every old consumer
/// of recipient_root. Shared recipient ancestors survive if still in use.
pub fn crossover(
    recipient: &Genome,
    donor: &Genome,
    recipient_root: NodeId,
    donor_root: NodeId,
    seed: u64,
    locks: &Protection,
) -> Result<Candidate, EvolutionError> {
    compile(recipient)?;
    compile(donor)?;
    let lhs = find(&recipient.graph, recipient_root)?;
    let rhs = find(&donor.graph, donor_root)?;
    if lhs.operator.output() != rhs.operator.output() {
        return Err(EvolutionError::IncompatiblePorts);
    }
    if !closure(&recipient.graph, &recipient.graph.stereo, true).contains(&recipient_root) {
        return Err(EvolutionError::Disconnected);
    }
    let required = closure(&donor.graph, &[donor_root], true);
    let mut graph = recipient.graph.clone();
    let mut mapping = BTreeMap::new();
    for &id in &required {
        let mut node = find(&donor.graph, id)?;
        node.id = fresh(&graph);
        mapping.insert(id, node.id);
        graph.nodes.push(node);
    }
    redirect(&mut graph, recipient_root, mapping[&donor_root]);
    for edge in donor
        .graph
        .edges
        .iter()
        .filter(|edge| required.contains(&edge.to))
    {
        graph.edges.push(Edge {
            from: mapping[&edge.from],
            to: mapping[&edge.to],
            input: edge.input,
        });
    }
    finish(
        recipient,
        Some(donor),
        graph,
        Edit::Graft {
            replaced: recipient_root,
            donor_root,
            mapping,
        },
        seed,
        locks,
    )
}

/// Stable PRNG used by the offline search. No shared or clock-dependent state.
pub struct Sequence(pub u64);
impl Sequence {
    pub fn draw(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    pub fn index(&mut self, n: usize) -> usize {
        ((self.draw() as u128 * n as u128) >> 64) as usize
    }
    fn pick<T: Copy>(&mut self, options: &[T]) -> Result<T, EvolutionError> {
        options
            .get(self.index(options.len()))
            .copied()
            .ok_or(EvolutionError::NoEdit)
    }
}

pub fn propose(
    parent: &Genome,
    donor: &Genome,
    action: Action,
    seed: u64,
    locks: &Protection,
) -> Result<Candidate, EvolutionError> {
    compile(parent)?;
    let mut rng = Sequence(seed);
    let mut graph = parent.graph.clone();
    let connected = closure(&graph, &graph.stereo, true);
    let nodes: Vec<_> = graph
        .nodes
        .iter()
        .filter(|node| connected.contains(&node.id))
        .copied()
        .collect();
    let audio_edges: Vec<_> = graph
        .edges
        .iter()
        .filter(|e| {
            connected.contains(&e.to)
                && nodes
                    .iter()
                    .any(|n| n.id == e.from && n.operator.output() == Port::Audio)
        })
        .copied()
        .collect();
    let edit = match action {
        Action::Insert => {
            let edge = rng.pick(&audio_edges)?;
            let hz = [240.0, 720.0, 2000.0, 4400.0][rng.index(4)];
            let node = Node {
                id: fresh(&graph),
                version: OPERATOR_VERSION,
                operator: Operator::LowPass { hz },
            };
            graph.nodes.push(node);
            graph.edges.retain(|e| *e != edge);
            graph.edges.extend([
                Edge {
                    to: node.id,
                    from: edge.from,
                    input: 0,
                },
                Edge {
                    from: node.id,
                    ..edge
                },
            ]);
            Edit::Insert { edge, node }
        }
        Action::Delete => {
            let candidates: Vec<_> = audio_edges
                .iter()
                .filter(|edge| {
                    nodes
                        .iter()
                        .any(|n| n.id == edge.to && n.operator.output() == Port::Audio)
                })
                .copied()
                .collect();
            let edge = rng.pick(&candidates)?;
            redirect(&mut graph, edge.to, edge.from);
            Edit::Delete {
                node: edge.to,
                replacement: edge.from,
            }
        }
        Action::Replace => {
            let mut choices = Vec::new();
            let alternatives = [
                Operator::Sine { ratio: 1.0 },
                Operator::Sine { ratio: 2.5 },
                Operator::Triangle { ratio: 1.0 },
                Operator::Ring,
                Operator::Mix,
                Operator::Add,
                Operator::Gain { linear: 0.7 },
                Operator::LowPass { hz: 1200.0 },
                Operator::PhaseMod { radians: 3.5 },
            ];
            for node in nodes {
                for operator in alternatives {
                    if node.operator != operator
                        && node.operator.inputs() == operator.inputs()
                        && node.operator.output() == operator.output()
                    {
                        choices.push((node.id, operator));
                    }
                }
            }
            let (id, operator) = rng.pick(&choices)?;
            graph
                .nodes
                .iter_mut()
                .find(|n| n.id == id)
                .unwrap()
                .operator = operator;
            Edit::Replace { id, operator }
        }
        Action::Rewire => {
            let edge = rng.pick(&audio_edges)?;
            let descendants = closure(&graph, &[edge.to], false);
            let sources: Vec<_> = nodes
                .iter()
                .filter(|n| {
                    n.id != edge.from
                        && !descendants.contains(&n.id)
                        && n.operator.output() == Port::Audio
                })
                .map(|n| n.id)
                .collect();
            let source = rng.pick(&sources)?;
            graph.edges.iter_mut().find(|e| **e == edge).unwrap().from = source;
            Edit::Rewire { edge, source }
        }
        Action::Graft => {
            compile(donor)?;
            let recipient_nodes: Vec<_> = nodes
                .iter()
                .filter(|n| n.operator.output() == Port::Audio)
                .map(|n| n.id)
                .collect();
            let donor_nodes: Vec<_> = donor
                .graph
                .nodes
                .iter()
                .filter(|n| n.operator.output() == Port::Audio)
                .map(|n| n.id)
                .collect();
            return crossover(
                parent,
                donor,
                rng.pick(&recipient_nodes)?,
                rng.pick(&donor_nodes)?,
                seed,
                locks,
            );
        }
    };
    finish(parent, None, graph, edit, seed, locks)
}

/// A fixed descriptor version is part of the archive's persistence contract.
pub const FEATURE_VERSION: u16 = 1;
const RATE: u32 = 48_000;
const FRAMES: usize = 4096;
const WINDOWS: [usize; 3] = [512, 1792, 2816];
const WINDOW: usize = 256;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Descriptors {
    pub centroid_hz: f32,
    pub flatness: f32,
    pub rms: f32,
    pub peak: f32,
    /// Scheduled graph nodes × sounding voices × maximum battery frames.
    /// This is a conservative complexity estimate, separate from measured CPU time.
    pub node_frames: usize,
}

fn powers(samples: &[[f32; 2]], result: &mut [f64; 64]) {
    static TABLE: OnceLock<([f64; 64], [f64; WINDOW])> = OnceLock::new();
    let (coefficients, window) = TABLE.get_or_init(|| {
        (
            std::array::from_fn(|k| {
                2.0 * (std::f64::consts::TAU * (k + 1) as f64 / WINDOW as f64).cos()
            }),
            std::array::from_fn(|i| {
                0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / (WINDOW - 1) as f64).cos()
            }),
        )
    });
    for channel in 0..2 {
        // Analyze the channels independently so antiphase stereo survives measurement.
        let mut previous = [0.0; 64];
        let mut older = [0.0; 64];
        for (frame, w) in samples.iter().zip(window) {
            let x = f64::from(frame[channel]) * w;
            for k in 0..64 {
                let next = x + coefficients[k] * previous[k] - older[k];
                older[k] = previous[k];
                previous[k] = next;
            }
        }
        for k in 0..64 {
            result[k] += (previous[k] * previous[k] + older[k] * older[k]
                - coefficients[k] * previous[k] * older[k])
                .max(0.0);
        }
    }
}

pub fn evaluate(genome: &Genome) -> Result<Descriptors, EvolutionError> {
    evaluate_with_samples(genome, &[])
}

pub fn evaluate_with_samples(
    genome: &Genome,
    samples: &[crate::sample::PreparedSample],
) -> Result<Descriptors, EvolutionError> {
    let plan = compile(genome)?;
    let patterns: &[&[(usize, u8, u8)]] = &[
        &[(0, 57, 100), (3000, 57, 0)],
        &[
            (0, 52, 104),
            (0, 59, 92),
            (0, 64, 88),
            (3000, 52, 0),
            (3000, 59, 0),
            (3000, 64, 0),
        ],
        &[(0, 69, 52), (900, 69, 0), (1400, 69, 119), (2900, 69, 0)],
    ];
    let mut spectrum = [0.0; 64];
    let mut peak = 0.0_f32;
    let mut energy = 0.0;
    let mut overloaded = false;
    let mut buffer = vec![[0.0; 2]; FRAMES];
    for pattern in patterns {
        let mut engine = Engine::new_with_samples(plan.clone(), RATE, 73, samples)
            .map_err(|_| EvolutionError::InvalidRecord)?;
        let events: Vec<_> = pattern
            .iter()
            .map(|&(frame, note, velocity)| Event {
                frame,
                midi: Midi::NoteOn { note, velocity },
            })
            .collect();
        engine
            .process(&mut buffer, &events)
            .map_err(|_| EvolutionError::InvalidRecord)?;
        overloaded |= engine.guarded_samples() != 0;
        for &x in buffer.iter().flatten() {
            overloaded |= !x.is_finite();
            peak = peak.max(x.abs());
            energy += f64::from(x).powi(2);
        }
        for offset in WINDOWS {
            powers(&buffer[offset..offset + WINDOW], &mut spectrum);
        }
    }
    if overloaded {
        return Err(EvolutionError::Overload);
    }
    let rms = (energy / (FRAMES * 2 * patterns.len()) as f64).sqrt() as f32;
    if rms < 1e-5 {
        return Err(EvolutionError::Silent);
    }
    let sum: f64 = spectrum.iter().sum();
    if !sum.is_finite() || sum <= f64::MIN_POSITIVE {
        return Err(EvolutionError::Silent);
    }
    let centroid = spectrum
        .iter()
        .enumerate()
        .map(|(k, p)| (k + 1) as f64 * (RATE as f64 / WINDOW as f64) * p / sum)
        .sum::<f64>();
    let flatness = (spectrum
        .iter()
        .map(|p| (p / sum).max(1e-18).ln())
        .sum::<f64>()
        / 64.0)
        .exp()
        * 64.0;
    Ok(Descriptors {
        centroid_hz: centroid as f32,
        flatness: flatness as f32,
        rms,
        peak,
        node_frames: genome.graph.nodes.len() * FRAMES * 6,
    })
}

impl Candidate {
    pub fn audition(&self) -> Result<Descriptors, EvolutionError> {
        evaluate(&self.genome)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Elite {
    pub candidate: Candidate,
    pub features: Descriptors,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Archive {
    pub feature_version: u16,
    pub bins: BTreeMap<u8, Elite>,
}

impl Default for Archive {
    fn default() -> Self {
        Self {
            feature_version: FEATURE_VERSION,
            bins: BTreeMap::new(),
        }
    }
}

pub fn bin(features: Descriptors) -> u8 {
    let x = [350., 500., 700., 1000., 1500., 2200., 3500.]
        .partition_point(|&v| features.centroid_hz >= v);
    let y = [1e-6, 1e-5, 1e-4, 0.001, 0.01, 0.1, 0.4].partition_point(|&v| features.flatness >= v);
    (x + 8 * y) as u8
}

impl Archive {
    /// Sample the immutable seed bank and current elites without consulting
    /// preference memory or changing the active project.
    pub fn propose(
        &self,
        initial: &[Genome],
        action: Action,
        rng: &mut Sequence,
        locks: &Protection,
    ) -> Result<Candidate, EvolutionError> {
        let n = initial.len() + self.bins.len();
        if n == 0 {
            return Err(EvolutionError::InvalidRecord);
        }
        let source = |slot: usize| {
            initial.get(slot).or_else(|| {
                self.bins
                    .values()
                    .nth(slot.saturating_sub(initial.len()))
                    .map(|e| &e.candidate.genome)
            })
        };
        let parent = source(rng.index(n)).ok_or(EvolutionError::InvalidRecord)?;
        let donor = source(rng.index(n)).ok_or(EvolutionError::InvalidRecord)?;
        propose(parent, donor, action, rng.draw(), locks)
    }
    /// Evaluate before committing. Within a bin keep the lower graph cost.
    /// Equal scores retain the earlier elite. Loudness never improves a score.
    pub fn offer(&mut self, candidate: Candidate) -> Result<(Descriptors, bool), EvolutionError> {
        if self.feature_version != FEATURE_VERSION {
            return Err(EvolutionError::InvalidRecord);
        }
        let features = candidate.audition()?;
        let key = bin(features);
        let improved = self
            .bins
            .get(&key)
            .is_none_or(|prior| features.node_frames < prior.features.node_frames);
        if improved {
            self.bins.insert(
                key,
                Elite {
                    candidate,
                    features,
                },
            );
        }
        Ok((features, improved))
    }

    pub fn load(bytes: &[u8]) -> Result<Self, EvolutionError> {
        if bytes.len() > 2 * 1024 * 1024 {
            return Err(EvolutionError::InvalidRecord);
        }
        let archive: Self =
            serde_json::from_slice(bytes).map_err(|_| EvolutionError::InvalidRecord)?;
        if archive.feature_version != FEATURE_VERSION || archive.bins.len() > 64 {
            return Err(EvolutionError::InvalidRecord);
        }
        for (&key, elite) in &archive.bins {
            if bin(elite.features) != key || elite.features != elite.candidate.audition()? {
                return Err(EvolutionError::InvalidRecord);
            }
        }
        Ok(archive)
    }
}

/// Preferences are fed only by an explicit positive or negative decision.
/// Discovery has no reference to this object. Delete it to clear personal data.
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreferenceMemory {
    pub feedback: BTreeMap<u8, [u32; 2]>,
}

impl PreferenceMemory {
    pub fn rate(&mut self, features: Descriptors, liked: bool) {
        let count = &mut self.feedback.entry(bin(features)).or_default()[usize::from(liked)];
        *count = count.saturating_add(1);
    }
    pub fn score(&self, features: Descriptors) -> f64 {
        let [no, yes] = self
            .feedback
            .get(&bin(features))
            .copied()
            .unwrap_or_default();
        (f64::from(yes) + 1.) / (f64::from(yes) + f64::from(no) + 2.)
    }
}

/// Immutable candidate snapshots plus a movable cursor. Branching after undo
/// preserves old descendants in the history and assigns the new branch its own slot.
#[derive(Debug, Clone, Serialize)]
pub struct History {
    version: u16,
    original: Genome,
    entries: Vec<(usize, Candidate)>,
    cursor: usize,
}

impl History {
    pub fn new(original: Genome) -> Result<Self, EvolutionError> {
        compile(&original)?;
        Ok(Self {
            version: 1,
            original,
            entries: Vec::new(),
            cursor: 0,
        })
    }
    pub fn active(&self) -> &Genome {
        if self.cursor == 0 {
            &self.original
        } else {
            &self.entries[self.cursor - 1].1.genome
        }
    }
    pub fn adopt(&mut self, candidate: Candidate) -> Result<usize, EvolutionError> {
        if candidate.recipient != hash(self.active())? {
            return Err(EvolutionError::InvalidRecord);
        }
        candidate.audition()?;
        self.entries.push((self.cursor, candidate));
        self.cursor = self.entries.len();
        Ok(self.cursor)
    }
    pub fn adopt_external(&mut self, candidate: &Candidate) -> Result<usize, EvolutionError> {
        let parent = hash(self.active())?;
        if parent == candidate.recipient {
            return self.adopt(candidate.clone());
        }
        let imported = Candidate {
            recipient: parent,
            donor: Some(hash(&candidate.genome)?),
            genome: candidate.genome.clone(),
            seed: candidate.seed,
            edit: Edit::Import {
                source_parent: candidate.recipient,
                source_donor: candidate.donor,
                source_edit: Box::new(candidate.edit.clone()),
            },
        };
        self.adopt(imported)
    }

    /// Adopt an artist-edited genome after graph validation, preservation of
    /// protected routes and the same audio gates as an algorithmic candidate.
    pub fn edit(&mut self, genome: Genome, locks: &Protection) -> Result<usize, EvolutionError> {
        compile(&genome)?;
        let parent = self.active();
        let (a, b) = (&parent.graph, &genome.graph);
        locks.check(a, b)?;
        let edit = Edit::Manual {
            added: b
                .nodes
                .iter()
                .filter(|n| !a.nodes.iter().any(|old| old.id == n.id))
                .map(|n| n.id)
                .collect(),
            removed: a
                .nodes
                .iter()
                .filter(|n| !b.nodes.iter().any(|new| new.id == n.id))
                .map(|n| n.id)
                .collect(),
            changed: b
                .nodes
                .iter()
                .filter(|n| a.nodes.iter().any(|old| old.id == n.id && old != *n))
                .map(|n| n.id)
                .collect(),
            added_edges: b
                .edges
                .iter()
                .filter(|e| !a.edges.contains(e))
                .copied()
                .collect(),
            removed_edges: a
                .edges
                .iter()
                .filter(|e| !b.edges.contains(e))
                .copied()
                .collect(),
            stereo_before: a.stereo,
            stereo_after: b.stereo,
        };
        self.adopt(Candidate {
            recipient: hash(parent)?,
            donor: None,
            genome,
            seed: 0,
            edit,
        })
    }

    pub fn undo(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        self.cursor = self.entries[self.cursor - 1].0;
        true
    }
    pub fn checkout(&mut self, index: usize) -> bool {
        if index > self.entries.len() {
            return false;
        }
        self.cursor = index;
        true
    }
    pub fn load(bytes: &[u8]) -> Result<Self, EvolutionError> {
        if bytes.len() > 2 * 1024 * 1024 {
            return Err(EvolutionError::InvalidRecord);
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Stored {
            version: u16,
            original: Genome,
            entries: Vec<(usize, Candidate)>,
            cursor: usize,
        }
        let stored: Stored =
            serde_json::from_slice(bytes).map_err(|_| EvolutionError::InvalidRecord)?;
        let h = Self {
            version: stored.version,
            original: stored.original,
            entries: stored.entries,
            cursor: stored.cursor,
        };
        if h.version != 1 || h.cursor > h.entries.len() {
            return Err(EvolutionError::InvalidRecord);
        }
        let mut hashes = vec![hash(&h.original)?];
        for (parent, candidate) in &h.entries {
            if hashes.get(*parent) != Some(&candidate.recipient) {
                return Err(EvolutionError::InvalidRecord);
            }
            hashes.push(hash(&candidate.genome)?);
        }
        Ok(h)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Policy {
    version: u16,
    pub trials: [u32; 5],
    pub reward: [f64; 5],
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            version: 1,
            trials: [0; 5],
            reward: [0.0; 5],
        }
    }
}

impl Policy {
    pub fn restore(bytes: &[u8]) -> Result<Self, EvolutionError> {
        if bytes.len() > 4096 {
            return Err(EvolutionError::InvalidRecord);
        }
        let p: Self = serde_json::from_slice(bytes).map_err(|_| EvolutionError::InvalidRecord)?;
        if p.version != 1
            || p.trials
                .iter()
                .zip(p.reward)
                .any(|(&n, r)| !r.is_finite() || r.abs() > f64::from(n))
        {
            return Err(EvolutionError::InvalidRecord);
        }
        Ok(p)
    }
    /// Epsilon-greedy selection. A quarter of decisions explore uniformly.
    pub fn choose(&self, rng: &mut Sequence) -> usize {
        if rng.index(4) == 0 {
            return rng.index(ACTIONS.len());
        }
        let offset = rng.index(5);
        let mut best = offset;
        let score = |i: usize| (self.reward[i] + 0.5) / (f64::from(self.trials[i]) + 1.);
        for idx in 1..5 {
            let i = (offset + idx) % 5;
            if score(i) > score(best) {
                best = i;
            }
        }
        best
    }
    pub fn observe(&mut self, index: usize, reward: f64) {
        if index < ACTIONS.len() && reward.is_finite() && self.trials[index] < u32::MAX {
            self.trials[index] = self.trials[index].saturating_add(1);
            self.reward[index] += reward.clamp(-1., 1.);
        }
    }
}
