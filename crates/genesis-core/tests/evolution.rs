use genesis_core::{
    evolution::{
        bin, crossover, evaluate, propose, Archive, Candidate, EvolutionError, History,
        PreferenceMemory, Protection, ACTIONS,
    },
    ir::{compile, Genome},
};
use std::collections::BTreeMap;

fn parents() -> (Genome, Genome) {
    (
        serde_json::from_str(include_str!("../../../fixtures/genomes/fm.json")).unwrap(),
        serde_json::from_str(include_str!("../../../fixtures/genomes/ring.json")).unwrap(),
    )
}

#[test]
fn arbitrary_identifiers_and_whole_donor_dependency_cones() {
    let (mut a, mut b) = parents();
    a.id = "artist-edited-A".into();
    b.id = "B".into();
    // The donor's IDs are purposely unrelated to the host fixture IDs.
    for n in &mut b.graph.nodes {
        n.id += 400;
    }
    for e in &mut b.graph.edges {
        e.from += 400;
        e.to += 400;
    }
    b.graph.stereo = b.graph.stereo.map(|n| n + 400);
    let pristine = (a.clone(), b.clone());
    let c = crossover(&a, &b, 2, 405, 91, &Protection::default()).unwrap();
    assert!(compile(&c.genome).is_ok());
    assert!(c.donor.is_some());
    assert_eq!((a.clone(), b.clone()), pristine);
    assert_ne!(
        c.audition().unwrap().centroid_hz,
        evaluate(&a).unwrap().centroid_hz
    );
    assert_eq!(
        c,
        crossover(&a, &b, 2, 405, 91, &Protection::default()).unwrap()
    );
    assert_eq!(
        crossover(&a, &b, 1, 405, 91, &Protection::default()),
        Err(EvolutionError::IncompatiblePorts)
    );
}

#[test]
fn lock_prevents_changes_to_upstream_and_bypass_connections() {
    let (a, b) = parents();
    let edge = a
        .graph
        .edges
        .iter()
        .find(|e| e.from == 2 && e.to == 3)
        .copied()
        .unwrap();
    for lock in [
        Protection {
            nodes: vec![3],
            edges: vec![],
        },
        Protection {
            nodes: vec![],
            edges: vec![edge],
        },
    ] {
        assert_eq!(
            crossover(&a, &b, 2, 5, 1, &lock),
            Err(EvolutionError::Locked)
        );
        assert_eq!(
            crossover(&a, &b, 3, 5, 1, &lock),
            Err(EvolutionError::Locked)
        );
    }
}

#[test]
fn generated_graphs_are_typed_repeatable_and_non_destructive() {
    let (a, b) = parents();
    let original = a.clone();
    let mut accepted = [0; 5];
    let mut rejects = BTreeMap::new();
    for seed in 0..1200 {
        let i = seed as usize % 5;
        let first = propose(&a, &b, ACTIONS[i], seed, &Protection::default());
        let repeat = propose(&a, &b, ACTIONS[i], seed, &Protection::default());
        assert_eq!(first, repeat);
        match first {
            Ok(candidate) => {
                compile(&candidate.genome).unwrap();
                accepted[i] += 1;
            }
            Err(reason) => *rejects.entry(format!("{reason:?}")).or_insert(0) += 1,
        }
    }
    println!("structural property trials=1200 accepted={accepted:?} rejected={rejects:?}");
    assert!(accepted.iter().all(|&n| n > 0));
    assert_eq!(a, original);
}

#[test]
fn adopted_candidate_restores_with_undo_and_branches() {
    let (a, b) = parents();
    let child = crossover(&a, &b, 2, 5, 77, &Protection::default()).unwrap();
    let mut history = History::new(a.clone()).unwrap();
    assert_eq!(history.adopt(child.clone()).unwrap(), 1);
    assert_eq!(
        history.adopt(child.clone()),
        Err(EvolutionError::InvalidRecord)
    );
    assert!(history.undo());
    assert_eq!(history.active(), &a);
    let sibling = crossover(&a, &b, 2, 4, 78, &Protection::default()).unwrap();
    assert_eq!(history.adopt(sibling.clone()).unwrap(), 2);
    let mut decoded = History::load(&serde_json::to_vec(&history).unwrap()).unwrap();
    assert_eq!(decoded.active(), &sibling.genome);
    assert!(decoded.checkout(1));
    assert_eq!(decoded.active(), &child.genome);
    assert!(decoded.undo());
    assert_eq!(decoded.active(), &a);
    assert!(History::load(br#"{"cursor":500}"#).is_err());
}

#[test]
fn map_elites_recall_and_explicit_preferences_are_independent() {
    let (a, b) = parents();
    let child: Candidate = crossover(&a, &b, 2, 5, 77, &Protection::default()).unwrap();
    let mut archive = Archive::default();
    let (f, improved) = archive.offer(child.clone()).unwrap();
    assert!(improved);
    assert!(!archive.offer(child.clone()).unwrap().1);
    let before = serde_json::to_vec(&archive).unwrap();
    let mut personal = PreferenceMemory::default();
    let initial = personal.score(f);
    personal.rate(f, true);
    assert!(personal.score(f) > initial);
    assert_eq!(serde_json::to_vec(&archive).unwrap(), before);
    let decoded = Archive::load(&before).unwrap();
    assert_eq!(decoded.bins[&bin(f)].candidate, child);
}

#[test]
fn acoustic_gates_and_rollback_leave_active_genome_intact() {
    use genesis_core::evolution::Policy;
    use genesis_core::ir::Operator;
    let (a, _) = parents();
    let mut h = History::new(a.clone()).unwrap();
    let mut silent = a.clone();
    for node in &mut silent.graph.nodes {
        if let Operator::Adsr {
            ref mut sustain,
            ref mut attack,
            ref mut decay,
            ..
        } = node.operator
        {
            *attack = 0.;
            *decay = 0.;
            *sustain = 0.;
        }
    }
    assert_eq!(
        h.edit(silent, &Protection::default()),
        Err(EvolutionError::Silent)
    );
    assert_eq!(h.active(), &a);
    let mut policy = Policy::default();
    let before = serde_json::to_vec(&policy).unwrap();
    for _ in 0..32 {
        policy.observe(1, 1.);
    }
    let learned = serde_json::to_vec(&policy).unwrap();
    assert_ne!(before, learned);
    assert_eq!(
        serde_json::to_vec(&Policy::restore(&before).unwrap()).unwrap(),
        before
    );
    assert_eq!(h.active(), &a);
}
