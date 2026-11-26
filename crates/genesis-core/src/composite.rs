//! Local research registry for versioned, bounded DSP subgraphs. Composite
//! definitions are data. Only primitives shipped with this engine can execute.
//! Stable slot order, interface order, primitive versions and nested content
//! IDs form part of the content address. No path or dynamic library lookup.
use crate::dsp::{Engine, Midi};
use crate::ir::{
    compile, snapshot, Edge, Genome, Graph, Node, NodeId, Operator, Port, MAX_NODES,
    OPERATOR_VERSION, SCHEMA_VERSION,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const MAX_INPUTS: usize = 4;
const MAX_DEPTH: usize = 4;
const MAX_ENTRIES: usize = 64;
pub const PROBE_FRAMES: usize = 16_384;
pub const PROBE_RATE: u32 = 48_000;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Inlet {
    Hertz,
    Audio,
    UnitInterval,
    Gate,
}

impl Inlet {
    fn port(self) -> Port {
        match self {
            Self::Hertz => Port::Hertz,
            Self::Audio => Port::Audio,
            Self::UnitInterval => Port::UnitInterval,
            Self::Gate => Port::Gate,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    Primitive(Operator),
    /// References an immutable, already-approved definition by SHA-256.
    Composite(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub op: Operation,
    /// Source slots. Inlets come first; earlier steps follow in declared order.
    pub sources: Vec<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    pub version: u16,
    pub operator_version: u16,
    pub inlets: Vec<Inlet>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    UnsupportedVersion,
    Size,
    UnknownComposite,
    ForwardReference,
    RecursiveCall,
    Arity,
    Unit,
    Parameter,
    Output,
    MissingBinding,
    InvalidGenome,
    NoSignal,
    InvalidReceipt,
    Capacity,
    IdExhausted,
}

#[derive(Clone)]
struct PrimitiveStep {
    op: Operator,
    sources: Vec<usize>,
}

#[derive(Clone)]
pub struct Candidate {
    id: String,
    definition: Definition,
    primitives: Vec<PrimitiveStep>,
    depth: usize,
}

impl Candidate {
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn definition(&self) -> &Definition {
        &self.definition
    }
    pub fn primitive_count(&self) -> usize {
        self.primitives.len()
    }

    fn expand(&self, base: &Genome, bindings: &[NodeId]) -> Result<Genome, Error> {
        compile(base).map_err(|_| Error::InvalidGenome)?;
        if bindings.len() != self.definition.inlets.len() {
            return Err(Error::Arity);
        }
        if base.graph.nodes.len() + self.primitives.len() > MAX_NODES {
            return Err(Error::Size);
        }
        for (&id, inlet) in bindings.iter().zip(&self.definition.inlets) {
            let bound = base
                .graph
                .nodes
                .iter()
                .find(|node| node.id == id)
                .ok_or(Error::MissingBinding)?;
            if bound.operator.output() != inlet.port() {
                return Err(Error::Unit);
            }
        }
        let mut genome = base.clone();
        let mut ids = bindings.to_vec();
        let mut next = genome.graph.nodes.iter().map(|n| n.id).max().unwrap_or(0);
        for step in &self.primitives {
            next = next.checked_add(1).ok_or(Error::IdExhausted)?;
            genome.graph.nodes.push(Node {
                id: next,
                version: OPERATOR_VERSION,
                operator: step.op,
            });
            for (input, &slot) in step.sources.iter().enumerate() {
                genome.graph.edges.push(Edge {
                    from: ids[slot],
                    to: next,
                    input,
                });
            }
            ids.push(next);
        }
        genome.graph.stereo = [next; 2];
        compile(&genome).map_err(|_| Error::InvalidGenome)?;
        Ok(genome)
    }

    /// Fixed audition context. Audio inlets receive a pitched sine; Hz, gate
    /// and level retain their declared types. The ordinary IR is portable.
    pub fn probe(&self) -> Result<Probe, Error> {
        let base = Genome {
            schema_version: SCHEMA_VERSION,
            id: format!("composite-probe.{}", self.id),
            graph: Graph {
                nodes: [
                    Operator::Pitch,
                    Operator::Sine { ratio: 1.0 },
                    Operator::Velocity,
                    Operator::Gate,
                ]
                .into_iter()
                .enumerate()
                .map(|(id, operator)| Node {
                    id: id as u32,
                    version: OPERATOR_VERSION,
                    operator,
                })
                .collect(),
                edges: vec![Edge {
                    from: 0,
                    to: 1,
                    input: 0,
                }],
                stereo: [1; 2],
            },
        };
        let bindings: Vec<_> = self
            .definition
            .inlets
            .iter()
            .map(|inlet| match inlet {
                Inlet::Hertz => 0,
                Inlet::Audio => 1,
                Inlet::UnitInterval => 2,
                Inlet::Gate => 3,
            })
            .collect();
        Ok(Probe {
            definition_id: self.id.clone(),
            genome: self.expand(&base, &bindings)?,
        })
    }
}

#[derive(Default)]
pub struct Registry {
    approved: BTreeMap<String, Candidate>,
}

impl Registry {
    /// Compile and flatten up front. Each declared operation produces exactly
    /// one signal. Earlier-only source slots reject forward/cyclic edges.
    pub fn propose(&self, definition: Definition) -> Result<Candidate, Error> {
        if definition.version != 1 || definition.operator_version != OPERATOR_VERSION {
            return Err(Error::UnsupportedVersion);
        }
        if definition.inlets.len() > MAX_INPUTS
            || definition.steps.is_empty()
            || definition.steps.len() > MAX_NODES
        {
            return Err(Error::Size);
        }
        let mut ports: Vec<_> = definition.inlets.iter().map(|i| i.port()).collect();
        let mut outer_to_flat: Vec<_> = (0..ports.len()).collect();
        let mut primitives = Vec::new();
        let mut depth = 1;
        for step in &definition.steps {
            if step.sources.len() > MAX_INPUTS {
                return Err(Error::Size);
            }
            let mut sources = Vec::with_capacity(step.sources.len());
            for &slot in &step.sources {
                sources.push(*outer_to_flat.get(slot).ok_or(Error::ForwardReference)?);
            }
            let result = match &step.op {
                Operation::Primitive(op) => {
                    if !op.parameters_valid() {
                        return Err(Error::Parameter);
                    }
                    validate_signature(op.inputs().iter().copied(), &step.sources, &ports)?;
                    primitives.push(PrimitiveStep { op: *op, sources });
                    op.output()
                }
                Operation::Composite(id) => {
                    if id == "self" {
                        return Err(Error::RecursiveCall);
                    }
                    let child = self.approved.get(id).ok_or(Error::UnknownComposite)?;
                    validate_signature(
                        child.definition.inlets.iter().map(|p| p.port()),
                        &step.sources,
                        &ports,
                    )?;
                    depth = depth.max(child.depth + 1);
                    if depth > MAX_DEPTH || primitives.len() + child.primitives.len() > MAX_NODES {
                        return Err(Error::Size);
                    }
                    let mut local_to_flat = sources;
                    for nested in &child.primitives {
                        let sources = nested
                            .sources
                            .iter()
                            .map(|&slot| local_to_flat[slot])
                            .collect();
                        local_to_flat.push(definition.inlets.len() + primitives.len());
                        primitives.push(PrimitiveStep {
                            op: nested.op,
                            sources,
                        });
                    }
                    Port::Audio
                }
            };
            if primitives.len() > MAX_NODES {
                return Err(Error::Size);
            }
            outer_to_flat.push(definition.inlets.len() + primitives.len() - 1);
            ports.push(result);
        }
        if ports.last() != Some(&Port::Audio) {
            return Err(Error::Output);
        }
        let bytes = serde_json::to_vec(&definition).map_err(|_| Error::Parameter)?;
        let id = format!("{:x}", Sha256::digest(bytes));
        Ok(Candidate {
            id,
            definition,
            primitives,
            depth,
        })
    }

    /// Called by the trusted local curator after a successful isolated probe.
    /// The receipt binds the audition to this exact expansion and suite. It is
    /// evidence from that worker, not an authentication scheme for public input.
    pub fn approve(&mut self, candidate: Candidate, receipt: &Receipt) -> Result<String, Error> {
        let probe = candidate.probe()?;
        let digest = snapshot(&probe.genome, 42)
            .map_err(|_| Error::InvalidGenome)?
            .genome_sha256;
        if receipt.protocol != 1
            || receipt.definition_id != candidate.id
            || receipt.graph_digest != digest
            || receipt.frames != PROBE_FRAMES
            || receipt.guarded != 0
            || !(0.000_01..=1.0).contains(&receipt.rms)
            || !(receipt.rms..=1.0).contains(&receipt.peak)
        {
            return Err(Error::InvalidReceipt);
        }
        if self.approved.len() == MAX_ENTRIES && !self.approved.contains_key(&candidate.id) {
            return Err(Error::Capacity);
        }
        let id = candidate.id.clone();
        self.approved.entry(id.clone()).or_insert(candidate);
        Ok(id)
    }

    /// Append an approved composite to a copy of the supplied graph and route
    /// its mono output to stereo. Input mappings reference the user's node IDs.
    pub fn instantiate(
        &self,
        id: &str,
        base: &Genome,
        bindings: &[NodeId],
    ) -> Result<Genome, Error> {
        self.approved
            .get(id)
            .ok_or(Error::UnknownComposite)?
            .expand(base, bindings)
    }
}

fn validate_signature(
    expected: impl ExactSizeIterator<Item = Port>,
    sources: &[usize],
    ports: &[Port],
) -> Result<(), Error> {
    if sources.len() != expected.len() {
        return Err(Error::Arity);
    }
    if expected.zip(sources).any(|(p, &slot)| ports[slot] != p) {
        return Err(Error::Unit);
    }
    Ok(())
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Probe {
    pub definition_id: String,
    pub genome: Genome,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub protocol: u16,
    pub definition_id: String,
    pub graph_digest: [u8; 32],
    pub audio_sha256: String,
    pub frames: usize,
    pub peak: f64,
    pub rms: f64,
    pub guarded: u64,
}

impl Probe {
    pub fn render(&self) -> Result<Receipt, Error> {
        let plan = compile(&self.genome).map_err(|_| Error::InvalidGenome)?;
        let graph_digest = snapshot(&self.genome, 42)
            .map_err(|_| Error::InvalidGenome)?
            .genome_sha256;
        let mut engine = Engine::new(plan, PROBE_RATE, 42).map_err(|_| Error::InvalidGenome)?;
        let mut hash = Sha256::new();
        let mut peak = 0.0_f64;
        let mut energy = 0.0;
        for frame in 0..PROBE_FRAMES {
            match frame {
                0 => engine.handle_midi(Midi::NoteOn {
                    note: 45,
                    velocity: 92,
                }),
                4096 => engine.handle_midi(Midi::NoteOn {
                    note: 69,
                    velocity: 115,
                }),
                12_288 => engine.handle_midi(Midi::AllNotesOff),
                _ => {}
            }
            for sample in engine.frame(0.0) {
                if !sample.is_finite() {
                    return Err(Error::NoSignal);
                }
                hash.update(sample.to_le_bytes());
                peak = peak.max(f64::from(sample.abs()));
                energy += f64::from(sample).powi(2);
            }
        }
        let rms = (energy / (2 * PROBE_FRAMES) as f64).sqrt();
        let guarded = engine.guarded_samples();
        if rms < 0.000_01 || guarded > 0 {
            return Err(Error::NoSignal);
        }
        Ok(Receipt {
            protocol: 1,
            definition_id: self.definition_id.clone(),
            graph_digest,
            audio_sha256: format!("{:x}", hash.finalize()),
            frames: PROBE_FRAMES,
            peak,
            rms,
            guarded,
        })
    }
}
