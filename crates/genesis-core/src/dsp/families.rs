//! Version 1 kernels. All wave data are generated locally at setup. The same
//! prepared lookup tables serve every instance, with per-voice memory only.
use super::{flush, noise};
use crate::{ir::Operator, sample::PreparedSample};
use std::{f32::consts::TAU, sync::OnceLock};

const CYCLE: usize = 2048;
const SOURCE: usize = 8192;
const SOURCE_RATE: f32 = 32_000.0;
const SOURCE_HZ: f32 = 125.0;
const PARTIALS: usize = 5;
const MODES: usize = 4;

pub(super) struct SamplePlayback {
    pub source: PreparedSample,
    pub samples_per_cycle: f32,
}

pub(super) struct Input {
    pub hz: f32,
    pub signal: f32,
    pub rate: f32,
    pub timbre: f32,
}

pub(super) struct Tables {
    sine: [f32; CYCLE],
    reed: [f32; CYCLE],
    sample: [f32; SOURCE],
}

impl Tables {
    /// Called only by Engine::new, outside processing. At 32 kHz the source
    /// is a 256 ms evolving struck-string sample with 32 low-string cycles.
    pub fn shared() -> &'static Self {
        static TABLES: OnceLock<Tables> = OnceLock::new();
        TABLES.get_or_init(|| {
            let sine = std::array::from_fn(|i| (TAU * i as f32 / CYCLE as f32).sin());
            let reed = std::array::from_fn(|i| {
                let p = TAU * i as f32 / CYCLE as f32;
                let reed = (p.sin()
                    + 0.41 * (3.0 * p).sin()
                    + 0.23 * (5.0 * p).sin()
                    + 0.11 * (7.0 * p).sin())
                    / 1.75;
                // Sine transfer folds back above pi/2. Render it into the table
                // here so each voice needs a single interpolated read.
                0.65 * reed + 0.35 * (3.4 * p.sin()).sin()
            });
            let sample = std::array::from_fn(|i| {
                let t = i as f32 / SOURCE_RATE;
                let p = TAU * t * SOURCE_HZ;
                let progress = i as f32 / SOURCE as f32;
                let body = (p + 0.23 * (p * 2.0).sin()).sin();
                let wire = (p * 3.0).sin() * (0.17 + 0.13 * (progress * TAU).cos())
                    + 0.22 * (p * 7.0 + 0.6 * (progress * TAU).sin()).sin();
                (0.65 + 0.35 * (progress * TAU).cos()) * (0.70 * body + 0.55 * wire)
            });
            Self { sine, reed, sample }
        })
    }

    fn sine(&self, phase: f32) -> f32 {
        lookup(&self.sine, wrap(phase) * CYCLE as f32)
    }
}

fn wrap(x: f32) -> f32 {
    x - x.floor()
}

/// Periodic linear interpolation. N is a power of two. Phase is in samples.
fn lookup<const N: usize>(table: &[f32; N], samples: f32) -> f32 {
    let i = samples as usize;
    let a = table[i & (N - 1)];
    a + (table[(i + 1) & (N - 1)] - a) * (samples - i as f32)
}

#[derive(Clone, Copy, Default)]
pub(super) struct Memory {
    phase: [f32; PARTIALS],
    // Complex resonator state, grain heads or history, depending on the opcode.
    x: [f32; MODES],
    y: [f32; MODES],
    started: bool,
    // Frequency, partial ratios and pole coefficients are invalidated only by
    // changes to their actual controls. Fixed patches reuse them across ticks.
    last_shape: f32,
    last_pitch: f32,
    ratios: [f32; PARTIALS],
    rotation: [[f32; 2]; MODES],
    injection: f32,
}

fn advance(phase: &mut f32, increment: f32) -> f32 {
    let prior = *phase;
    *phase = wrap(prior + increment);
    prior
}

impl Tables {
    fn feedback(&self, m: &mut Memory, increment: f32, signal: f32, depth: f32) -> f32 {
        let p = advance(&mut m.phase[0], increment);
        // Two previous carrier samples stabilize high feedback indexes. This
        // delay is intrinsic to the operator and never makes a graph cycle.
        let pm = 0.43 * depth * (m.x[0] + m.x[1]) * 0.5 + 0.28 * signal;
        let out = self.sine(p + pm);
        m.x[1] = m.x[0];
        m.x[0] = out;
        out
    }

    pub(super) fn granular(
        &self,
        m: &mut Memory,
        rng: &mut u64,
        input: Input,
        grain_ms: f32,
        playback: Option<&SamplePlayback>,
    ) -> f32 {
        let Input {
            rate,
            hz,
            signal,
            timbre,
        } = input;
        let signal = signal.clamp(-1.0, 1.0);
        let grain_ms = (grain_ms + 192.0 * timbre).clamp(8.0, 200.0);
        let (length, samples_per_cycle) = playback
            .map_or((SOURCE as f32, SOURCE_RATE / SOURCE_HZ), |p| {
                (p.source.data.len() as f32, p.samples_per_cycle)
            });
        let step = samples_per_cycle * hz / rate;
        let grain_speed = (1.0 + 0.20 * signal) * 1000.0 / (rate * grain_ms);
        if !m.started {
            m.phase[1] = 0.5;
            m.x[0] = grain_start(rng, signal, length);
            m.x[1] = grain_start(rng, signal, length);
        }
        let mut sum = 0.0;
        for n in 0..2 {
            let window = 0.5 - 0.5 * self.sine(m.phase[n] + 0.25);
            let sample = match playback {
                Some(p) => {
                    let data = &p.source.data;
                    let index = m.x[n] as usize;
                    let next = if index + 1 == data.len() {
                        0
                    } else {
                        index + 1
                    };
                    data[index] + (data[next] - data[index]) * (m.x[n] - index as f32)
                }
                None => lookup(&self.sample, m.x[n]),
            };
            sum += sample * window;
            m.x[n] += step;
            if m.x[n] >= length {
                m.x[n] -= length;
                if m.x[n] >= length {
                    m.x[n] %= length;
                }
            }
            m.phase[n] += grain_speed;
            if m.phase[n] >= 1.0 {
                m.phase[n] -= 1.0;
                m.x[n] = grain_start(rng, signal, length);
            }
        }
        m.started = true;
        sum
    }

    fn modal(&self, m: &mut Memory, rate: f32, hz: f32, excitation: f32, decay: f32) -> f32 {
        if !m.started || hz != m.last_pitch || decay != m.last_shape {
            // Pole radius for a -60 dB decay after 'decay' seconds. Complex
            // rotation is stable even when frequency or decay is modulated.
            let radius = (-6.907_755 / (rate * decay)).exp();
            m.injection = (1.0 - radius * radius).sqrt() * 1.8;
            for (i, ratio) in [1.0, 2.756, 5.404, 8.933].into_iter().enumerate() {
                let f = hz * ratio / rate;
                m.rotation[i] = if f < 0.47 {
                    [radius * self.sine(f + 0.25), radius * self.sine(f)]
                } else {
                    [0.0; 2]
                };
            }
            m.last_pitch = hz;
            m.last_shape = decay;
        }
        let mut sum = 0.0;
        for i in 0..MODES {
            let [c, s] = m.rotation[i];
            let x = m.x[i];
            m.x[i] = flush(c * x - s * m.y[i] + excitation * m.injection);
            m.y[i] = flush(s * x + c * m.y[i]);
            sum += m.y[i] / (1 + i) as f32;
        }
        sum / (1.0 + sum.abs())
    }

    fn spectral(&self, m: &mut Memory, increment: f32, signal: f32, stretch: f32) -> f32 {
        if !m.started || m.last_shape != stretch {
            for (i, ratio) in m.ratios.iter_mut().enumerate() {
                let harmonic = (i + 1) as f32;
                *ratio = harmonic * (1.0 + 0.08 * stretch * (harmonic * harmonic - 1.0)).sqrt();
            }
            m.last_shape = stretch;
        }
        let mut sum = 0.0;
        for (i, weight) in [0.44, 0.24, 0.15, 0.10, 0.07].into_iter().enumerate() {
            let step = increment * m.ratios[i];
            // Fade out partials approaching Nyquist, preserving fundamental pitch.
            let guard = ((0.48 - step) * 20.0).clamp(0.0, 1.0);
            let p = advance(&mut m.phase[i], step);
            sum += weight * guard * self.sine(p + 0.045 * signal * i as f32);
        }
        sum
    }

    fn chaotic(&self, m: &mut Memory, increment: f32, signal: f32, instability: f32) -> f32 {
        if !m.started {
            m.x[0] = 0.317;
            m.x[1] = 0.317;
        }
        let p = advance(&mut m.phase[0], increment);
        if m.phase[0] < p {
            let r = (3.45 + 0.535 * instability + 0.011 * signal).clamp(3.4, 3.998);
            m.x[0] = m.x[1];
            m.x[1] = r * m.x[0] * (1.0 - m.x[0]);
        }
        let orbit = m.x[0] + (m.x[1] - m.x[0]) * p;
        self.sine(p + ((orbit - 0.5) * instability * 0.73 + 0.20 * signal) * self.sine(p))
    }

    fn wavefold(&self, m: &mut Memory, increment: f32, signal: f32, shape: f32) -> f32 {
        let p = advance(&mut m.phase[0], increment);
        // A two-segment monotonic phase distortion map sweeps a wavetable
        // morph from sine to reed. The bounded breakpoint avoids singularities.
        let pivot = (0.5 - 0.40 * shape + 0.15 * signal).clamp(0.07, 0.93);
        let warped = if p < pivot {
            0.5 * p / pivot
        } else {
            0.5 + 0.5 * (p - pivot) / (1.0 - pivot)
        };
        let a = self.sine(warped);
        let b = lookup(&self.reed, warped * CYCLE as f32);
        a + (b - a) * shape
    }

    pub(super) fn tick(&self, m: &mut Memory, op: Operator, input: Input, rng: &mut u64) -> f32 {
        let Input {
            hz,
            signal,
            rate,
            timbre,
        } = input;
        let signal = signal.clamp(-1.0, 1.0);
        let unit = |base: f32| (base + timbre).clamp(0.0, 1.0);
        let inc = (hz / rate).min(0.47);
        let out = match op {
            Operator::FeedbackFm { feedback } => self.feedback(m, inc, signal, unit(feedback)),
            Operator::Granular { grain_ms } => self.granular(
                m,
                rng,
                Input {
                    hz,
                    signal,
                    rate,
                    timbre,
                },
                grain_ms,
                None,
            ),
            Operator::Modal { decay } => self.modal(
                m,
                rate,
                hz,
                signal,
                (decay + 2.98 * timbre).clamp(0.02, 3.0),
            ),
            Operator::Spectral { stretch } => self.spectral(m, inc, signal, unit(stretch)),
            Operator::Chaos { instability } => self.chaotic(m, inc, signal, unit(instability)),
            Operator::WavefoldTable { shape } => self.wavefold(m, inc, signal, unit(shape)),
            _ => unreachable!("only family instructions reach this kernel"),
        };
        m.started = true;
        out
    }
}

fn grain_start(rng: &mut u64, signal: f32, length: f32) -> f32 {
    wrap(noise(rng) * 0.38 + 0.5 + signal * 0.12) * length
}
