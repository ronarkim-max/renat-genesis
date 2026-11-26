//! Portable patch data. Indices in routing refer to organisms in the same
//! manifest. Genomes, not display names, specify the executable algorithms.
use crate::ecology::Traits;
use genesis_core::evolution::{crossover, Candidate, EvolutionError, Protection};
use genesis_core::ir::{Edge, Genome, Graph, Node, NodeId, Operator};
use genesis_core::sample::{prepare_assets, PreparedSample, SampleAsset, SampleError, SampleId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Organism {
    pub genome: Genome,
    pub amp_node: NodeId,
    pub pan: f32,
    pub gain: f32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tune_semitones: f32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub solo: bool,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.
}
fn is_false(v: &bool) -> bool {
    !v
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Routing {
    pub from: usize,
    pub to: usize,
    pub weight: f32,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraftSite {
    pub organism: usize,
    pub node: NodeId,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Patch {
    pub schema_version: u16,
    pub name: String,
    pub organisms: Vec<Organism>,
    pub routes: Vec<Routing>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub matrix: Vec<crate::modulation::Route>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub feature_routes: Vec<crate::feature_routes::FeatureRoute>,
    pub donor: GraftSite,
    pub recipient: GraftSite,
    pub seed: u64,
    pub cutoff_hz: f32,
    pub resonance: f32,
    pub motion_hz: f32,
    pub motion_depth: f32,
    pub drive: f32,
    pub space: f32,
    #[serde(default)]
    pub behavior: Vec<Traits>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<crate::ecology::RuleGenome>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lineage: Vec<crate::colony::Birth>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub samples: Vec<SampleAsset>,
}

impl Patch {
    pub fn prepare_samples(&self) -> Result<Vec<PreparedSample>, SampleError> {
        let assets = prepare_assets(&self.samples)?;
        for organism in &self.organisms {
            for node in &organism.genome.graph.nodes {
                if let Operator::SampleGrains { asset, .. } = node.operator {
                    if !self.samples.iter().any(|s| s.sha256 == asset) {
                        return Err(SampleError::MissingAsset);
                    }
                }
            }
        }
        Ok(assets)
    }

    /// Add the original WAV data once and bind it to one stable granular node.
    /// All validation happens on a copy before replacing the caller's patch.
    pub fn import_sample(
        &mut self,
        organism_index: usize,
        node_id: NodeId,
        wav: &[u8],
        root_note: u8,
    ) -> Result<SampleId, SampleError> {
        if root_note > 127 {
            return Err(SampleError::InvalidRootNote);
        }
        let mut updated = self.clone();
        let node = updated
            .organisms
            .get_mut(organism_index)
            .and_then(|o| o.genome.graph.nodes.iter_mut().find(|n| n.id == node_id))
            .ok_or(SampleError::InvalidTarget)?;
        let grain_ms = match node.operator {
            Operator::Granular { grain_ms } | Operator::SampleGrains { grain_ms, .. } => grain_ms,
            _ => return Err(SampleError::InvalidTarget),
        };
        let embedded = SampleAsset::import(wav)?;
        let id = embedded.sha256;
        node.operator = Operator::SampleGrains {
            grain_ms,
            asset: id,
            root_note,
        };
        if !updated.samples.iter().any(|s| s.sha256 == id) {
            updated.samples.push(embedded);
        }
        updated.prepare_samples()?;
        *self = updated;
        Ok(id)
    }

    pub fn offspring(&self) -> Result<Candidate, EvolutionError> {
        let donor = self.organisms.get(self.donor.organism);
        let recipient = self.organisms.get(self.recipient.organism);
        if let (Some(donor), Some(recipient)) = (donor, recipient) {
            crossover(
                &recipient.genome,
                &donor.genome,
                self.recipient.node,
                self.donor.node,
                self.seed,
                &Protection::default(),
            )
        } else {
            Err(EvolutionError::InvalidRecord)
        }
    }
}

struct Builder {
    graph: Graph,
}

impl Builder {
    fn node(&mut self, operator: Operator, sources: &[NodeId]) -> NodeId {
        let id = self.graph.nodes.len() as NodeId + 1;
        self.graph.nodes.push(Node {
            id,
            version: 1,
            operator,
        });
        self.graph
            .edges
            .extend(sources.iter().enumerate().map(|(input, from)| Edge {
                from: *from,
                to: id,
                input,
            }));
        id
    }
}

#[derive(Clone, Copy)]
enum VoiceDesign {
    Bell,
    Reed,
    Flicker,
    Fold,
    Sub,
    Spark,
    Chime,
    Cloud,
    Bow,
    Silt,
}

impl VoiceDesign {
    fn organism(self, name: &str, env: [f32; 4], pan: f32, gain: f32) -> (Organism, NodeId) {
        use Operator::*;
        let mut graph = Builder {
            graph: Graph {
                nodes: vec![],
                edges: vec![],
                stereo: [0, 0],
            },
        };
        let pitch = graph.node(Pitch, &[]);
        let neighbor = graph.node(Neighbor, &[]);
        let gate = graph.node(Gate, &[]);
        let carrier = match self {
            Self::Bell => {
                let burst = graph.node(Noise, &[]);
                let strike = graph.node(
                    Adsr {
                        attack: 0.0005,
                        decay: 0.032,
                        sustain: 0.004,
                        release: 0.022,
                    },
                    &[gate],
                );
                let hammer = graph.node(Vca, &[burst, strike]);
                let excite = graph.node(Add, &[hammer, neighbor]);
                graph.node(Modal { decay: 0.75 }, &[pitch, excite])
            }
            Self::Reed => {
                let reed = graph.node(Sine { ratio: 1.5 }, &[pitch]);
                let disperse = graph.node(Ring, &[reed, neighbor]);
                let fm = graph.node(FeedbackFm { feedback: 0.65 }, &[pitch, disperse]);
                graph.node(LowPass { hz: 2100.0 }, &[fm])
            }
            Self::Flicker => graph.node(Granular { grain_ms: 69.0 }, &[pitch, neighbor]),
            Self::Fold => graph.node(WavefoldTable { shape: 0.48 }, &[pitch, neighbor]),
            Self::Sub => {
                let attractor = graph.node(Chaos { instability: 0.58 }, &[pitch, neighbor]);
                let sub = graph.node(Sine { ratio: 0.5 }, &[pitch]);
                graph.node(Mix, &[attractor, sub])
            }
            Self::Spark => graph.node(FeedbackFm { feedback: 0.74 }, &[pitch, neighbor]),
            Self::Chime => {
                let strike = graph.node(Triangle { ratio: 0.5 }, &[pitch]);
                let drive = graph.node(Add, &[strike, neighbor]);
                graph.node(Modal { decay: 1.5 }, &[pitch, drive])
            }
            Self::Cloud => graph.node(Spectral { stretch: 0.32 }, &[pitch, neighbor]),
            Self::Bow => {
                let folded = graph.node(WavefoldTable { shape: 0.36 }, &[pitch, neighbor]);
                graph.node(LowPass { hz: 2750.0 }, &[folded])
            }
            Self::Silt => {
                let scatter = graph.node(Granular { grain_ms: 115.0 }, &[pitch, neighbor]);
                graph.node(LowPass { hz: 3200.0 }, &[scatter])
            }
        };
        let [attack, decay, sustain, release] = env;
        let amp_node = graph.node(
            Adsr {
                attack,
                decay,
                sustain,
                release,
            },
            &[gate],
        );
        let shaped = graph.node(Vca, &[carrier, amp_node]);
        let velocity = graph.node(Velocity, &[]);
        let out = graph.node(Vca, &[shaped, velocity]);
        graph.graph.stereo = [out; 2];
        (
            Organism {
                genome: Genome {
                    schema_version: 1,
                    id: name.into(),
                    graph: graph.graph,
                },
                amp_node,
                pan,
                gain,
                tune_semitones: 0.,
                muted: false,
                solo: false,
            },
            carrier,
        )
    }
}

/// Six compositions encoded as graphs. Index zero is the immutable Duet v1.
pub fn factory_patch(index: usize) -> Option<Patch> {
    use VoiceDesign::*;
    struct Arrangement<'a> {
        voices: &'a [(VoiceDesign, &'a str, [f32; 4], f32, f32)],
        routes: &'a [(usize, usize, f32)],
        tone: [f32; 6],
    }
    let arrangement = match index {
        1 => Arrangement {
            voices: &[
                (Bell, "hammer", [0.001, 0.75, 0.025, 0.62], -0.20, 1.45),
                (Reed, "tine", [0.001, 0.27, 0.015, 0.18], 0.35, 0.94),
            ],
            routes: &[(0, 1, 0.86), (1, 0, 0.45)],
            tone: [7400.0, 0.75, 3.7, 0.032, 1.1, 0.11],
        },
        2 => Arrangement {
            voices: &[
                (Flicker, "grains", [0.13, 0.58, 0.73, 1.1], -0.55, 1.4),
                (Bow, "glass", [0.24, 0.72, 0.46, 0.9], 0.62, 0.8),
            ],
            routes: &[(0, 1, -0.75), (1, 0, 0.95)],
            tone: [4300.0, 0.82, 0.21, 0.38, 1.04, 0.3],
        },
        3 => Arrangement {
            voices: &[
                (Sub, "attractor", [0.005, 0.17, 0.62, 0.12], 0.0, 1.05),
                (Spark, "edge", [0.009, 0.23, 0.38, 0.16], 0.15, 0.87),
            ],
            routes: &[(0, 1, 0.8), (1, 0, -0.68)],
            tone: [1220.0, 1.1, 1.75, 0.14, 2.35, 0.035],
        },
        4 => Arrangement {
            voices: &[
                (Spark, "coil", [0.09, 0.82, 0.86, 1.25], -0.38, 0.95),
                (Chime, "cavity", [0.25, 0.94, 0.7, 1.5], 0.5, 1.16),
            ],
            routes: &[(0, 1, 0.94), (1, 0, 0.84), (1, 1, 0.15)],
            tone: [3400.0, 1.05, 0.13, 0.33, 1.48, 0.34],
        },
        5 => Arrangement {
            voices: &[
                (Cloud, "prism", [0.008, 0.26, 0.64, 0.27], -0.19, 1.1),
                (Fold, "facet", [0.019, 0.34, 0.39, 0.34], 0.43, 0.95),
            ],
            routes: &[(0, 1, -0.92), (1, 0, 0.72)],
            tone: [6800.0, 0.89, 4.13, 0.09, 1.2, 0.16],
        },
        6 => Arrangement {
            voices: &[
                (Bow, "vowel", [0.34, 1.2, 0.72, 1.38], -0.46, 1.15),
                (Silt, "breath", [0.45, 0.65, 0.65, 1.15], 0.56, 1.04),
                (Cloud, "halo", [0.61, 1.3, 0.55, 1.62], 0.14, 0.82),
            ],
            routes: &[(0, 1, 0.7), (1, 2, 0.82), (2, 0, -0.86), (2, 1, 0.20)],
            tone: [3850.0, 0.73, 0.11, 0.27, 1.08, 0.35],
        },
        _ => return None,
    };
    let mut organisms = Vec::new();
    let mut roots = Vec::new();
    for &(design, name, env, pan, gain) in arrangement.voices {
        let (organism, root) =
            design.organism(&format!("genesis.{index}.{name}.v1"), env, pan, gain);
        roots.push(root);
        organisms.push(organism);
    }
    let [cutoff_hz, resonance, motion_hz, motion_depth, drive, space] = arrangement.tone;
    let behavior = (0..organisms.len())
        .map(|i| Traits {
            uptake: 0.48 + 0.05 * i as f32,
            upkeep: 0.31 + 0.02 * index as f32,
            symbiosis: 0.57 + 0.04 * index as f32,
            competition: 0.34 + 0.07 * i as f32,
        })
        .collect();
    Some(Patch {
        schema_version: 1,
        matrix: Vec::new(),
        feature_routes: Vec::new(),
        name: crate::PROGRAM_NAMES[index].into(),
        organisms,
        donor: GraftSite {
            organism: 0,
            node: roots[0],
        },
        recipient: GraftSite {
            organism: 1,
            node: roots[1],
        },
        seed: 0x47454e ^ index as u64,
        cutoff_hz,
        resonance,
        motion_hz,
        motion_depth,
        drive,
        space,
        routes: arrangement
            .routes
            .iter()
            .map(|&(from, to, weight)| Routing { from, to, weight })
            .collect(),
        behavior,
        rules: Vec::new(),
        lineage: Vec::new(),
        samples: Vec::new(),
    })
}
