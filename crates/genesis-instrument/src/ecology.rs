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

/// The legacy metric rewards amplitude. RisingCrossings counts positive-going
/// zero crossings per second before monitor level, pan, and effects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    #[default]
    MeanAmplitude,
    RisingCrossings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sensor {
    Activity,
    Neighbours,
    Energy,
    ResourceShare,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Response {
    Metabolism,
    ReceiveDepth,
}

/// A bounded linear response to one normalized sensor above/below a threshold.
/// This interpreter has no loops, user code, recurrent instructions or allocation.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub sensor: Sensor,
    pub response: Response,
    pub threshold: f32,
    pub weight: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleGenome {
    pub version: u8,
    pub activity: Activity,
    pub rules: Vec<Rule>,
}

impl Default for RuleGenome {
    fn default() -> Self {
        Self {
            version: 1,
            activity: Activity::MeanAmplitude,
            rules: vec![],
        }
    }
}

impl RuleGenome {
    const MAX_RULES: usize = 4;

    pub fn valid(&self) -> bool {
        self.version == 1
            && self.rules.len() <= Self::MAX_RULES
            && self.rules.iter().all(|rule| {
                (0.0..=1.0).contains(&rule.threshold) && (-1.0..=1.0).contains(&rule.weight)
            })
    }

    /// Exchange whole sensor/response instructions, then choose an insertion,
    /// deletion or replacement. Neither parent is modified.
    pub fn offspring(&self, donor: &Self, seed: u64) -> Option<Self> {
        use genesis_core::evolution::Sequence;
        if !self.valid() || !donor.valid() {
            return None;
        }
        let mut rng = Sequence(seed);
        let mut child = self.clone();
        if !donor.rules.is_empty() && rng.index(2) == 0 {
            let inherited = donor.rules[rng.index(donor.rules.len())];
            if child.rules.len() == Self::MAX_RULES {
                let at = rng.index(child.rules.len());
                child.rules[at] = inherited;
            } else {
                child.rules.push(inherited);
            }
        }
        let unit = |rng: &mut Sequence| rng.index(1025) as f32 / 1024.0;
        let rule = Rule {
            sensor: [
                Sensor::Activity,
                Sensor::Neighbours,
                Sensor::Energy,
                Sensor::ResourceShare,
            ][rng.index(4)],
            response: [Response::Metabolism, Response::ReceiveDepth][rng.index(2)],
            threshold: unit(&mut rng),
            weight: 2.0 * unit(&mut rng) - 1.0,
        };
        if child.rules.is_empty() || (child.rules.len() < Self::MAX_RULES && rng.index(3) == 0) {
            child.rules.push(rule);
        } else {
            let at = rng.index(child.rules.len());
            if child.rules.len() > 1 && rng.index(3) == 0 {
                child.rules.remove(at);
            } else {
                child.rules[at] = rule;
            }
        }
        if rng.index(2) == 0 {
            child.activity = donor.activity;
        }
        Some(child)
    }

    fn response(&self, activity: f32, neighbours: f32, energy: f32, share: f32) -> (f32, f32) {
        let mut metabolism = 0.0;
        let mut depth = 0.0;
        for rule in &self.rules {
            let signal = match rule.sensor {
                Sensor::Activity => activity,
                Sensor::Neighbours => neighbours,
                Sensor::Energy => energy,
                Sensor::ResourceShare => share,
            };
            let delta = rule.weight * (signal - rule.threshold);
            match rule.response {
                Response::Metabolism => metabolism += delta,
                Response::ReceiveDepth => depth += delta,
            }
        }
        (metabolism.clamp(-1.0, 1.0), depth.clamp(-1.0, 1.0))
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
    rules: [RuleGenome; CAPACITY],
    has_rules: bool,
    previous_positive: [bool; CAPACITY],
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
            rules: std::array::from_fn(|_| RuleGenome::default()),
            has_rules: false,
            previous_positive: [false; CAPACITY],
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

    pub fn prepare(traits: &[Traits], genes: &[RuleGenome], rate: u32) -> Option<Self> {
        if !genes.is_empty() && genes.len() != traits.len()
            || traits.len() > CAPACITY
            || genes.iter().any(|gene| !gene.valid())
            || traits.iter().any(|gene| !gene.valid())
        {
            return None;
        }
        let mut result = Self::with_traits(traits, rate);
        result.has_rules = !genes.is_empty();
        for (slot, gene) in result.rules.iter_mut().zip(genes) {
            slot.clone_from(gene);
        }
        Some(result)
    }

    pub fn reset(&mut self) {
        self.phase = 0;
        self.frames = 0;
        self.activity_sum.fill(0.0);
        self.states.fill(OrganismState::default());
        self.sensitivity.fill(1.0);
        self.previous_positive.fill(false);
    }

    pub(super) fn inherit_clock(&mut self, previous: &Self, survives: &[bool; CAPACITY]) {
        self.frames = previous.frames;
        self.phase = previous.phase;
        for (i, &keep) in survives.iter().take(self.population).enumerate() {
            if keep {
                self.states[i] = previous.states[i];
                self.sensitivity[i] = previous.sensitivity[i];
                self.activity_sum[i] = previous.activity_sum[i];
                self.previous_positive[i] = previous.previous_positive[i];
            }
        }
    }

    pub fn organisms(&self) -> &[OrganismState] {
        &self.states[..self.population]
    }

    pub fn tick(&mut self, outputs: [f32; CAPACITY]) -> [f32; CAPACITY] {
        for (i, sum) in self.activity_sum[..self.population].iter_mut().enumerate() {
            let value = outputs[i];
            if value.is_finite() {
                if self.has_rules && self.rules[i].activity == Activity::RisingCrossings {
                    let positive = value > 0.0;
                    *sum += f32::from(u8::from(positive && !self.previous_positive[i]));
                    self.previous_positive[i] = positive;
                } else {
                    *sum += value.abs().min(1.0);
                }
            }
        }
        self.phase += TICKS_PER_SECOND;
        self.frames += 1;
        if self.phase < self.rate {
            return self.sensitivity;
        }
        self.phase -= self.rate;
        let mut levels = self
            .activity_sum
            .map(|s| (s * 8.0 / self.frames as f32).min(1.0));
        if self.has_rules {
            for (i, level) in levels[..self.population].iter_mut().enumerate() {
                if self.rules[i].activity == Activity::RisingCrossings {
                    *level = (self.activity_sum[i] * self.rate as f32
                        / (1000.0 * self.frames as f32))
                        .min(1.0);
                }
            }
        }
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
            let (metabolism, depth) = if self.has_rules {
                self.rules[i].response(levels[i], neighbours, state.energy, share)
            } else {
                (0.0, 0.0)
            };
            state.energy = (state.energy + (growth + metabolism) * 0.05).clamp(0.0, 1.0);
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
            let desired = (desired + depth).clamp(0.0, 2.0);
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

#[cfg(test)]
mod rule_tests {
    use super::*;

    #[test]
    fn activity_metric_has_measured_gain_invariance() {
        let measure = |activity, gain: f32| {
            let rule = RuleGenome {
                activity,
                ..Default::default()
            };
            let mut model =
                Ecology::prepare(&[Traits::default(); 2], &[rule.clone(), rule], 11025).unwrap();
            for i in 0..22050 {
                let x = if (i / 10) % 2 == 0 { gain } else { -gain };
                model.tick([x, 0., 0., 0.]);
            }
            let state = model.organisms()[0];
            assert_eq!(state.age_ticks, 40);
            state.energy
        };
        let quiet = measure(Activity::MeanAmplitude, 0.01);
        let loud = measure(Activity::MeanAmplitude, 0.4);
        let a = measure(Activity::RisingCrossings, 0.01);
        let b = measure(Activity::RisingCrossings, 0.4);
        assert!(loud > quiet);
        assert_eq!(a, b);
        println!("gain 0.01 vs 0.4, mean-amplitude energy {quiet:.6}/{loud:.6}, rising-crossing energy {a:.6}/{b:.6}");
    }

    #[test]
    fn versioned_rules_reject_unbounded_input_and_breed_reproducibly() {
        let r = Rule {
            sensor: Sensor::Neighbours,
            response: Response::ReceiveDepth,
            threshold: 0.25,
            weight: 1.0,
        };
        let a = RuleGenome {
            version: 1,
            activity: Activity::RisingCrossings,
            rules: vec![r],
        };
        let mut bad = a.clone();
        bad.rules[0].weight = f32::INFINITY;
        assert!(Ecology::prepare(&[Traits::default()], &[bad.clone()], 48000).is_none());
        bad = a.clone();
        bad.rules = vec![r; 5];
        assert!(!bad.valid());
        bad = a.clone();
        bad.version = 2;
        assert!(!bad.valid());
        for seed in 0..1024 {
            let child = a.offspring(&RuleGenome::default(), seed).unwrap();
            assert!(child.valid());
            assert_eq!(child, a.offspring(&RuleGenome::default(), seed).unwrap());
        }
        let mut base = Ecology::prepare(&[Traits::default(); 2], &[], 8000).unwrap();
        let mut modified =
            Ecology::prepare(&[Traits::default(); 2], &[a.clone(), a], 8000).unwrap();
        let mut comparison = (0., 0.);
        for i in 0..8000 {
            let x = if i % 10 < 5 { 0.1 } else { -0.1 };
            comparison = (
                base.tick([x, x, 0., 0.])[0],
                modified.tick([x, x, 0., 0.])[0],
            );
        }
        assert!((comparison.0 - comparison.1).abs() > 0.01);
    }
}
