use crate::ir::{Operator, Plan, MAX_NODES};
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
    hz: f32,
    velocity: f32,
    serial: u64,
    held: bool,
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
            hz: 0.0,
            velocity: 0.0,
            serial: 0,
            held: false,
            elapsed: 0,
            remaining: 0,
            release_elapsed: 0,
            state: [State::default(); MAX_NODES],
            scratch: [0.0; MAX_NODES],
        }
    }
}

impl Voice {
    fn active(&self) -> bool {
        self.held || self.remaining > 0
    }

    fn release(&mut self, tail: u32) {
        if self.held {
            self.held = false;
            self.remaining = tail;
        }
    }

    fn tick(&mut self, plan: &Plan, rate: f32, filter_coefficients: &[f32; MAX_NODES]) -> [f32; 2] {
        let age = self.elapsed as f32 / rate;
        let release_age = self.release_elapsed as f32 / rate;
        for (index, instruction) in plan.instructions.iter().enumerate() {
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
                Operator::Mix => 0.5 * (a + b),
                Operator::PhaseMod { radians } => (TAU * phase(state, a, rate) + b * radians).sin(),
                Operator::LowPass { .. } => {
                    state.value += (a - state.value) * filter_coefficients[index];
                    state.value = flush(state.value);
                    state.value
                }
            };
            self.scratch[index] = flush(value);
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
    rate: f32,
    seed: u64,
    voices: [Voice; VOICES],
    serial: u64,
    release_frames: u32,
    guarded_samples: u64,
    filter_coefficients: [f32; MAX_NODES],
}

impl Engine {
    pub fn new(plan: Plan, sample_rate: u32, seed: u64) -> Result<Self, EngineError> {
        if !(44_100..=96_000).contains(&sample_rate) {
            return Err(EngineError::SampleRate);
        }
        let rate = sample_rate as f32;
        let mut filter_coefficients = [0.0; MAX_NODES];
        for (index, instruction) in plan.instructions.iter().enumerate() {
            if let Operator::LowPass { hz } = instruction.operator {
                filter_coefficients[index] = 1.0 - (-TAU * hz / rate).exp();
            }
        }
        Ok(Self {
            release_frames: (rate * plan.release_seconds).ceil() as u32,
            rate,
            plan,
            seed,
            voices: [Voice::default(); VOICES],
            serial: 0,
            guarded_samples: 0,
            filter_coefficients,
        })
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|voice| voice.active()).count()
    }

    pub fn guarded_samples(&self) -> u64 {
        self.guarded_samples
    }

    fn event(&mut self, midi: Midi) {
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
                            .min_by_key(|(_, voice)| (voice.held, voice.serial))
                            .map_or(0, |(index, _)| index)
                    });
                self.serial = self.serial.wrapping_add(1);
                let mut voice = Voice {
                    hz: 440.0 * 2.0_f32.powf((f32::from(note) - 69.0) / 12.0),
                    velocity: f32::from(velocity) / 127.0,
                    note,
                    serial: self.serial,
                    held: true,
                    ..Voice::default()
                };
                for (index, state) in voice.state.iter_mut().enumerate() {
                    let key = self.serial.wrapping_mul(0x9e37_79b9_7f4a_7c15)
                        ^ (index as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9)
                        ^ self.seed;
                    state.rng = if key == 0 { 0x94d0_49bb_1331_11eb } else { key };
                }
                self.voices[slot] = voice;
            }
            Midi::NoteOff { note } | Midi::NoteOn { note, .. } => {
                // Match repeated notes in note-on order.
                if let Some(voice) = self
                    .voices
                    .iter_mut()
                    .filter(|voice| voice.held && voice.note == note)
                    .min_by_key(|voice| voice.serial)
                {
                    voice.release(self.release_frames);
                }
            }
            Midi::AllNotesOff => {
                for voice in &mut self.voices {
                    voice.release(self.release_frames);
                }
            }
        }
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
                self.event(event.midi);
            }
            let mut sum = [0.0; 2];
            for voice in &mut self.voices {
                if voice.active() {
                    let stereo = voice.tick(&self.plan, self.rate, &self.filter_coefficients);
                    sum[0] += stereo[0];
                    sum[1] += stereo[1];
                }
            }
            *output = sum.map(|value| {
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
            });
        }
        Ok(())
    }
}
