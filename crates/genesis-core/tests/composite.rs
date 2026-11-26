use genesis_core::{
    composite::{Definition, Error, Inlet, Operation, Registry, Step},
    ir::Operator,
};

fn definition() -> Definition {
    Definition {
        version: 1,
        operator_version: 1,
        inlets: vec![Inlet::Hertz, Inlet::Audio],
        steps: vec![
            Step {
                op: Operation::Primitive(Operator::PhaseMod { radians: 1.7 }),
                sources: vec![0, 1],
            },
            Step {
                op: Operation::Primitive(Operator::Ring),
                sources: vec![1, 2],
            },
        ],
    }
}
#[test]
fn approval_binds_audio_and_nested_expansion_to_content() {
    let mut registry = Registry::default();
    let candidate = registry.propose(definition()).unwrap();
    let receipt = candidate.probe().unwrap().render().unwrap();
    let mut forged = receipt.clone();
    forged.audio_sha256.clear();
    assert_eq!(
        registry.approve(candidate.clone(), &forged),
        Err(Error::InvalidReceipt)
    );
    let inner = registry.approve(candidate, &receipt).unwrap();
    let mut outer = definition();
    outer.steps = vec![Step {
        op: Operation::Composite(inner),
        sources: vec![0, 1],
    }];
    let nested = registry
        .propose(outer)
        .unwrap()
        .probe()
        .unwrap()
        .render()
        .unwrap();
    assert_eq!(receipt.audio_sha256, nested.audio_sha256);
    assert_ne!(receipt.definition_id, nested.definition_id);
    let mut invalid = definition();
    invalid.steps[0].sources.swap(0, 1);
    assert!(matches!(registry.propose(invalid), Err(Error::Unit)));
}
