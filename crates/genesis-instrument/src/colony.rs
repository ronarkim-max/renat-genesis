//! Offline population turnover. The caller explicitly requests a generation.
//! Rendering, structural validation, and history growth never run in process().
use crate::{
    bank::{GraftSite, Patch, Routing},
    ecology::{RuleGenome, Traits},
    Instrument,
};
use genesis_core::{
    dsp::Midi,
    evolution::{propose, Candidate, Edit, Protection, Sequence, ACTIONS},
    ir::{Genome, Port},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub mod schedule;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Birth {
    pub generation: u32,
    pub species: String,
    pub parents: [String; 2],
    pub retired: Option<String>,
    pub seed: u64,
    pub edit: Edit,
    pub inherited_traits: Traits,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inherited_rules: Option<RuleGenome>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Constraints {
    /// A protected organism retains its genome, behaviour and original routes.
    pub protected: Vec<usize>,
    /// Per-parent structural protection during reproduction.
    pub nodes: BTreeMap<usize, Protection>,
}

const RATE: u32 = 24000;

fn observe(patch: &Patch) -> Result<(Vec<f32>, f32), String> {
    let mut engine = Instrument::from_patch(RATE, patch.clone()).ok_or("invalid population")?;
    // Shared, seeded-independent score measures the coupled ecosystem over 24 ticks.
    let mut sum = 0.0_f64;
    let mut peak = 0.0_f32;
    for i in 0..28800 {
        if let Some((note, velocity)) = match i {
            0 => Some((48, 105)),
            4700 => Some((55, 83)),
            9800 => Some((63, 96)),
            14400 => Some((48, 0)),
            18000 => Some((55, 0)),
            21200 => Some((63, 0)),
            _ => None,
        } {
            engine.midi(Midi::NoteOn { note, velocity });
        }
        let frame = engine.frame();
        for sample in frame {
            if !sample.is_finite() {
                return Err("nonfinite frame".into());
            }
            peak = peak.max(sample.abs());
            sum += f64::from(sample).powi(2);
        }
    }
    let rms = (sum / 57600.).sqrt() as f32;
    if peak >= 0.99 || rms < 0.0001 {
        return Err("ecosystem failed peak or silence gate".into());
    }
    Ok((
        engine.organism_states().iter().map(|s| s.energy).collect(),
        rms,
    ))
}

fn audio_site(genome: &Genome, preferred: u32) -> Option<u32> {
    let graph = &genome.graph;
    let mut stack = graph.stereo.to_vec();
    let mut seen = std::collections::BTreeSet::new();
    while let Some(id) = stack.pop() {
        if seen.insert(id) {
            stack.extend(graph.edges.iter().filter(|e| e.to == id).map(|e| e.from));
        }
    }
    let mut eligible = graph
        .nodes
        .iter()
        .filter(|n| seen.contains(&n.id) && n.operator.output() == Port::Audio);
    eligible
        .clone()
        .find(|n| n.id == preferred)
        .or_else(|| eligible.find(|n| n.operator.inputs().contains(&Port::Hertz)))
        .map(|n| n.id)
}

fn make_child(
    patch: &Patch,
    candidate: Candidate,
    parents: [usize; 2],
    retire: Option<usize>,
    constraints: &Constraints,
    seed: u64,
) -> Result<Patch, String> {
    let [a, b] = parents;
    let samples = patch.prepare_samples().map_err(|e| e.to_string())?;
    genesis_core::evolution::evaluate_with_samples(&candidate.genome, &samples)
        .map_err(|e| format!("{e:?}"))?;
    if candidate.genome.graph == patch.organisms[a].genome.graph {
        return Err("identical graph".into());
    }
    let mut next = patch.clone();
    if next.behavior.is_empty() {
        next.behavior
            .resize(next.organisms.len(), Traits::default());
    }
    let traits = next.behavior[a].breed(next.behavior[b], seed);
    let rules = if next.rules.is_empty() {
        None
    } else {
        Some(
            next.rules[a]
                .offspring(&next.rules[b], seed)
                .ok_or("invalid parental behavior rules")?,
        )
    };
    let mut organism = next.organisms[a].clone();
    let root = audio_site(&candidate.genome, patch.recipient.node).ok_or("no child audio root")?;
    let donor_root =
        audio_site(&patch.organisms[b].genome, patch.donor.node).ok_or("no donor audio root")?;
    let child_slot = retire.unwrap_or(next.organisms.len());
    next.lineage.push(Birth {
        generation: next.lineage.len() as u32 + 1,
        species: candidate.genome.id.clone(),
        parents: [
            patch.organisms[a].genome.id.clone(),
            patch.organisms[b].genome.id.clone(),
        ],
        retired: retire.map(|i| patch.organisms[i].genome.id.clone()),
        seed,
        edit: candidate.edit,
        inherited_traits: traits,
        inherited_rules: rules.clone(),
    });
    organism.genome = candidate.genome;
    // Competition chooses the departing slot. Mark the new organism by a
    // distinct route from its mate, inherited in sign and varied in strength.
    if let Some(slot) = retire {
        next.organisms[slot] = organism;
        next.behavior[slot] = traits;
        if let Some(rules) = rules {
            next.rules[slot] = rules;
        }
    } else {
        next.organisms.push(organism);
        next.behavior.push(traits);
        if let Some(rules) = rules {
            next.rules.push(rules);
        }
    }
    let weight = patch
        .routes
        .iter()
        .find(|r| r.from == b && r.to == a)
        .map_or(0.5, |r| r.weight);
    let relation = Routing {
        from: b,
        to: child_slot,
        weight: (weight * (0.7 + 0.6 * traits.symbiosis)).clamp(-1.0, 1.0),
    };
    if !constraints.protected.contains(&b) {
        if let Some(old) = next
            .routes
            .iter_mut()
            .find(|r| r.from == b && r.to == child_slot)
        {
            *old = relation;
        } else if next.routes.len() < 16 {
            next.routes.push(relation);
        }
    }
    if retire.is_none() && !constraints.protected.contains(&a) && next.routes.len() < 16 {
        next.routes.push(Routing {
            from: child_slot,
            to: a,
            weight: 0.2 + 0.5 * traits.symbiosis,
        });
    }
    next.recipient = GraftSite {
        organism: child_slot,
        node: root,
    };
    next.donor = GraftSite {
        organism: b,
        node: donor_root,
    };
    // Preserve the audio seed of surviving organisms across generations.
    observe(&next)?;
    Ok(next)
}

#[derive(Serialize)]
pub struct Generation {
    pub parent_energy: Vec<f32>,
    pub parent_rms: f32,
    pub rejected: BTreeMap<String, usize>,
    pub patch: Patch,
}

/// Fixed budget and absolute sample timeline make the result repeatable.
/// Capacity turnover excludes the two parents, protected slots and any slot
/// connected to a protected organism. When no legal proposal exists, fail closed.
pub fn reproduce(
    patch: &Patch,
    seed: u64,
    constraints: &Constraints,
) -> Result<Generation, String> {
    reproduce_bounded(patch, seed, constraints, 48, &|| Ok(()))
}

fn reproduce_bounded(
    patch: &Patch,
    seed: u64,
    constraints: &Constraints,
    proposals: usize,
    checkpoint: &impl Fn() -> Result<(), String>,
) -> Result<Generation, String> {
    checkpoint()?;
    if patch.lineage.len() >= 64 {
        return Err("lineage limit reached".into());
    }
    let n = patch.organisms.len();
    if constraints
        .protected
        .iter()
        .chain(constraints.nodes.keys())
        .any(|&i| i >= n)
    {
        return Err("protection references an unknown organism".into());
    }
    let (energy, rms) = observe(patch)?;
    let mut eligible: Vec<usize> = (0..n)
        .filter(|i| !constraints.protected.contains(i))
        .collect();
    eligible.sort_by(|&a, &b| energy[b].total_cmp(&energy[a]));
    if eligible.len() < 2 {
        return Err("two unprotected parents required".into());
    }
    let a = eligible[0];
    let mut rng = Sequence(seed);
    // Choose among the other viable mates; resource energy ranks competitors.
    let b = eligible[1 + rng.index(eligible.len() - 1)];
    let protected_link = |slot, from, to| {
        (from == slot && constraints.protected.contains(&to))
            || (to == slot && constraints.protected.contains(&from))
    };
    let retire = if n == 4 {
        let slot = eligible.iter().rev().copied().find(|&i| {
            i != a
                && i != b
                && !constraints.nodes.contains_key(&i)
                && !patch.routes.iter().any(|r| protected_link(i, r.from, r.to))
                && !patch
                    .feature_routes
                    .iter()
                    .any(|r| protected_link(i, r.from, r.to))
        });
        Some(slot.ok_or("no eligible retirement slot")?)
    } else {
        None
    };
    let mut locks = constraints.nodes.get(&a).cloned().unwrap_or_default();
    locks.nodes.push(patch.organisms[a].amp_node);
    let mut rejected = BTreeMap::new();
    let source = &patch.organisms[a].genome;
    let donor = &patch.organisms[b].genome;
    for _ in 0..proposals {
        checkpoint()?;
        let action = ACTIONS[rng.index(ACTIONS.len())];
        let edit_seed = rng.draw();
        let outcome = propose(source, donor, action, edit_seed, &locks)
            .map_err(|e| format!("{e:?}"))
            .and_then(|c| make_child(patch, c, [a, b], retire, constraints, edit_seed));
        match outcome {
            Ok(child) => {
                checkpoint()?;
                return Ok(Generation {
                    parent_energy: energy,
                    parent_rms: rms,
                    rejected,
                    patch: child,
                });
            }
            Err(reason) => *rejected.entry(reason).or_default() += 1,
        }
    }
    Err(format!(
        "no accepted child within {proposals} proposals: {rejected:?}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::factory_patch;
    #[test]
    fn real_population_birth_retirement_and_replay_preserve_ancestors() {
        let initial = factory_patch(1).unwrap();
        let generation = reproduce(&initial, 42, &Constraints::default()).unwrap();
        let again = reproduce(&initial, 42, &Constraints::default()).unwrap();
        assert_eq!(
            serde_json::to_value(&generation.patch).unwrap(),
            serde_json::to_value(again.patch).unwrap()
        );
        assert_eq!(
            generation.patch.organisms.len(),
            (initial.organisms.len() + 1).min(4)
        );
        assert!(initial.lineage.is_empty());
        let second = reproduce(&generation.patch, 130, &Constraints::default()).unwrap();
        let third = reproduce(&second.patch, 1137, &Constraints::default()).unwrap();
        assert!(third.patch.lineage.last().unwrap().retired.is_some());
        assert_eq!(third.patch.organisms.len(), 4);
        let immutable = Constraints {
            protected: (0..initial.organisms.len()).collect(),
            ..Default::default()
        };
        assert!(reproduce(&initial, 42, &immutable).is_err());
    }
}
