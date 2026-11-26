use genesis_core::dsp::{Event, Midi};
use genesis_instrument::{
    bank::factory_patch,
    colony::{
        reproduce,
        schedule::{Budget, Policy, Session},
        Constraints,
    },
    ecology::{Activity, RuleGenome},
    feature_routes::{Feature, FeatureRoute},
    Instrument,
};
use std::sync::atomic::{AtomicBool, Ordering};

fn budget() -> Budget {
    Budget {
        sample_rate: 24000,
        interval_frames: 4096,
        generations: 3,
        proposals_per_generation: 32,
        wall_limit_ms: 120000,
    }
}
fn fixture() -> genesis_instrument::bank::Patch {
    let mut p = factory_patch(1).unwrap();
    p.rules = vec![
        RuleGenome {
            activity: Activity::RisingCrossings,
            ..Default::default()
        };
        p.organisms.len()
    ];
    p
}
#[test]
fn policy_opt_in_cancel_undo_redo_and_branch() {
    let signal = AtomicBool::new(false);
    let mut s = Session::new(
        fixture(),
        Policy::Frozen,
        budget(),
        42,
        Constraints::default(),
    )
    .unwrap();
    s.advance(8192, true, &signal).unwrap();
    assert!(s.events().is_empty() && s.pending().is_none());
    s.set_policy(Policy::Manual);
    s.advance(8192, false, &signal).unwrap();
    assert!(s.pending().is_none());
    signal.store(true, Ordering::Relaxed);
    assert!(s.advance(8192, true, &signal).is_err());
    signal.store(false, Ordering::Relaxed);
    s.advance(8192, true, &signal).unwrap();
    assert!(s.events().is_empty());
    assert!(s.accept(4095).is_err());
    assert!(s.reject());
    s.set_policy(Policy::Assisted);
    s.advance(4096, false, &signal).unwrap();
    assert!(s.events().is_empty());
    s.accept(5000).unwrap();
    s.set_policy(Policy::Autonomous);
    s.advance(20000, false, &signal).unwrap();
    let samples: Vec<_> = s.events().iter().map(|e| e.sample).collect();
    assert_eq!(samples, vec![5000, 9096, 13192]);
    assert_eq!(s.events().last().unwrap().patch.organisms.len(), 4);
    assert!(s.active().lineage.last().unwrap().retired.is_some());
    assert!(s
        .active()
        .lineage
        .iter()
        .all(|b| b.inherited_rules.as_ref().is_some_and(|r| r.valid())));
    let committed = serde_json::to_value(s.active()).unwrap();
    assert!(s.rollback());
    let reverted = s.save().unwrap();
    let mut reloaded = Session::load(&reverted).unwrap();
    assert_eq!(reloaded.events().len(), 2);
    let branch = reloaded.branch();
    assert_eq!(branch.events().len(), 2);
    assert!(reloaded.redo());
    assert_eq!(serde_json::to_value(reloaded.active()).unwrap(), committed);
    let events = [
        Event {
            frame: 10,
            midi: Midi::NoteOn {
                note: 56,
                velocity: 100,
            },
        },
        Event {
            frame: 15000,
            midi: Midi::AllNotesOff,
        },
    ];
    let render = |s: &Session| {
        let mut out = Vec::new();
        s.render(16000, &events, |f| out.push(f)).unwrap();
        out
    };
    let old = render(&branch);
    let replay = render(&reloaded);
    assert_eq!(
        render(&Session::load(&reloaded.save().unwrap()).unwrap()),
        replay
    );
    assert_eq!(old[..13192], replay[..13192]);
    assert!(old[13192..]
        .iter()
        .zip(&replay[13192..])
        .any(|(a, b)| (a[0] - b[0]).abs() > 0.00001));
    let mut corrupt = serde_json::from_slice::<serde_json::Value>(&s.save().unwrap()).unwrap();
    corrupt["events"][0]["sample"] = 0.into();
    assert!(Session::load(&serde_json::to_vec(&corrupt).unwrap()).is_err());
}

#[test]
fn retirement_respects_protected_feature_links_and_malformed_rules_fail() {
    let mut p = factory_patch(6).unwrap();
    let mut fourth = p.organisms[1].clone();
    fourth.genome.id.push_str("-test");
    p.organisms.push(fourth);
    p.behavior.push(Default::default());
    p.feature_routes = (1..4)
        .map(|i| FeatureRoute {
            from: i,
            to: 0,
            feature: Feature::Resource,
            depth: 0.5,
            response_ms: 20.,
        })
        .collect();
    let constraints = Constraints {
        protected: vec![0],
        ..Default::default()
    };
    let original = serde_json::to_vec(&p).unwrap();
    assert!(matches!(reproduce(&p,17,&constraints),Err(reason) if reason.contains("retirement")));
    assert_eq!(original, serde_json::to_vec(&p).unwrap());
    p.rules = vec![Default::default()];
    assert!(Instrument::from_patch(48000, p).is_none());
}
