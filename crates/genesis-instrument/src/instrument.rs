use crate::{
    bank::{factory_patch, Patch},
    patch_dsp::Population,
    Duet,
};
use genesis_core::dsp::{Midi, VOICES};

pub const PROGRAM_NAMES: [&str; 7] = [
    "Duet",
    "Alloy Strike",
    "Grain Veil",
    "Rift Bass",
    "Feedback Bloom",
    "Prism Lead",
    "Tidal Choir",
];
pub const CONTROL_DEFAULTS: [f32; 22] = [
    0.4, 0.32, 0.75, 0.0, 0.0, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.0, 0.0,
    0.5, 0.5, 0.5, 0.0,
];

#[derive(Clone, Copy)]
struct Held {
    key: u8,
    velocity: u8,
    id: i32,
    down: bool,
}

/// Prepared factory populations. The audio thread runs just the selected one.
/// Program changes ramp down the output before an eight-note bounded reattack
/// into the prepared new population. Old release tails end at the switch.
pub struct Instrument {
    duet: Box<Duet>,
    bank: Vec<Population>,
    program: usize,
    pending: usize,
    values: [f32; 22],
    started: bool,
    fade: f32,
    fade_step: f32,
    held: [Option<Held>; VOICES],
    pedal: bool,
}

impl Instrument {
    /// Rearticulate the bounded ledger in a different, already prepared
    /// ecosystem. Host note IDs and pedal-held keys survive model changes.
    /// The caller crossfades old phase/envelope memory into the new voices.
    pub(crate) fn transfer_notes_from(&mut self, source: &Self) {
        self.sustain(source.pedal);
        for note in source.held.into_iter().flatten() {
            self.midi_with_id(
                Midi::NoteOn {
                    note: note.key,
                    velocity: note.velocity,
                },
                note.id,
            );
            if !note.down {
                self.midi_with_id(Midi::NoteOff { note: note.key }, note.id);
            }
        }
    }

    pub fn active_generation(&self) -> u32 {
        if self.program == 0 {
            0
        } else {
            self.bank[self.program - 1].generation
        }
    }

    /// Offline replay only. Retain held keys and the surviving genomes' exact
    /// voice and resource states; the new offspring starts at the scheduled sample.
    pub(crate) fn inherit_colony(&mut self, old: &mut Self, survivors: &[bool; 4]) {
        debug_assert_eq!((self.program, old.program), (1, 1));
        self.held = old.held;
        self.pedal = old.pedal;
        self.activate();
        self.bank[0].inherit_offline(&mut old.bank[0], survivors);
        self.started = old.started;
    }

    pub fn organism_states(&self) -> &[crate::ecology::OrganismState] {
        if self.program == 0 {
            &[]
        } else {
            self.bank[self.program - 1].organism_states()
        }
    }

    pub fn new(rate: u32) -> Option<Self> {
        let patches = (1..=6).map(factory_patch).collect::<Option<Vec<_>>>()?;
        Self::prepare(rate, patches, 0)
    }
    /// Imported ecosystem occupies program slot 1; the legacy Duet remains
    /// available at slot zero, with the same MIDI/parameter ABI.
    pub fn from_patch(rate: u32, patch: Patch) -> Option<Self> {
        let mut patches = vec![patch];
        for index in 2..=6 {
            patches.push(factory_patch(index)?);
        }
        Self::prepare(rate, patches, 1)
    }
    fn prepare(rate: u32, patches: Vec<Patch>, program: usize) -> Option<Self> {
        let duet = Box::new(Duet::new(rate)?);
        let bank = patches
            .into_iter()
            .map(|p| Population::prepare(p, rate))
            .collect::<Option<Vec<_>>>()?;
        let mut values = CONTROL_DEFAULTS;
        values[4] = program as f32 / 6.0;
        Some(Self {
            duet,
            bank,
            program,
            pending: program,
            values,
            started: false,
            fade: 1.0,
            fade_step: 1.0 / (0.008 * rate as f32).ceil(),
            held: [None; VOICES],
            pedal: false,
        })
    }
    pub fn set_parameter(&mut self, id: usize, value: f32) {
        if id >= self.values.len() || !value.is_finite() {
            return;
        }
        let value = value.clamp(0.0, 1.0);
        if id == 4 {
            let program = (value * 6.0).round() as usize;
            if program > self.bank.len() {
                return;
            }
            self.values[id] = program as f32 / 6.0;
            self.pending = program;
            if !self.started && self.program != self.pending {
                self.activate();
            }
        } else {
            self.values[id] = value;
            self.apply(id, !self.started);
        }
    }

    fn apply(&mut self, id: usize, snap: bool) {
        if self.program > 0 {
            self.bank[self.program - 1].parameter(id, self.values[id], snap);
        } else {
            match id {
                0..=3 => self.duet.set_parameter(id, self.values[id]),
                19 | 20 => {
                    let ratio = (((self.values[19] - 0.5) * 24.0 + (self.values[20] - 0.5) * 4.0)
                        / 12.0)
                        .exp2();
                    for engine in &mut self.duet.engines {
                        engine.set_pitch_ratio(ratio);
                    }
                }
                21 => {
                    let seconds = self.values[21].powi(2) * 0.75;
                    for engine in &mut self.duet.engines {
                        engine.set_glide(seconds);
                    }
                }
                _ => {}
            }
        }
    }

    fn activate(&mut self) {
        self.program = self.pending;
        if self.program == 0 {
            self.duet.reset();
        } else {
            self.bank[self.program - 1].reset();
        }
        for id in 0..self.values.len() {
            if id != 4 {
                self.apply(id, true);
            }
        }
        if self.program == 0 {
            self.duet.sustain(self.pedal);
        } else {
            self.bank[self.program - 1].sustain(self.pedal);
        }
        for note in self.held.into_iter().flatten() {
            self.dispatch(
                Midi::NoteOn {
                    note: note.key,
                    velocity: note.velocity,
                },
                note.id,
            );
            if !note.down {
                self.dispatch(Midi::NoteOff { note: note.key }, note.id);
            }
        }
    }

    pub fn reset(&mut self) {
        self.held.fill(None);
        self.pedal = false;
        self.fade = 1.0;
        self.started = false;
        self.activate();
    }
    pub fn sustain(&mut self, down: bool) {
        self.pedal = down;
        if !down {
            for n in &mut self.held {
                if n.is_some_and(|h| !h.down) {
                    *n = None;
                }
            }
        }
        if self.program == 0 {
            self.duet.sustain(down);
        } else {
            self.bank[self.program - 1].sustain(down);
        }
    }
    pub fn midi(&mut self, midi: Midi) {
        self.midi_with_id(midi, -1);
    }
    pub fn midi_with_id(&mut self, midi: Midi, id: i32) {
        match midi {
            Midi::NoteOn { note, velocity } if velocity != 0 => {
                if note > 127 || velocity > 127 {
                    return;
                }
                let slot = self
                    .held
                    .iter()
                    .position(Option::is_none)
                    .or_else(|| self.held.iter().position(|h| h.is_some_and(|v| !v.down)))
                    .unwrap_or(0);
                self.held[slot..].rotate_left(1);
                self.held[VOICES - 1] = Some(Held {
                    key: note,
                    velocity,
                    id,
                    down: true,
                });
            }
            Midi::NoteOff { note } | Midi::NoteOn { note, .. } => {
                if let Some(slot) = self
                    .held
                    .iter_mut()
                    .find(|h| h.is_some_and(|v| v.down && v.key == note && (id < 0 || v.id == id)))
                {
                    if self.pedal {
                        if let Some(h) = slot.as_mut() {
                            h.down = false;
                        }
                    } else {
                        *slot = None;
                    }
                }
            }
            Midi::AllNotesOff => {
                self.held.fill(None);
                self.pedal = false;
            }
        }
        self.dispatch(midi, id);
    }
    fn dispatch(&mut self, midi: Midi, id: i32) {
        if self.program == 0 {
            self.duet.midi_with_id(midi, id);
        } else {
            self.bank[self.program - 1].midi(midi, id);
        }
    }
    pub fn frame(&mut self) -> [f32; 2] {
        self.started = true;
        if self.pending != self.program {
            self.fade = (self.fade - self.fade_step).max(0.0);
            if self.fade == 0.0 {
                self.activate();
            }
        } else if self.fade < 1.0 {
            self.fade = (self.fade + self.fade_step).min(1.0);
        }
        let frame = if self.program == 0 {
            self.duet.frame()
        } else {
            self.bank[self.program - 1].frame()
        };
        if self.fade == 1.0 {
            frame
        } else {
            frame.map(|x| x * self.fade)
        }
    }
}

#[cfg(test)]
mod adoption_tests {
    use super::*;

    #[test]
    fn held_ids_and_pedal_releases_survive_prepared_engine_transfer() {
        let mut source = Instrument::new(24_000).unwrap();
        let mut child = Instrument::new(24_000).unwrap();
        child.set_parameter(4, 5.0 / 6.0);
        source.sustain(true);
        for id in [1, 2] {
            source.midi_with_id(
                Midi::NoteOn {
                    note: 57,
                    velocity: 90,
                },
                id,
            );
        }
        source.midi_with_id(Midi::NoteOff { note: 57 }, 1);
        child.transfer_notes_from(&source);
        assert!(child.pedal);
        assert_eq!(
            child
                .held
                .into_iter()
                .flatten()
                .map(|n| (n.id, n.down))
                .collect::<Vec<_>>(),
            vec![(1, false), (2, true)]
        );
        child.sustain(false);
        assert_eq!(child.held.into_iter().flatten().count(), 1);
        child.midi_with_id(Midi::NoteOff { note: 57 }, 2);
        assert_eq!(child.held.into_iter().flatten().count(), 0);
    }
}
