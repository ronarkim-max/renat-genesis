use crate::bank::{Organism, Patch, Routing};
use crate::ecology::Ecology;
use crate::modulation::modulation;
use crate::CONTROL_DEFAULTS;
use genesis_core::dsp::{Engine, Midi};
use genesis_core::ir::{compile, Operator};
use std::f32::consts::PI;

struct Species {
    engine: Engine,
    envelope: [f32; 4],
    amp_node: u32,
    pan: f32,
    gain: f32,
    tuning: f32,
}

impl Species {
    fn prepare(
        organism: &Organism,
        rate: u32,
        seed: u64,
        samples: &[genesis_core::sample::PreparedSample],
    ) -> Option<Self> {
        let env = organism
            .genome
            .graph
            .nodes
            .iter()
            .find(|n| n.id == organism.amp_node)?
            .operator;
        let Operator::Adsr {
            attack,
            decay,
            sustain,
            release,
        } = env
        else {
            return None;
        };
        if !(-24.0..=24.0).contains(&organism.tune_semitones)
            || !(-1.0..=1.0).contains(&organism.pan)
            || !(0.0..=2.0).contains(&organism.gain)
        {
            return None;
        }
        let mut engine =
            Engine::new_with_samples(compile(&organism.genome).ok()?, rate, seed, samples)
                .ok()?
                .smooth_voice_stealing();
        let tuning = (organism.tune_semitones / 12.).exp2();
        engine.set_pitch_ratio(tuning);
        Some(Self {
            engine,
            envelope: [attack, decay, sustain, release],
            amp_node: organism.amp_node,
            pan: organism.pan,
            gain: organism.gain,
            tuning,
        })
    }

    fn set_envelope(&mut self, values: &[f32; 22]) {
        let mut env = self.envelope;
        for (i, v) in env.iter_mut().enumerate() {
            let offset = values[6 + i] - 0.5;
            *v = if i == 2 {
                (*v + offset * 1.65).clamp(0.0, 1.0)
            } else {
                (*v * (8.0 * offset).exp2() + offset.max(0.0) * offset.max(0.0) * 0.8)
                    .clamp(0.0001, 5.0)
            };
        }
        self.engine.set_amp_envelope(self.amp_node, env);
    }
}

struct Space {
    cells: Vec<[f32; 2]>,
    index: usize,
    right_frames: usize,
    initialized: usize,
}
impl Space {
    fn new(rate: u32) -> Self {
        let frames = (rate as f32 * 0.237).round() as usize;
        Self {
            cells: vec![[0.0; 2]; frames],
            index: 0,
            right_frames: (rate as f32 * 0.173).round() as usize,
            initialized: 0,
        }
    }
    fn reset(&mut self) {
        self.initialized = 0;
        self.index = 0;
    }
    fn tick(&mut self, dry: [f32; 2], wet: f32) -> [f32; 2] {
        let len = self.cells.len();
        let l = if self.initialized >= len {
            self.cells[self.index][0]
        } else {
            0.0
        };
        let ri = (self.index + len - self.right_frames) % len;
        let r = if self.initialized >= self.right_frames {
            self.cells[ri][1]
        } else {
            0.0
        };
        self.cells[self.index] = [dry[0] + 0.26 * r, dry[1] + 0.31 * l];
        self.initialized = (self.initialized + 1).min(len);
        self.index = (self.index + 1) % len;
        [dry[0] + l * wet, dry[1] + r * wet]
    }
}

pub(crate) struct Population {
    original: Vec<Species>,
    pub(crate) generation: u32,
    offspring: Species,
    recipient: usize,
    routes: Vec<Routing>,
    features: crate::feature_routes::FeatureBus,
    matrix: crate::modulation::Matrix,
    previous: [f32; 4],
    ecology: Ecology,
    child_ecology: Ecology,
    rate: f32,
    tone: [f32; 6],
    values: [f32; 22],
    velocity: f32,
    envelope_follower: f32,
    phase: f32,
    period: u8,
    pole: [f32; 3],
    filter: [[f32; 2]; 2],
    effect: Space,
    idle_frames: u32,
    current: [f32; 4],
    target: [f32; 4],
    step: [f32; 4],
    smoothing: u32,
    motion_step: f32,
    amount: f32,
    image: f32,
    drive: f32,
    wet: f32,
}

impl Population {
    pub(crate) fn inherit_offline(&mut self, previous: &mut Self, survives: &[bool; 4]) {
        self.ecology.inherit_clock(&previous.ecology, survives);
        for (i, &survives) in survives.iter().enumerate() {
            if survives {
                std::mem::swap(
                    &mut self.original[i].engine,
                    &mut previous.original[i].engine,
                );
                self.previous[i] = previous.previous[i];
            }
        }
    }

    pub(crate) fn organism_states(&self) -> &[crate::ecology::OrganismState] {
        if self.current[3] >= 0.5 {
            self.child_ecology.organisms()
        } else {
            self.ecology.organisms()
        }
    }

    pub(crate) fn prepare(patch: Patch, rate: u32) -> Option<Self> {
        let samples = patch.prepare_samples().ok()?;
        let n = patch.organisms.len();
        let tone = [
            patch.cutoff_hz,
            patch.resonance,
            patch.motion_hz,
            patch.motion_depth,
            patch.drive,
            patch.space,
        ];
        if patch.schema_version != 1
            || !(2..=4).contains(&n)
            || patch.routes.is_empty()
            || patch.routes.len() > 16
            || patch
                .routes
                .iter()
                .any(|r| r.from >= n || r.to >= n || !(-1.0..=1.0).contains(&r.weight))
            || patch.donor.organism >= n
            || patch.recipient.organism >= n
            || patch.donor.organism == patch.recipient.organism
            || tone.iter().any(|v| !v.is_finite())
            || !(20.0..=24000.0).contains(&tone[0])
            || !(0.5..=8.0).contains(&tone[1])
            || !(0.01..=20.0).contains(&tone[2])
            || !(0.0..=1.0).contains(&tone[3])
            || !(0.1..=8.0).contains(&tone[4])
            || !(0.0..=1.0).contains(&tone[5])
            || patch.lineage.len() > 64
            || patch.behavior.iter().any(|t| !t.valid())
            || (!patch.behavior.is_empty() && patch.behavior.len() != n)
        {
            return None;
        }
        let mut original = patch
            .organisms
            .iter()
            .enumerate()
            .map(|(i, o)| Species::prepare(o, rate, patch.seed.wrapping_add(i as u64), &samples))
            .collect::<Option<Vec<_>>>()?;
        // Monitor controls isolate the mix only. Muted voices still excite their neighbours.
        let soloed = patch.organisms.iter().any(|o| o.solo);
        for (voice, organism) in original.iter_mut().zip(&patch.organisms) {
            if organism.muted || (soloed && !organism.solo) {
                voice.gain = 0.;
            }
        }
        let recipient = patch.recipient.organism;
        let mut child = patch.organisms[recipient].clone();
        child.genome = patch.offspring().ok()?.genome;
        let offspring = Species::prepare(
            &child,
            rate,
            patch.seed.wrapping_add(recipient as u64),
            &samples,
        )?;
        let mut genes = patch.behavior;
        if genes.is_empty() {
            genes.resize(n, Default::default());
        }
        let mut rules = patch.rules;
        let ecology = Ecology::prepare(&genes, &rules, rate)?;
        genes[recipient] = genes[recipient].breed(genes[patch.donor.organism], patch.seed);
        if !rules.is_empty() {
            rules[recipient] =
                rules[recipient].offspring(&rules[patch.donor.organism], patch.seed)?;
        }
        let child_ecology = Ecology::prepare(&genes, &rules, rate)?;
        let mut pop = Self {
            generation: patch.lineage.len() as u32,
            original,
            offspring,
            recipient,
            features: crate::feature_routes::FeatureBus::prepare(&patch.feature_routes, n, rate)?,
            matrix: crate::modulation::Matrix::prepare(&patch.matrix, rate)?,
            routes: patch.routes,
            previous: [0.0; 4],
            ecology,
            child_ecology,
            rate: rate as f32,
            tone,
            values: CONTROL_DEFAULTS,
            velocity: 0.0,
            envelope_follower: 0.0,
            phase: 0.0,
            period: 0,
            pole: [0.0; 3],
            filter: [[0.0; 2]; 2],
            effect: Space::new(rate),
            idle_frames: 3 * rate,
            current: [0.4, 0.32, 0.75, 0.0],
            target: [0.4, 0.32, 0.75, 0.0],
            step: [0.0; 4],
            smoothing: 0,
            motion_step: 0.0,
            amount: 0.0,
            image: 0.0,
            drive: 1.0,
            wet: 0.0,
        };
        pop.update_modulation();
        Some(pop)
    }

    fn species(&mut self) -> impl Iterator<Item = &mut Species> {
        self.original
            .iter_mut()
            .chain(std::iter::once(&mut self.offspring))
    }
    pub(crate) fn midi(&mut self, midi: Midi, id: i32) {
        if let Midi::NoteOn { velocity, .. } = midi {
            if velocity > 0 {
                self.velocity = f32::from(velocity) / 127.0;
                self.idle_frames = 0;
            }
        }
        for s in self.species() {
            s.engine.handle_midi_with_id(midi, id);
        }
    }
    pub(crate) fn sustain(&mut self, down: bool) {
        for s in self.species() {
            s.engine.sustain(down);
        }
    }
    pub(crate) fn reset(&mut self) {
        for s in self.species() {
            s.engine.reset();
        }
        self.matrix.reset();
        self.features.reset();
        self.ecology.reset();
        self.child_ecology.reset();
        self.previous = [0.0; 4];
        self.filter = [[0.0; 2]; 2];
        self.effect.reset();
        self.phase = 0.0;
        self.period = 0;
        self.velocity = 0.0;
        self.envelope_follower = 0.0;
        self.idle_frames = (3.0 * self.rate) as u32;
        self.current = self.target;
        self.smoothing = 0;
        self.update_modulation();
    }
    pub(crate) fn parameter(&mut self, id: usize, value: f32, snap: bool) {
        if self.values[id] == value && !snap {
            return;
        }
        self.values[id] = value;
        if id < 4 {
            self.target[id] = if id == 3 {
                f32::from(u8::from(value >= 0.5))
            } else {
                value
            };
            if snap {
                self.current = self.target;
                self.smoothing = 0;
            } else {
                self.smoothing = (0.008 * self.rate).ceil() as u32;
                for i in 0..4 {
                    self.step[i] = (self.target[i] - self.current[i]) / self.smoothing as f32;
                }
            }
        } else if (6..=9).contains(&id) {
            let values = self.values;
            for s in self.species() {
                s.set_envelope(&values);
            }
        } else if id == 19 || id == 20 {
            let ratio =
                (((self.values[19] - 0.5) * 24.0 + (self.values[20] - 0.5) * 4.0) / 12.0).exp2();
            for s in self.species() {
                s.engine.set_pitch_ratio(s.tuning * ratio);
            }
        } else if id == 21 {
            let seconds = value * value * 0.75;
            for s in self.species() {
                s.engine.set_glide(seconds);
            }
        }
        self.period = 0;
    }

    fn update_modulation(&mut self) {
        let v = self.values;
        let lfo = 1.0 - 4.0 * (self.phase - 0.5).abs();
        let route_signal = self
            .previous
            .iter()
            .copied()
            .fold(0.0f32, |a, b| a.max(b.abs()));
        let signals = [
            lfo,
            2.0 * self.velocity - 1.0,
            2.0 * self.envelope_follower - 1.0,
            2.0 * route_signal - 1.0,
        ];
        let base = modulation(
            (v[16] * 3.).round() as usize,
            (v[17] * 3.).round() as usize,
            v[18],
            signals,
        );
        let routed = self.matrix.tick(signals, base);
        let depth = (self.tone[3] + (v[13] - 0.5) * 1.5).clamp(0., 1.);
        let shape = (2.0 * v[5] - 1.0 + depth * lfo + routed[0]).clamp(-1., 1.);
        for (i, s) in self.original.iter_mut().enumerate() {
            s.engine
                .set_timbre((shape + self.features.offsets[i]).clamp(-1., 1.));
        }
        self.offspring
            .engine
            .set_timbre((shape + self.features.offsets[self.recipient]).clamp(-1., 1.));
        self.amount = routed[1];
        self.image = routed[3];
        let cutoff = (self.tone[0] * (7.0 * (v[10] - 0.5) + 2.0 * routed[2]).exp2())
            .clamp(25.0, 0.45 * self.rate);
        let q = (self.tone[1] * (4.0 * (v[11] - 0.5)).exp2()).clamp(0.51, 5.0);
        let g = (PI * cutoff / self.rate).tan();
        let a1 = 1.0 / (1.0 + g * (g + 1.0 / q));
        self.pole = [a1, g * a1, g * g * a1];
        self.motion_step = (self.tone[2] * (7.0 * (v[12] - 0.5)).exp2()).min(20.0) / self.rate;
        self.drive = (self.tone[4] * (5.0 * (v[14] - 0.5)).exp2()).clamp(0.25, 8.0);
        self.wet = (self.tone[5] + (v[15] - 0.5) * 1.5).clamp(0.0, 1.0);
    }

    pub(crate) fn frame(&mut self) -> [f32; 2] {
        if self.smoothing > 0 {
            self.smoothing -= 1;
            if self.smoothing == 0 {
                self.current = self.target;
            } else {
                for (v, step) in self.current.iter_mut().zip(self.step) {
                    *v += step;
                }
            }
        }
        // Biology follows the host sample clock even after the DSP tail sleeps.
        let sensitivity = self.ecology.tick(self.previous);
        let child_sensitivity = self.child_ecology.tick(self.previous);
        if self.idle_frames >= (3.0 * self.rate) as u32 {
            return [0.0; 2];
        }
        if self.period == 0 {
            self.update_modulation();
        }
        self.period = (self.period + 1) & 31;
        self.phase = (self.phase + self.motion_step).fract();
        let [blend, coupling, output, crossover] = self.current;
        let mut receives = [0.0; 4];
        for r in &self.routes {
            receives[r.to] += r.weight
                * self.previous[r.from]
                * (sensitivity[r.to] + crossover * (child_sensitivity[r.to] - sensitivity[r.to]));
        }
        let coupling = (coupling + self.amount * 0.75).clamp(0.0, 1.0);
        let n = self.original.len();
        let mut stereo = [0.0; 2];
        let mut sounding = false;
        for (i, s) in self.original.iter_mut().enumerate() {
            let input = receives[i] * coupling;
            let mut sample = s.engine.frame(input);
            // Only one population runs. Its single audition branch stays in
            // phase with the parent so topology can change under a held note.
            if i == self.recipient {
                let child = self.offspring.engine.frame(input);
                for (parent, graft) in sample.iter_mut().zip(child) {
                    *parent += (graft - *parent) * crossover;
                }
                sounding |= self.offspring.engine.active_voices() > 0;
            }
            sounding |= s.engine.active_voices() > 0;
            self.previous[i] = ((sample[0] + sample[1]) * 4.0).clamp(-1.0, 1.0);
            let weight = if i == 0 {
                1.0 - blend
            } else {
                blend / (n - 1) as f32
            };
            let level = sample.map(|x| x * s.gain * weight);
            let pan = (s.pan + self.image * 0.75).clamp(-1.0, 1.0);
            stereo[0] += level[0] * (1.0 - pan);
            stereo[1] += level[1] * (1.0 + pan);
        }
        let states = if crossover >= 0.5 {
            self.child_ecology.organisms()
        } else {
            self.ecology.organisms()
        };
        self.features.observe(self.previous, states);
        self.idle_frames = if sounding { 0 } else { self.idle_frames + 1 };
        if self.idle_frames >= (3.0 * self.rate) as u32 {
            self.filter = [[0.0; 2]; 2];
            self.effect.reset();
            return [0.0; 2];
        }
        let [a1, a2, a3] = self.pole;
        for (x, mem) in stereo.iter_mut().zip(&mut self.filter) {
            let v3 = *x - mem[1];
            let v1 = a1 * mem[0] + a2 * v3;
            let v2 = mem[1] + a2 * mem[0] + a3 * v3;
            let flush = |x: f32| if x.abs() < 1e-24 { 0.0 } else { x };
            mem[0] = flush(2.0 * v1 - mem[0]);
            mem[1] = flush(2.0 * v2 - mem[1]);
            let z = v2 * self.drive;
            *x = z / (1.0 + z.abs());
        }
        let level = (stereo[0].abs().max(stereo[1].abs()) * 5.0).min(1.0);
        self.envelope_follower += ((level - self.envelope_follower) * 0.006).clamp(-0.01, 0.01);
        self.effect
            .tick(stereo, self.wet)
            .map(|v| (v * output / 0.75).clamp(-1.0, 1.0))
    }
}
