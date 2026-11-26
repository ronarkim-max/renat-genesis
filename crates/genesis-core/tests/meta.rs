use genesis_core::{
    evolution::{propose, Action, Archive, History, PreferenceMemory, Protection, Sequence},
    ir::Genome,
    meta::{Configuration, ContextPolicy, ContextSelector},
};

fn founders() -> (Genome, Genome) {
    (
        serde_json::from_str(include_str!("../../../fixtures/genomes/ring.json")).unwrap(),
        serde_json::from_str(include_str!("../../../fixtures/genomes/fm.json")).unwrap(),
    )
}

#[test]
fn contextual_credit_changes_decisions_and_tracks_current_archive() {
    let (parent, donor) = founders();
    let locks = Protection::default();
    let options = [
        (
            Action::Insert,
            propose(&parent, &donor, Action::Insert, 16, &locks).unwrap(),
        ),
        (
            Action::Replace,
            propose(&parent, &donor, Action::Replace, 23, &locks).unwrap(),
        ),
    ];
    let config = Configuration {
        neighbors: 4,
        cost_penalty: 0.0,
    };
    let mut trained = ContextPolicy::default();
    let baseline = serde_json::to_vec(&trained).unwrap();
    let archive = Archive::default();
    // Deliberately controlled labels isolate the ranking effect of feedback.
    // The independent benchmark supplies measured labels from the renderer.
    for _ in 0..6 {
        trained
            .observe(&options[0].1, options[0].0, Some(8))
            .unwrap();
        trained.observe(&options[1].1, options[1].0, None).unwrap();
    }
    let bytes = serde_json::to_vec(&trained).unwrap();
    let restored = ContextPolicy::restore(&bytes).unwrap();
    let select = |policy: &ContextPolicy, a: &Archive| {
        let mut s = ContextSelector::new(policy, config).unwrap();
        let mut rng = Sequence(91);
        (0..200)
            .map(|_| s.choose(&options, a, &mut rng).unwrap())
            .collect::<Vec<_>>()
    };
    let before = select(&ContextPolicy::restore(&baseline).unwrap(), &archive);
    let after = select(&restored, &archive);
    assert_eq!(after, select(&trained, &archive));
    assert!(
        after.iter().filter(|&&i| i == 0).count() > before.iter().filter(|&&i| i == 0).count() + 50
    );
    let mut occupied = Archive::default();
    let c = options[0].1.clone();
    occupied.bins.insert(
        8,
        genesis_core::evolution::Elite {
            features: c.audition().unwrap(),
            candidate: c,
        },
    );
    assert_ne!(select(&trained, &occupied), after);
    assert!(ContextPolicy::restore(&baseline).unwrap().is_empty());
}

#[test]
fn memory_is_explicit_and_independent_of_frozen_project() {
    let (parent, donor) = founders();
    let c = propose(&parent, &donor, Action::Insert, 11, &Protection::default()).unwrap();
    let mut project = History::new(parent.clone()).unwrap();
    project.adopt(c.clone()).unwrap();
    let saved = serde_json::to_vec(&project).unwrap();
    let mut model = ContextPolicy::default();
    let mut preference = PreferenceMemory::default();
    let f = c.audition().unwrap();
    let neutral = preference.score(f);
    let class = genesis_core::evolution::bin(f);
    model.observe(&c, Action::Insert, Some(class)).unwrap();
    let model_bytes = serde_json::to_vec(&model).unwrap();
    assert_eq!(preference.score(f), neutral);
    preference.rate(f, false);
    assert!(preference.score(f) < neutral);
    assert_eq!(model_bytes, serde_json::to_vec(&model).unwrap());
    drop(preference);
    drop(model);
    assert_eq!(saved, serde_json::to_vec(&project).unwrap());
    assert_eq!(History::load(&saved).unwrap().active(), &c.genome);
    assert_eq!(PreferenceMemory::default().score(f), neutral);
}

#[test]
fn invalid_checkpoint_and_configuration_are_rejected() {
    let model = ContextPolicy::default();
    let mut bytes = serde_json::to_value(&model).unwrap();
    bytes["version"] = 99.into();
    assert!(ContextPolicy::restore(&serde_json::to_vec(&bytes).unwrap()).is_err());
    assert!(ContextPolicy::restore(&vec![0; 1024 * 1024 + 1]).is_err());
    assert!(ContextSelector::new(
        &model,
        Configuration {
            neighbors: 0,
            cost_penalty: 0.
        }
    )
    .is_err());
}
