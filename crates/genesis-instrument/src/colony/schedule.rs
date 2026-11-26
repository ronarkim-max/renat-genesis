//! Offline bounded evolution. Candidate completion time is never used to
//! choose an audible event position. Bounces play back accepted snapshots.
use super::{reproduce_bounded, Constraints, Generation};
use crate::{bank::Patch, Instrument};
use genesis_core::{dsp::Event, evolution::Sequence};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    Frozen,
    #[default]
    Manual,
    Assisted,
    Autonomous,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    pub sample_rate: u32,
    pub interval_frames: u32,
    pub generations: u8,
    pub proposals_per_generation: u8,
    /// Per offline run. Timed out work is never committed. Replay does no search.
    pub wall_limit_ms: u32,
}

impl Budget {
    fn valid(&self) -> bool {
        (8000..=192000).contains(&self.sample_rate)
            && (1..=self.sample_rate * 60).contains(&self.interval_frames)
            && (1..=8).contains(&self.generations)
            && (1..=48).contains(&self.proposals_per_generation)
            && (1..=120000).contains(&self.wall_limit_ms)
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Adoption {
    pub sample: u64,
    pub search_seed: u64,
    pub parent_energy: Vec<f32>,
    pub parent_rms: f32,
    pub rejected: BTreeMap<String, usize>,
    pub patch: Patch,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Log {
    version: u16,
    budget: Budget,
    seed: u64,
    policy: Policy,
    constraints: Constraints,
    original: Patch,
    cursor: usize,
    next_trial: u64,
    events: Vec<Adoption>,
}

fn same<T: Serialize>(a: T, b: T) -> Result<bool, String> {
    Ok(serde_json::to_vec(&a).map_err(|e| e.to_string())?
        == serde_json::to_vec(&b).map_err(|e| e.to_string())?)
}

fn validate_protection(
    before: &Patch,
    after: &Patch,
    constraints: &Constraints,
) -> Result<(), String> {
    for &i in constraints.protected.iter().chain(constraints.nodes.keys()) {
        let original = before.organisms.get(i).ok_or("invalid protected slot")?;
        let current = after.organisms.get(i).ok_or("protected organism removed")?;
        if !same(original, current)? {
            return Err("protected organism changed".into());
        }
    }
    let protected_link =
        |from, to| constraints.protected.contains(&from) || constraints.protected.contains(&to);
    let routes = |p: &Patch| {
        p.routes
            .iter()
            .copied()
            .filter(|r| protected_link(r.from, r.to))
            .collect::<Vec<_>>()
    };
    let features = |p: &Patch| {
        p.feature_routes
            .iter()
            .copied()
            .filter(|r| protected_link(r.from, r.to))
            .collect::<Vec<_>>()
    };
    if !same(routes(before), routes(after))? || !same(features(before), features(after))? {
        return Err("protected relationship changed".into());
    }
    for &i in &constraints.protected {
        let traits = |p: &Patch| p.behavior.get(i).copied().unwrap_or_default();
        let rules = |p: &Patch| p.rules.get(i).cloned().unwrap_or_default();
        if traits(before) != traits(after) || rules(before) != rules(after) {
            return Err("protected behavior changed".into());
        }
    }
    Ok(())
}

pub struct Session {
    log: Log,
    pending: Option<Adoption>,
}

impl Session {
    pub fn new(
        original: Patch,
        policy: Policy,
        budget: Budget,
        seed: u64,
        constraints: Constraints,
    ) -> Result<Self, String> {
        if !budget.valid() {
            return Err("invalid session budget".into());
        }
        validate_protection(&original, &original, &constraints)?;
        Instrument::from_patch(budget.sample_rate, original.clone())
            .ok_or("invalid original patch")?;
        Ok(Self {
            log: Log {
                version: 1,
                original,
                cursor: 0,
                next_trial: 0,
                budget,
                policy,
                seed,
                constraints,
                events: vec![],
            },
            pending: None,
        })
    }

    pub fn events(&self) -> &[Adoption] {
        &self.log.events[..self.log.cursor]
    }
    pub fn original(&self) -> &Patch {
        &self.log.original
    }
    pub fn active(&self) -> &Patch {
        self.events()
            .last()
            .map_or(self.original(), |event| &event.patch)
    }
    pub fn pending(&self) -> Option<&Adoption> {
        self.pending.as_ref()
    }
    pub fn set_policy(&mut self, policy: Policy) {
        self.log.policy = policy;
        self.pending = None;
    }
    pub fn rollback(&mut self) -> bool {
        self.pending = None;
        if self.log.cursor == 0 {
            return false;
        }
        self.log.cursor -= 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        if self.log.cursor == self.log.events.len() {
            return false;
        }
        self.pending = None;
        self.log.cursor += 1;
        true
    }

    /// Create a writable branch while keeping this session's later lineage.
    pub fn branch(&self) -> Self {
        let mut log = self.log.clone();
        log.events.truncate(log.cursor);
        Self { log, pending: None }
    }

    pub fn reject(&mut self) -> bool {
        self.pending.take().is_some()
    }

    fn due(&self) -> u64 {
        self.events().last().map_or(0, |e| e.sample) + u64::from(self.log.budget.interval_frames)
    }

    /// Accept the prepared candidate on a user-selected absolute sample.
    pub fn accept(&mut self, sample: u64) -> Result<(), String> {
        let candidate = self.pending.as_ref().ok_or("no pending proposal")?;
        if sample < candidate.sample
            || sample > u64::MAX - u64::from(self.log.budget.interval_frames)
        {
            return Err("invalid adoption sample".into());
        }
        let mut candidate = self.pending.take().expect("validated pending proposal");
        candidate.sample = sample;
        self.log.events.push(candidate);
        self.log.cursor += 1;
        Ok(())
    }

    /// Execute due generations subject to the work/time cap. Manual mode needs
    /// an explicit request; assisted and manual proposals await accept(). An
    /// atomic cancellation flag is checked between bounded candidate auditions.
    pub fn advance(
        &mut self,
        until: u64,
        manual_request: bool,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        if self.log.policy == Policy::Frozen
            || self.log.policy == Policy::Manual && !manual_request
            || self.pending.is_some()
        {
            return Ok(());
        }
        if self.log.cursor != self.log.events.len() {
            return Err("branch or redo before writing a reverted session".into());
        }
        let start = Instant::now();
        let budget = self.log.budget.clone();
        let checkpoint = || {
            if cancel.load(Ordering::Relaxed) {
                Err("generation cancelled".to_owned())
            } else if start.elapsed() > Duration::from_millis(u64::from(budget.wall_limit_ms)) {
                Err("offline time budget exhausted".to_owned())
            } else {
                Ok(())
            }
        };
        while self.events().len() < usize::from(budget.generations) && self.due() <= until {
            checkpoint()?;
            let sample = self.due();
            let seed = Sequence(self.log.seed.wrapping_add(self.log.next_trial)).draw();
            let Generation {
                patch,
                rejected,
                parent_energy,
                parent_rms,
            } = reproduce_bounded(
                self.active(),
                seed,
                &self.log.constraints,
                usize::from(budget.proposals_per_generation),
                &checkpoint,
            )?;
            self.log.next_trial = self.log.next_trial.wrapping_add(1);
            self.pending = Some(Adoption {
                sample,
                search_seed: seed,
                patch,
                rejected,
                parent_energy,
                parent_rms,
            });
            if self.log.policy != Policy::Autonomous {
                break;
            }
            self.accept(sample)?;
        }
        Ok(())
    }

    /// Saves committed state. An unapproved pending proposal never enters replay.
    pub fn save(&self) -> Result<Vec<u8>, String> {
        let bytes = serde_json::to_vec(&self.log).map_err(|e| e.to_string())?;
        if bytes.len() > 8 * 1024 * 1024 {
            return Err("session exceeds 8 MiB".into());
        }
        Ok(bytes)
    }

    pub fn load(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > 8 * 1024 * 1024 {
            return Err("session exceeds 8 MiB".into());
        }
        let log: Log = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if log.version != 1
            || !log.budget.valid()
            || log.cursor > log.events.len()
            || log.events.len() > usize::from(log.budget.generations)
        {
            return Err("unsupported or oversized evolution session".into());
        }
        validate_protection(&log.original, &log.original, &log.constraints)?;
        let mut last = 0u64;
        let mut previous = &log.original;
        Instrument::from_patch(log.budget.sample_rate, previous.clone())
            .ok_or("invalid original patch")?;
        for event in &log.events {
            if event.sample.saturating_sub(last) < u64::from(log.budget.interval_frames)
                || event.sample > u64::MAX - u64::from(log.budget.interval_frames)
                || event.patch.lineage.len() != previous.lineage.len() + 1
                || event.parent_energy.len() != previous.organisms.len()
                || !event.parent_energy.iter().all(|e| (0.0..=1.0).contains(e))
                || !(0.0..1.0).contains(&event.parent_rms)
            {
                return Err("invalid adoption timeline".into());
            }
            validate_protection(previous, &event.patch, &log.constraints)?;
            Instrument::from_patch(log.budget.sample_rate, event.patch.clone())
                .ok_or("invalid archived patch")?;
            last = event.sample;
            previous = &event.patch;
        }
        Ok(Self { log, pending: None })
    }

    /// Stream an offline bounce without re-running search. New births reattack
    /// held notes; survivors retain independent phases, envelopes and ecology.
    pub fn render(
        &self,
        frames: usize,
        midi: &[Event],
        mut write: impl FnMut([f32; 2]),
    ) -> Result<(), String> {
        if midi.iter().any(|e| e.frame >= frames)
            || midi.windows(2).any(|e| e[0].frame > e[1].frame)
        {
            return Err("invalid MIDI timeline".into());
        }
        let mut population =
            Instrument::from_patch(self.log.budget.sample_rate, self.original().clone())
                .ok_or("invalid patch")?;
        let mut current = self.original();
        let mut adoptions = self.events().iter().peekable();
        let mut notes = midi.iter().peekable();
        for sample in 0..frames {
            if let Some(event) = adoptions.next_if(|e| e.sample == sample as u64) {
                let mut next =
                    Instrument::from_patch(self.log.budget.sample_rate, event.patch.clone())
                        .ok_or("invalid adoption")?;
                let survivors = std::array::from_fn(|i| {
                    current
                        .organisms
                        .get(i)
                        .zip(event.patch.organisms.get(i))
                        .is_some_and(|(a, b)| a.genome == b.genome)
                });
                next.inherit_colony(&mut population, &survivors);
                population = next;
                current = &event.patch;
            }
            while let Some(note) = notes.next_if(|e| e.frame == sample) {
                population.midi(note.midi);
            }
            write(population.frame());
        }
        Ok(())
    }
}
