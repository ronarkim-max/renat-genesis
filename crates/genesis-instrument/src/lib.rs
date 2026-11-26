//! Host-independent instrument bank. Editable populations share the typed
//! graph compiler, voice engine and sample-clocked ecology. Legacy Duet v1
//! retains its original genomes, routing arithmetic and crossover for recall.
pub mod bank;
pub mod colony;
pub mod ecology;
mod ffi;
mod instrument;
pub mod lineage;
pub mod modulation;
pub mod feature_routes;
mod patch_dsp;
mod patch_ffi;
mod inspector;
pub use instrument::{Instrument, CONTROL_DEFAULTS, PROGRAM_NAMES};

use genesis_core::{
    dsp::{Engine, Midi},
    ir::{compile, Genome},
};

pub const DEFAULTS: [f32; 4] = [0.4, 0.32, 0.75, 0.0];
const FACTORY_A: &str = include_str!("../programs/fm-v1.json");
const FACTORY_B: &str = include_str!("../programs/ring-v1.json");

struct Ramp {
    value: f32,
    target: f32,
    increment: f32,
    remaining: u32,
}

impl Ramp {
    fn new(value: f32) -> Self {
        Self {
            value,
            target: value,
            increment: 0.0,
            remaining: 0,
        }
    }

    fn set(&mut self, target: f32, frames: u32) {
        if self.target == target {
            return;
        }
        if frames == 0 {
            *self = Self::new(target);
            return;
        }
        self.target = target;
        self.remaining = frames;
        self.increment = (target - self.value) / frames as f32;
    }

    fn tick(&mut self) -> f32 {
        if self.remaining > 0 {
            self.remaining -= 1;
            self.value = if self.remaining == 0 {
                self.target
            } else {
                self.value + self.increment
            };
        }
        self.value
    }
}

/// Exact genomes prepared by the plug-in, also available to the offline editor.
pub struct FactoryPrograms {
    pub phase: Genome,
    pub ring: Genome,
    pub offspring: lineage::Child,
}

pub fn factory_programs() -> Option<FactoryPrograms> {
    let phase: Genome = serde_json::from_str(FACTORY_A).ok()?;
    let ring: Genome = serde_json::from_str(FACTORY_B).ok()?;
    let offspring = lineage::factory_cross(&phase, &ring)?;
    Some(FactoryPrograms {
        phase,
        ring,
        offspring,
    })
}

struct Duet {
    engines: [Engine; 3],
    previous: [f32; 2],
    controls: [Ramp; 4],
    ramp_frames: u32,
    started: bool,
}

impl Duet {
    /// Called at setup. All parsing, graph scheduling and heap allocation take
    /// place here. The fixed seed is part of the factory program version.
    pub fn new(rate: u32) -> Option<Self> {
        let programs = factory_programs()?;
        let prepare = |genome, seed| {
            Engine::new(compile(genome).ok()?, rate, seed)
                .ok()
                .map(Engine::smooth_voice_stealing)
        };
        Some(Self {
            engines: [
                prepare(&programs.phase, 0x4741)?,
                prepare(&programs.ring, 0x4742)?,
                prepare(&programs.offspring.genome, 0x4742)?,
            ],
            controls: DEFAULTS.map(Ramp::new),
            previous: [0.0; 2],
            ramp_frames: (rate as f64 * 0.008).ceil() as u32,
            started: false,
        })
    }

    pub fn set_parameter(&mut self, id: usize, value: f32) {
        if let Some(ramp) = self.controls.get_mut(id) {
            if value.is_finite() {
                let value = if id == 3 {
                    f32::from(u8::from(value >= 0.5))
                } else {
                    value
                };
                ramp.set(
                    value.clamp(0.0, 1.0),
                    if self.started { self.ramp_frames } else { 0 },
                );
            }
        }
    }

    pub fn reset(&mut self) {
        for engine in &mut self.engines {
            engine.reset();
        }
        for ramp in &mut self.controls {
            *ramp = Ramp::new(ramp.target);
        }
        self.previous = [0.0; 2];
        self.started = false;
    }

    pub fn sustain(&mut self, down: bool) {
        for engine in &mut self.engines {
            engine.sustain(down);
        }
    }

    pub fn midi_with_id(&mut self, midi: Midi, note_id: i32) {
        for engine in &mut self.engines {
            engine.handle_midi_with_id(midi, note_id);
        }
    }

    pub fn frame(&mut self) -> [f32; 2] {
        self.started = true;
        let [blend, coupling, output, topology] = self.controls.each_mut().map(Ramp::tick);
        // Read both previous outputs before either engine advances. Their
        // influence is independent of pan and monitor balance, so even a solo
        // endpoint retains the other genome as a modulation source.
        let a = self.engines[0].frame(self.previous[1] * coupling)[0];
        let neighbor_a = self.previous[0] * coupling;
        let parent = self.engines[1].frame(neighbor_a)[0];
        let child = self.engines[2].frame(neighbor_a)[0];
        let b = (1.0 - topology) * parent + topology * child;
        // The summed voices carry headroom. Normalize the interaction bus
        // separately and saturate it before sending it to the other genome.
        self.previous = [a, b].map(|x| (x * 6.0).clamp(-1.0, 1.0));
        let mid = (1.0 - blend) * a + blend * b;
        let side = 0.35 * blend * (1.0 - blend) * (a - b);
        let gain = output / DEFAULTS[2];
        [(mid + side) * gain, (mid - side) * gain].map(|x| x.clamp(-1.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use genesis_core::dsp::Midi;

    fn note_on(note: u8) -> Midi {
        Midi::NoteOn {
            note,
            velocity: 115,
        }
    }

    fn render(blend: f32, coupling: f32) -> Vec<[f32; 2]> {
        let mut instrument = Instrument::new(48_000).unwrap();
        instrument.set_parameter(0, blend);
        instrument.set_parameter(1, coupling);
        instrument.midi(note_on(60));
        instrument.midi(note_on(67));
        (0..12_000).map(|_| instrument.frame()).collect()
    }

    #[test]
    fn each_solo_species_changes_from_its_neighbor_after_level_matching() {
        for solo in [0.0, 1.0] {
            let dry = render(solo, 0.0);
            let coupled = render(solo, 1.0);
            let dot: f64 = dry
                .iter()
                .zip(&coupled)
                .map(|(x, y)| x[0] as f64 * y[0] as f64)
                .sum();
            let energy =
                |audio: &[[f32; 2]]| audio.iter().map(|x| (x[0] as f64).powi(2)).sum::<f64>();
            let correlation = dot / (energy(&dry) * energy(&coupled)).sqrt();
            println!("solo={solo:.0} dry/coupled normalized correlation={correlation:.6}");
            assert!(correlation < 0.999, "{correlation}");
            assert!(coupled
                .iter()
                .flatten()
                .all(|x| x.is_finite() && x.abs() < 1.0));
        }
    }

    #[test]
    fn blend_and_gain_have_calibrated_endpoints() {
        let a = render(0.0, 0.32);
        let b = render(1.0, 0.32);
        let mid = render(0.5, 0.32);
        assert_ne!(a, b);
        for ((a, b), mid) in a.iter().zip(&b).zip(&mid) {
            let mono = (mid[0] + mid[1]) * 0.5;
            assert!((mono - (a[0] + b[0]) * 0.5).abs() < 1e-6);
        }
        assert!(mid.iter().any(|x| (x[0] - x[1]).abs() > 0.001));
        let mut instrument = Instrument::new(48_000).unwrap();
        instrument.midi(note_on(60));
        for _ in 0..1024 {
            instrument.frame();
        }
        instrument.set_parameter(2, 0.0);
        let mut audible = false;
        for _ in 0..384 {
            audible |= instrument.frame()[0].abs() > 0.01;
        }
        assert!(audible);
        assert_eq!(instrument.frame(), [0.0; 2]);
    }

    #[test]
    fn reset_matches_fresh_instance_with_restored_controls() {
        let mut used = Instrument::new(48_000).unwrap();
        let mut fresh = Instrument::new(48_000).unwrap();
        used.midi(note_on(64));
        for _ in 0..64 {
            used.frame();
        }
        for (index, value) in [0.3, 0.8, 0.5].into_iter().enumerate() {
            used.set_parameter(index, value);
            fresh.set_parameter(index, value);
        }
        used.reset();
        assert_eq!(used.frame(), [0.0; 2]);
        used.midi(note_on(60));
        fresh.midi(note_on(60));
        for _ in 0..4800 {
            assert_eq!(used.frame(), fresh.frame());
        }
    }

    #[test]
    fn silence_after_release_on_all_supported_host_rate_extremes() {
        for rate in [8_000, 44_100, 96_000, 384_000] {
            let mut instrument = Instrument::new(rate).unwrap();
            for note in 64..72 {
                instrument.midi(note_on(note));
            }
            for _ in 0..128 {
                instrument.frame();
            }
            instrument.midi(Midi::AllNotesOff);
            for _ in 0..rate / 4 {
                instrument.frame();
            }
            assert_eq!(instrument.frame(), [0.0; 2]);
        }
    }
}

#[cfg(test)]
mod offspring_tests {
    use super::*;

    #[test]
    fn graft_preserves_parent_graphs_and_reuses_typed_interfaces() {
        let a: Genome = serde_json::from_str(FACTORY_A).unwrap();
        let b: Genome = serde_json::from_str(FACTORY_B).unwrap();
        let child = lineage::factory_cross(&a, &b).unwrap();
        let graph = &child.genome.graph;
        let lineage = &child.lineage;
        let pm = lineage.mapping[&lineage.donor_root];
        assert!(graph.edges.iter().any(|e| e.from == pm && e.to == 12));
        assert!(graph
            .edges
            .iter()
            .any(|e| e.from == 11 && e.to == lineage.mapping[&10]));
        assert_eq!(graph.nodes.len(), b.graph.nodes.len() + 2);
        assert!(!graph.nodes.iter().any(|n| n.id == lineage.replaced));
        assert!(b.graph.nodes.iter().any(|n| n.id == lineage.replaced));
        assert_eq!(child.genome, lineage::factory_cross(&a, &b).unwrap().genome);
    }

    #[test]
    fn change_topology_during_held_notes_and_reverse_without_retriggering() {
        let init = |topology| {
            let mut synth = Instrument::new(48_000).unwrap();
            synth.set_parameter(0, 1.0);
            synth.set_parameter(1, 0.0);
            synth.set_parameter(3, topology);
            synth.midi(Midi::NoteOn {
                note: 59,
                velocity: 110,
            });
            synth
        };
        let mut selected = init(0.0);
        let mut parent = init(0.0);
        let mut child = init(1.0);
        for _ in 0..2048 {
            assert_eq!(selected.frame(), parent.frame());
            child.frame();
        }
        let mut diff_energy = 0.0;
        for topology in [1.0, 0.0] {
            selected.set_parameter(3, topology);
            for i in 0..2048 {
                let a = parent.frame();
                let b = child.frame();
                let actual = selected.frame();
                let ramp = ((i + 1) as f32 / 384.0).min(1.0);
                let t = if topology == 1.0 { ramp } else { 1.0 - ramp };
                assert!((actual[0] - ((1.0 - t) * a[0] + t * b[0])).abs() < 1e-6);
                diff_energy += (a[0] - b[0]).powi(2);
            }
        }
        assert!(diff_energy > 0.1);
    }
}
