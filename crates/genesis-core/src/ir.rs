use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MAX_NODES: usize = 32;
pub const SCHEMA_VERSION: u16 = 1;
pub const OPERATOR_VERSION: u16 = 1;

pub type NodeId = u32;

/// Every port is mono f32. Audio is sampled at audio rate. Control values
/// are also evaluated per sample but are not interchangeable with audio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Port {
    Audio,
    Hertz,
    UnitInterval,
    Gate,
}

#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operator {
    Pitch,
    Velocity,
    Gate,
    Sine {
        ratio: f32,
    },
    Triangle {
        ratio: f32,
    },
    Noise,
    /// Mono sample supplied by the enclosing ecosystem; zero in a standalone render.
    Neighbor,
    Adsr {
        attack: f32,
        decay: f32,
        sustain: f32,
        release: f32,
    },
    Gain {
        linear: f32,
    },
    Vca,
    Mix,
    Add,
    Ring,
    PhaseMod {
        radians: f32,
    },
    FeedbackFm {
        feedback: f32,
    },
    SampleGrains {
        grain_ms: f32,
        asset: crate::sample::SampleId,
        root_note: u8,
    },
    Granular {
        grain_ms: f32,
    },
    Modal {
        decay: f32,
    },
    Spectral {
        stretch: f32,
    },
    Chaos {
        instability: f32,
    },
    WavefoldTable {
        shape: f32,
    },
    LowPass {
        hz: f32,
    },
}

impl Operator {
    pub fn inputs(self) -> &'static [Port] {
        use Port::*;
        match self {
            Self::Pitch | Self::Velocity | Self::Gate | Self::Noise | Self::Neighbor => &[],
            Self::Sine { .. } | Self::Triangle { .. } => &[Hertz],
            Self::Adsr { .. } => &[Gate],
            Self::Gain { .. } | Self::LowPass { .. } => &[Audio],
            Self::Vca => &[Audio, UnitInterval],
            Self::Mix | Self::Add | Self::Ring => &[Audio, Audio],
            Self::PhaseMod { .. }
            | Self::FeedbackFm { .. }
            | Self::SampleGrains { .. }
            | Self::Granular { .. }
            | Self::Modal { .. }
            | Self::Spectral { .. }
            | Self::Chaos { .. }
            | Self::WavefoldTable { .. } => &[Hertz, Audio],
        }
    }

    pub fn output(self) -> Port {
        match self {
            Self::Pitch => Port::Hertz,
            Self::Velocity | Self::Adsr { .. } => Port::UnitInterval,
            Self::Gate => Port::Gate,
            _ => Port::Audio,
        }
    }

    pub fn parameters_valid(self) -> bool {
        let duration = |value| (0.0..=10.0).contains(&value);
        match self {
            Self::Sine { ratio } | Self::Triangle { ratio } => (0.125..=16.0).contains(&ratio),
            Self::Adsr {
                attack,
                decay,
                sustain,
                release,
            } => {
                duration(attack)
                    && duration(decay)
                    && duration(release)
                    && (0.0..=1.0).contains(&sustain)
            }
            Self::FeedbackFm { feedback: value }
            | Self::Spectral { stretch: value }
            | Self::Chaos { instability: value }
            | Self::WavefoldTable { shape: value } => (0.0..=1.0).contains(&value),
            Self::SampleGrains {
                grain_ms,
                root_note,
                ..
            } => root_note <= 127 && (8.0..=200.0).contains(&grain_ms),
            Self::Granular { grain_ms } => (8.0..=200.0).contains(&grain_ms),
            Self::Modal { decay } => (0.02..=3.0).contains(&decay),
            Self::Gain { linear } => (0.0..=2.0).contains(&linear),
            Self::PhaseMod { radians } => (0.0..=8.0).contains(&radians),
            Self::LowPass { hz } => (10.0..=20_000.0).contains(&hz),
            _ => true,
        }
    }
}

#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: NodeId,
    pub version: u16,
    pub operator: Operator,
}

#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Edge {
    /// Operators have exactly one output port.
    pub from: NodeId,
    pub to: NodeId,
    pub input: usize,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub stereo: [NodeId; 2],
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Genome {
    pub schema_version: u16,
    pub id: String,
    pub graph: Graph,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompileError {
    Schema(u16),
    ResourceLimit,
    DuplicateNode(NodeId),
    OperatorVersion(NodeId),
    Parameter(NodeId),
    UnknownNode(NodeId),
    UnknownInput(Edge),
    DuplicateInput(Edge),
    MissingInput(NodeId, usize),
    PortMismatch(Edge, Port, Port),
    OutputType(NodeId),
    Cycle,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Instruction {
    // Original topological slot for state, scratch and deterministic seeding.
    pub slot: usize,
    pub node_id: NodeId,
    pub operator: Operator,
    pub inputs: [usize; 2],
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub(crate) instructions: Vec<Instruction>,
    live_len: usize,
    pub(crate) stereo: [usize; 2],
    pub(crate) release_seconds: f32,
}

impl Plan {
    /// Nodes with a dependency path to at least one audible channel.
    pub fn active_nodes(&self) -> usize {
        self.live_len
    }

    pub(crate) fn active(&self) -> &[Instruction] {
        &self.instructions[..self.live_len]
    }
}

pub fn compile(genome: &Genome) -> Result<Plan, CompileError> {
    use CompileError::*;
    if genome.schema_version != SCHEMA_VERSION {
        return Err(Schema(genome.schema_version));
    }
    let graph = &genome.graph;
    if graph.nodes.len() > MAX_NODES || graph.edges.len() > MAX_NODES * 2 {
        return Err(ResourceLimit);
    }
    let mut nodes: Vec<_> = graph.nodes.iter().collect();
    nodes.sort_unstable_by_key(|node| node.id);
    for pair in nodes.windows(2) {
        if pair[0].id == pair[1].id {
            return Err(DuplicateNode(pair[0].id));
        }
    }
    let index = |id| {
        nodes
            .binary_search_by_key(&id, |node| node.id)
            .map_err(|_| UnknownNode(id))
    };
    for node in &nodes {
        if node.version != OPERATOR_VERSION {
            return Err(OperatorVersion(node.id));
        }
        if !node.operator.parameters_valid() {
            return Err(Parameter(node.id));
        }
    }

    let mut inputs = [[None; 2]; MAX_NODES];
    for &edge in &graph.edges {
        let source = index(edge.from)?;
        let target = index(edge.to)?;
        let expected = *nodes[target]
            .operator
            .inputs()
            .get(edge.input)
            .ok_or(UnknownInput(edge))?;
        let actual = nodes[source].operator.output();
        if actual != expected {
            return Err(PortMismatch(edge, expected, actual));
        }
        if inputs[target][edge.input].replace(source).is_some() {
            return Err(DuplicateInput(edge));
        }
    }
    for (slot, node) in nodes.iter().enumerate() {
        for port in 0..node.operator.inputs().len() {
            if inputs[slot][port].is_none() {
                return Err(MissingInput(node.id, port));
            }
        }
    }

    let stereo = [index(graph.stereo[0])?, index(graph.stereo[1])?];
    for slot in stereo {
        if nodes[slot].operator.output() != Port::Audio {
            return Err(OutputType(nodes[slot].id));
        }
    }

    let mut instructions = Vec::with_capacity(nodes.len());
    let mut schedule = [None; MAX_NODES];
    let mut release_seconds = 0.0_f32;
    while instructions.len() < nodes.len() {
        let slot = (0..nodes.len())
            .find(|&slot| {
                schedule[slot].is_none()
                    && inputs[slot]
                        .iter()
                        .flatten()
                        .all(|&source| schedule[source].is_some())
            })
            .ok_or(Cycle)?;
        let operator = nodes[slot].operator;
        if let Operator::Adsr { release, .. } = operator {
            release_seconds = release_seconds.max(release);
        }
        schedule[slot] = Some(instructions.len());
        instructions.push(Instruction {
            slot: instructions.len(),
            node_id: nodes[slot].id,
            operator,
            inputs: inputs[slot].map(|source| source.and_then(|i| schedule[i]).unwrap_or(0)),
        });
    }
    let stereo = stereo.map(|slot| schedule[slot].expect("all nodes are scheduled"));
    let mut live = [false; MAX_NODES];
    for slot in stereo {
        live[slot] = true;
    }
    for instruction in instructions.iter().rev() {
        if live[instruction.slot] {
            for &source in &instruction.inputs[..instruction.operator.inputs().len()] {
                live[source] = true;
            }
        }
    }
    // Stable partition retains the validated topological order. Keep dormant
    // definitions available for parameter lookup and the original tail policy.
    let live_len = live.iter().filter(|&&used| used).count();
    instructions.sort_by_key(|instruction| !live[instruction.slot]);
    Ok(Plan {
        live_len,
        instructions,
        stereo,
        release_seconds,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub genome_sha256: [u8; 32],
    pub macros: [f32; 8],
    pub seed: u64,
    pub engine_version: u16,
    pub schema_version: u16,
}

/// Schema v1 hashes JSON field order as declared here, with nodes sorted by ID
/// and edges sorted by destination/port/source. Stereo ordering is significant.
/// Finite floats use serde_json's round-trip encoding. No digest field is serialized.
pub fn snapshot(genome: &Genome, seed: u64) -> Result<Snapshot, CompileError> {
    compile(genome)?;
    let mut canonical = genome.clone();
    canonical.graph.nodes.sort_unstable_by_key(|node| node.id);
    canonical
        .graph
        .edges
        .sort_unstable_by_key(|edge| (edge.to, edge.input, edge.from));
    let bytes = serde_json::to_vec(&canonical).expect("validated graph is JSON serializable");
    Ok(Snapshot {
        genome_sha256: Sha256::digest(bytes).into(),
        macros: [0.0; 8],
        seed,
        engine_version: crate::dsp::ENGINE_VERSION,
        schema_version: canonical.schema_version,
    })
}
