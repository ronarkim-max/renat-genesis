mod families;
mod schedule;

use crate::ir::{NodeId, Operator, Plan, MAX_NODES};
use crate::sample::{PreparedSample, SampleId};
use families::{Memory, SamplePlayback, Tables};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

pub const VOICES: usize = 8;
pub const ENGINE_VERSION: u16 = 1;
const MASTER: f32 = 0.12;

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Midi {
    NoteOn { note: u8, velocity: u8 },
    NoteOff { note: u8 },
    AllNotesOff,
}

impl Midi {
    fn valid(self) -> bool {
        match self {
            Self::NoteOn { note, velocity } => note < 128 && velocity < 128,
            Self::NoteOff { note } => note < 128,
            Self::AllNotesOff => true,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub frame: usize,
    pub midi: Midi,
}

#[derive(Debug, PartialEq, Eq)]
pub enum EngineError {
    MissingAsset(SampleId),
    SampleRate,
    Event(usize),
}

#[derive(Clone, Copy, Default)]
struct State {
    value: f32,
    rng: u64,
}

#[derive(Clone, Copy)]
struct Voice {
    note: u8,
    note_id: i32,
    hz: f32,
    base_hz: f32,
    target_hz: f32,
    glide_step: f32,
    glide_remaining: u32,
    velocity: f32,
    serial: u64,
    held: bool,
    key_down: bool,
    elapsed: u32,
    remaining: u32,
    release_elapsed: u32,
    state: [State; MAX_NODES],
    scratch: [f32; MAX_NODES],
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            note: 0,
            note_id: -1,
            hz: 0.0,
            base_hz: 0.0,
            target_hz: 0.0,
            glide_step: 0.0,
            glide_remaining: 0,
            velocity: 0.0,
            serial: 0,
            held: false,
            key_down: false,
            elapsed: 0,
            remaining: 0,
            release_elapsed: 0,
            state: [State::default(); MAX_NODES],
            scratch: [0.0; MAX_NODES],
        }
    }
}

// Only stateful synthesis-family nodes reserve this per-voice memory. Legacy
// plans have empty vectors; note-on, reset and graph execution never resize.
type VoiceFamilies = Vec<Memory>;
struct ModelSetup {
    samples: Vec<Option<SamplePlayback>>,
    tables: &'static Tables,
    slots: [usize; MAX_NODES],
    timbre: f32,
    amp: Option<schedule::AmpTail>,
}

impl Voice {
    fn active(&self) -> bool {
        self.held || self.remaining > 0
    }

    fn release(&mut self, tail: u32) {
        self.key_down = false;
        if self.held {
            self.held = false;
            self.remaining = tail;
        }
    }

    fn tick(
        &mut self,
        plan: &Plan,
        rate: f32,
        filter_coefficients: &[f32; MAX_NODES],
        neighbor: f32,
        family: &mut [Memory],
        models: &ModelSetup,
    ) -> [f32; 2] {
        let age = self.elapsed as f32 / rate;
        let release_age = self.release_elapsed as f32 / rate;
        let instructions = plan.active();
        let body = if let Some(tail) = &models.amp {
            &instructions[..tail.body]
        } else {
            instructions
        };
        for instruction in body {
            let index = instruction.slot;
            let [a, b] = instruction.inputs.map(|source| self.scratch[source]);
            let state = &mut self.state[index];
            let value = match instruction.operator {
                Operator::Pitch => self.hz,
                Operator::Velocity => self.velocity,
                Operator::Gate => f32::from(u8::from(self.held)),
                Operator::Sine { ratio } => (TAU * phase(state, a * ratio, rate)).sin(),
                Operator::Triangle { ratio } => {
                    1.0 - 4.0 * (phase(state, a * ratio, rate) - 0.5).abs()
                }
                Operator::Neighbor => neighbor,
                Operator::Noise => noise(&mut state.rng),
                Operator::Adsr {
                    attack,
                    decay,
                    sustain,
                    release,
                } => {
                    if a == 0.0 {
                        state.value * remaining_fraction(release_age, release)
                    } else {
                        state.value = if age < attack {
                            age / attack
                        } else {
                            sustain + (1.0 - sustain) * remaining_fraction(age - attack, decay)
                        };
                        state.value
                    }
                }
                Operator::Gain { linear } => a * linear,
                Operator::Vca | Operator::Ring => a * b,
                Operator::Add => a + b,
                Operator::Mix => 0.5 * (a + b),
                Operator::PhaseMod { radians } => (TAU * phase(state, a, rate) + b * radians).sin(),
                Operator::SampleGrains { grain_ms, .. } => {
                    let slot = models.slots[index];
                    models.tables.granular(
                        &mut family[slot],
                        &mut state.rng,
                        families::Input {
                            hz: a,
                            signal: b,
                            rate,
                            timbre: models.timbre,
                        },
                        grain_ms,
                        models.samples[slot].as_ref(),
                    )
                }
                op @ (Operator::FeedbackFm { .. }
                | Operator::Granular { .. }
                | Operator::Modal { .. }
                | Operator::Spectral { .. }
                | Operator::Chaos { .. }
                | Operator::WavefoldTable { .. }) => models.tables.tick(
                    &mut family[models.slots[index]],
                    op,
                    families::Input {
                        hz: a,
                        signal: b,
                        rate,
                        timbre: models.timbre,
                    },
                    &mut state.rng,
                ),
                Operator::LowPass { .. } => {
                    state.value += (a - state.value) * filter_coefficients[index];
                    state.value = flush(state.value);
                    state.value
                }
            };
            self.scratch[index] = flush(value);
        }
        if let Some(tail) = &models.amp {
            tail.finish(self, plan, age, release_age);
        }
        self.elapsed = self.elapsed.saturating_add(1);
        if !self.held {
            self.remaining -= 1;
            self.release_elapsed += 1;
        }
        plan.stereo.map(|slot| self.scratch[slot])
    }
}

fn remaining_fraction(elapsed: f32, duration: f32) -> f32 {
    if duration == 0.0 {
        0.0
    } else {
        (1.0 - elapsed / duration).max(0.0)
    }
}

fn flush(value: f32) -> f32 {
    if value.abs() < f32::MIN_POSITIVE {
        0.0
    } else {
        value
    }
}

fn phase(state: &mut State, hz: f32, rate: f32) -> f32 {
    let previous = state.value;
    state.value = (previous + (hz / rate).min(0.49)).fract();
    previous
}

fn noise(state: &mut u64) -> f32 {
    let mut bits = *state;
    bits ^= bits >> 12;
    bits ^= bits << 25;
    bits ^= bits >> 27;
    *state = bits;
    let sample = bits.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 40;
    sample as f32 * (1.0 / 8_388_608.0) - 1.0
}

pub struct Engine {
    plan: Plan,
    models: ModelSetup,
    family_voices: [VoiceFamilies; VOICES],
    rate: f32,
    seed: u64,
    voices: [Voice; VOICES],
    serial: u64,
    pitch_ratio: f32,
    glide_frames: u32,
    last_note_hz: Option<f32>,
    release_frames: u32,
    guarded_samples: u64,
    steal_residual: [f32; 2],
    pedal_down: bool,
    steal_decay: f32,
    filter_coefficients: [f32; MAX_NODES],
}

impl Engine {
    pub fn new(plan: Plan, sample_rate: u32, seed: u64) -> Result<Self, EngineError> {
        Self::new_with_samples(plan, sample_rate, seed, &[])
    }

    /// Resolves immutable, validated sample assets outside the audio callback.
    pub fn new_with_samples(
        mut plan: Plan,
        sample_rate: u32,
        seed: u64,
        assets: &[PreparedSample],
    ) -> Result<Self, EngineError> {
        if !(8_000..=384_000).contains(&sample_rate) {
            return Err(EngineError::SampleRate);
        }
        let rate = sample_rate as f32;
        let mut filter_coefficients = [0.0; MAX_NODES];
        let mut samples = Vec::new();
        // Verify dormant branches too, so reactivating a saved branch cannot
        // silently substitute the built-in source.
        for instruction in &plan.instructions {
            if let Operator::SampleGrains { asset, .. } = instruction.operator {
                if !assets.iter().any(|s| s.id == asset) {
                    return Err(EngineError::MissingAsset(asset));
                }
            }
        }
        let mut model_count = 0;
        let mut slots = [0; MAX_NODES];
        for instruction in plan.active() {
            let index = instruction.slot;
            if matches!(
                instruction.operator,
                Operator::FeedbackFm { .. }
                    | Operator::Granular { .. }
                    | Operator::SampleGrains { .. }
                    | Operator::Modal { .. }
                    | Operator::Spectral { .. }
                    | Operator::Chaos { .. }
                    | Operator::WavefoldTable { .. }
            ) {
                let playback = if let Operator::SampleGrains {
                    asset, root_note, ..
                } = instruction.operator
                {
                    let source = assets
                        .iter()
                        .find(|s| s.id == asset)
                        .ok_or(EngineError::MissingAsset(asset))?;
                    let root_hz = 440.0 * 2.0_f32.powf((f32::from(root_note) - 69.0) / 12.0);
                    Some(SamplePlayback {
                        samples_per_cycle: source.rate as f32 / root_hz,
                        source: source.clone(),
                    })
                } else {
                    None
                };
                samples.push(playback);
                slots[index] = model_count;
                model_count += 1;
            }
            if let Operator::LowPass { hz } = instruction.operator {
                filter_coefficients[index] = 1.0 - (-TAU * hz / rate).exp();
            }
        }
        let amp = schedule::AmpTail::prepare(&mut plan);
        Ok(Self {
            pitch_ratio: 1.0,
            glide_frames: 0,
            last_note_hz: None,
            models: ModelSetup {
                samples,
                tables: Tables::shared(),
                slots,
                timbre: 0.0,
                amp,
            },
            family_voices: std::array::from_fn(|_| vec![Memory::default(); model_count]),
            release_frames: (rate * plan.release_seconds).ceil() as u32,
            rate,
            plan,
            seed,
            voices: [Voice::default(); VOICES],
            serial: 0,
            guarded_samples: 0,
            steal_residual: [0.0; 2],
            pedal_down: false,
            steal_decay: 0.0,
            filter_coefficients,
        })
    }

    /// Stolen factory voices have a zero initial attack level. Carry the last
    /// displaced sample into an exponential transition (−60 dB at 4 ms).
    /// Legacy standalone renders keep their original hard-steal behavior.
    pub fn smooth_voice_stealing(mut self) -> Self {
        self.steal_decay = (0.001_f32.ln() / (self.rate * 0.004)).exp();
        self
    }

    /// Reset at a host discontinuity, retaining the allocated plan and coefficients.
    pub fn reset(&mut self) {
        self.last_note_hz = None;
        self.voices.fill(Voice::default());
        for states in &mut self.family_voices {
            states.fill(Memory::default());
        }
        self.steal_residual = [0.0; 2];
        self.pedal_down = false;
        self.serial = 0;
        self.guarded_samples = 0;
    }

    /// Retune held and releasing voices without restarting their phase or envelopes.
    pub fn set_pitch_ratio(&mut self, ratio: f32) {
        if ratio.is_finite() && (0.125..=8.0).contains(&ratio) && ratio != self.pitch_ratio {
            self.pitch_ratio = ratio;
            for voice in &mut self.voices {
                voice.hz = voice.base_hz * ratio;
            }
        }
    }

    /// New notes glide from the previous strike on this instrument. A chord's
    /// simultaneous strikes follow MIDI event order. Existing slides finish on time.
    pub fn set_glide(&mut self, seconds: f32) {
        if seconds.is_finite() {
            self.glide_frames = (seconds.clamp(0.0, 2.0) * self.rate).round() as u32;
        }
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|voice| voice.active()).count()
    }

    pub fn guarded_samples(&self) -> u64 {
        self.guarded_samples
    }

    /// Offset the authored family timbre within its declared parameter range.
    pub fn set_timbre(&mut self, value: f32) {
        if value.is_finite() {
            self.models.timbre = value.clamp(-1.0, 1.0);
        }
    }

    /// Override one prepared ADSR by stable node ID, leaving excitation and
    /// modulation envelopes independent. Changing release updates sounding tails.
    pub fn set_amp_envelope(&mut self, node_id: NodeId, envelope: [f32; 4]) -> bool {
        let [attack, decay, sustain, release] = envelope;
        let op = Operator::Adsr {
            attack,
            decay,
            sustain,
            release,
        };
        if !op.parameters_valid() {
            return false;
        }
        let Some(existing) = self.plan.instructions.iter_mut().find(|instruction| {
            instruction.node_id == node_id && matches!(instruction.operator, Operator::Adsr { .. })
        }) else {
            return false;
        };
        if existing.operator == op {
            return true;
        }
        existing.operator = op;
        let mut longest = 0.0_f32;
        for instruction in &self.plan.instructions {
            if let Operator::Adsr { release, .. } = instruction.operator {
                longest = longest.max(release);
            }
        }
        self.release_frames = (longest * self.rate).ceil() as u32;
        for voice in &mut self.voices {
            if !voice.held && voice.remaining > 0 {
                voice.remaining = self.release_frames.saturating_sub(voice.release_elapsed);
            }
        }
        true
    }

    pub fn sustain(&mut self, down: bool) {
        if self.pedal_down && !down {
            for voice in &mut self.voices {
                if !voice.key_down {
                    voice.release(self.release_frames);
                }
            }
        }
        self.pedal_down = down;
    }

    pub fn handle_midi(&mut self, midi: Midi) {
        self.handle_midi_with_id(midi, -1);
    }

    /// Nonnegative IDs identify overlapping host note instances. Hosts without
    /// IDs and legacy MIDI files use the original same-key FIFO release policy.
    pub fn handle_midi_with_id(&mut self, midi: Midi, note_id: i32) {
        if !midi.valid() {
            return;
        }
        match midi {
            Midi::NoteOn { note, velocity } if velocity != 0 => {
                let slot = self
                    .voices
                    .iter()
                    .position(|voice| !voice.active())
                    .unwrap_or_else(|| {
                        self.voices
                            .iter()
                            .enumerate()
                            .min_by_key(|(_, voice)| (voice.held, voice.key_down, voice.serial))
                            .map_or(0, |(index, _)| index)
                    });
                let displaced = &self.voices[slot];
                if self.steal_decay > 0.0 && displaced.active() {
                    for (residual, output) in self.steal_residual.iter_mut().zip(self.plan.stereo) {
                        *residual += displaced.scratch[output];
                    }
                }
                self.serial = self.serial.wrapping_add(1);
                let target_hz = 440.0 * 2.0_f32.powf((f32::from(note) - 69.0) / 12.0);
                let start_hz = if self.glide_frames > 0 {
                    self.last_note_hz.unwrap_or(target_hz)
                } else {
                    target_hz
                };
                self.last_note_hz = Some(target_hz);
                let mut voice = Voice {
                    hz: start_hz * self.pitch_ratio,
                    base_hz: start_hz,
                    target_hz,
                    glide_remaining: if start_hz == target_hz {
                        0
                    } else {
                        self.glide_frames
                    },
                    glide_step: (target_hz - start_hz) / self.glide_frames.max(1) as f32,
                    velocity: f32::from(velocity) / 127.0,
                    note,
                    note_id,
                    serial: self.serial,
                    held: true,
                    key_down: true,
                    ..Voice::default()
                };
                for (index, state) in voice.state.iter_mut().enumerate() {
                    let key = self.serial.wrapping_mul(0x9e37_79b9_7f4a_7c15)
                        ^ (index as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9)
                        ^ self.seed;
                    state.rng = if key == 0 { 0x94d0_49bb_1331_11eb } else { key };
                }
                self.family_voices[slot].fill(Memory::default());
                self.voices[slot] = voice;
            }
            Midi::NoteOff { note } | Midi::NoteOn { note, .. } => {
                // Match repeated notes in note-on order.
                if let Some(voice) = self
                    .voices
                    .iter_mut()
                    .filter(|voice| {
                        voice.key_down
                            && voice.note == note
                            && (note_id < 0 || note_id == voice.note_id)
                    })
                    .min_by_key(|voice| voice.serial)
                {
                    voice.key_down = false;
                    if !self.pedal_down {
                        voice.release(self.release_frames);
                    }
                }
            }
            Midi::AllNotesOff => {
                self.pedal_down = false;
                for voice in &mut self.voices {
                    voice.release(self.release_frames);
                }
            }
        }
    }

    /// Advance all voices once. The neighbor sample is a bounded mono signal.
    pub fn frame(&mut self, neighbor: f32) -> [f32; 2] {
        let neighbor = if neighbor.is_finite() {
            neighbor.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let mut sum = self.steal_residual;
        for residual in &mut self.steal_residual {
            *residual = flush(*residual * self.steal_decay);
        }
        for (voice_index, voice) in self.voices.iter_mut().enumerate() {
            if voice.active() {
                if voice.glide_remaining > 0 {
                    voice.glide_remaining -= 1;
                    voice.base_hz = if voice.glide_remaining == 0 {
                        voice.target_hz
                    } else {
                        voice.base_hz + voice.glide_step
                    };
                    voice.hz = voice.base_hz * self.pitch_ratio;
                }
                let stereo = voice.tick(
                    &self.plan,
                    self.rate,
                    &self.filter_coefficients,
                    neighbor,
                    &mut self.family_voices[voice_index],
                    &self.models,
                );
                sum[0] += stereo[0];
                sum[1] += stereo[1];
            }
        }
        sum.map(|value| {
            let value = value * MASTER;
            if !value.is_finite() {
                self.guarded_samples = self.guarded_samples.saturating_add(1);
                0.0
            } else if value.abs() > 1.0 {
                self.guarded_samples = self.guarded_samples.saturating_add(1);
                value.clamp(-1.0, 1.0)
            } else {
                flush(value)
            }
        })
    }

    /// Offsets are relative to the buffer, sorted and strictly inside it.
    /// A malformed block leaves audio and voice state untouched.
    pub fn process(
        &mut self,
        output: &mut [[f32; 2]],
        events: &[Event],
    ) -> Result<(), EngineError> {
        let mut previous = 0;
        for (index, event) in events.iter().enumerate() {
            if event.frame < previous || event.frame >= output.len() || !event.midi.valid() {
                return Err(EngineError::Event(index));
            }
            previous = event.frame;
        }

        let mut pending = events.iter().peekable();
        for (frame, output) in output.iter_mut().enumerate() {
            while let Some(event) = pending.next_if(|event| event.frame == frame) {
                self.handle_midi(event.midi);
            }
            *output = self.frame(0.0);
        }
        Ok(())
    }
}
