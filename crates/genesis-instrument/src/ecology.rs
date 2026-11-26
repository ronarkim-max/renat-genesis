//! Sample-clocked ecology. Energy governs access to neighbour signals while
//! MIDI, oscillator phase and amplitude envelopes remain under performer control.
use serde::{Deserialize, Serialize};

const CAPACITY: usize = 4;
const TICKS_PER_SECOND: u32 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Traits {
    /// Relative access to scarce environmental resources.
    pub uptake: f32,
    /// Maintenance cost per tick independent of audio amplitude.
    pub upkeep: f32,
    /// Benefit from energy received from other sounding organisms.
    pub symbiosis: f32,
    /// Sensitivity to resource competition.
    pub competition: f32,
}

impl Default for Traits {
    fn default() -> Self {
        Self {
            uptake: 0.55,
            upkeep: 0.35,
            symbiosis: 0.65,
            competition: 0.40,
        }
    }
}

impl Traits {
    pub fn valid(self) -> bool {
        [self.uptake, self.upkeep, self.symbiosis, self.competition]
            .into_iter()
            .all(|x| (0.0..=1.0).contains(&x))
    }

    /// Independently assort behavioural loci from both parents. A seeded point
    /// mutation changes a single locus by a bounded step.
    pub fn breed(self, donor: Self, seed: u64) -> Self {
        let mut genes = [self.uptake, self.upkeep, self.symbiosis, self.competition];
        let other = [
            donor.uptake,
            donor.upkeep,
            donor.symbiosis,
            donor.competition,
        ];
        let mut bits = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        bits ^= bits >> 31;
        for (i, gene) in genes.iter_mut().enumerate() {
            if bits & (1 << i) != 0 {
                *gene = other[i];
            }
        }
        let locus = ((bits >> 4) & 3) as usize;
        let delta = (((bits >> 6) & 1023) as f32 / 1023.0 - 0.5) * 0.24;
        genes[locus] = (genes[locus] + delta).clamp(0.0, 1.0);
        Self {
            uptake: genes[0],
            upkeep: genes[1],
            symbiosis: genes[2],
            competition: genes[3],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct OrganismState {
    pub energy: f32,
    pub age_ticks: u64,
    pub receptive: bool,
}

impl Default for OrganismState {
    fn default() -> Self {
        Self {
            energy: 0.5,
            age_ticks: 0,
            receptive: true,
        }
    }
}

/// Finite pool for a prepared ecosystem. The renderer can read this state
/// on its owning thread without a lock; serialisation belongs off the audio thread.
pub struct Ecology {
    population: usize,
    rate: u32,
    phase: u32,
    frames: u32,
    activity_sum: [f32; CAPACITY],
    traits: [Traits; CAPACITY],
    states: [OrganismState; CAPACITY],
    sensitivity: [f32; CAPACITY],
}

impl Ecology {
    pub fn new(population: usize, rate: u32) -> Self {
        Self {
            population: population.min(CAPACITY),
            rate: rate.max(TICKS_PER_SECOND),
            traits: [Traits::default(); CAPACITY],
            states: [OrganismState::default(); CAPACITY],
            phase: 0,
            frames: 0,
            activity_sum: [0.0; CAPACITY],
            sensitivity: [1.0; CAPACITY],
        }
    }

    pub fn with_traits(traits: &[Traits], rate: u32) -> Self {
        let mut ecology = Self::new(traits.len(), rate);
        for (slot, gene) in ecology.traits.iter_mut().zip(traits) {
            if gene.valid() {
                *slot = *gene;
            }
        }
        ecology
    }

    pub fn reset(&mut self) {
        self.phase = 0;
        self.frames = 0;
        self.activity_sum.fill(0.0);
        self.states.fill(OrganismState::default());
        self.sensitivity.fill(1.0);
    }

    pub fn organisms(&self) -> &[OrganismState] {
        &self.states[..self.population]
    }

    pub fn tick(&mut self, outputs: [f32; CAPACITY]) -> [f32; CAPACITY] {
        for (sum, value) in self.activity_sum[..self.population].iter_mut().zip(outputs) {
            if value.is_finite() {
                *sum += value.abs().min(1.0);
            }
        }
        self.phase += TICKS_PER_SECOND;
        self.frames += 1;
        if self.phase < self.rate {
            return self.sensitivity;
        }
        self.phase -= self.rate;
        let levels = self
            .activity_sum
            .map(|s| (s * 8.0 / self.frames as f32).min(1.0));
        let total = levels.iter().sum::<f32>();
        let demand = self.traits[..self.population]
            .iter()
            .zip(levels)
            .map(|(t, l)| (0.1 + l) * (0.5 + t.uptake))
            .sum::<f32>();
        for (i, state) in self.states[..self.population].iter_mut().enumerate() {
            let traits = self.traits[i];
            let neighbours =
                (total - levels[i]) / (self.population.saturating_sub(1).max(1) as f32);
            let share = (0.1 + levels[i]) * (0.5 + traits.uptake) / demand.max(0.001);
            let growth = levels[i] * traits.uptake * share + neighbours * traits.symbiosis * 0.5
                - traits.upkeep * 0.27
                - neighbours * traits.competition * (1.0 - share) * 0.3;
            state.energy = (state.energy + growth * 0.05).clamp(0.0, 1.0);
            state.age_ticks = state.age_ticks.saturating_add(1);
            if state.energy < 0.12 {
                state.receptive = false;
            }
            if state.energy > 0.32 {
                state.receptive = true;
            }
            let desired = if state.receptive {
                0.65 + 0.7 * state.energy
            } else {
                0.25
            };
            self.sensitivity[i] += (desired - self.sensitivity[i]) * 0.25;
        }
        self.frames = 0;
        self.activity_sum.fill(0.0);
        self.sensitivity
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traits_respond_to_resources_on_the_sample_clock_and_replay() {
        let rate = 11025;
        let mut model = Ecology::new(2, rate);
        let render = |model: &mut Ecology| {
            for _ in 0..rate * 8 {
                model.tick([0.0; CAPACITY]);
            }
            assert!(model.organisms().iter().all(|s| !s.receptive));
            for _ in 0..rate * 4 {
                model.tick([0.35, 0.01, 0.0, 0.0]);
            }
            model.organisms().to_vec()
        };
        let states = render(&mut model);
        assert_eq!(states[0].age_ticks, 240);
        assert!(states[0].receptive && states[0].energy > states[1].energy);
        model.reset();
        assert_eq!(states, render(&mut model));
    }

    #[test]
    fn crossed_traits_are_reproducible_valid_and_affect_resources() {
        let a = Traits::default();
        let b = Traits {
            uptake: 1.0,
            upkeep: 0.0,
            symbiosis: 0.0,
            competition: 0.0,
        };
        let child = a.breed(b, 517);
        assert!(child.valid() && child != a && child != b);
        assert_eq!(child, a.breed(b, 517));
        let mut model = Ecology::with_traits(&[a, child], 8000);
        for _ in 0..8000 {
            model.tick([0.08; CAPACITY]);
        }
        assert_ne!(model.organisms()[0].energy, model.organisms()[1].energy);
    }
}
