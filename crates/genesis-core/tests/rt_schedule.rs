// A terminal unit-gain node deliberately prevents the amplitude-tail pattern.
// This compares the optimized and interpreted versions of the same signal path.
use genesis_core::dsp::{Engine, Midi};
use genesis_core::ir::{compile, Edge, Genome, Node, Operator, OPERATOR_VERSION};

#[test]
fn fused_and_interpreted_envelopes_match_across_steals_edits_and_releases() {
    let genome: Genome =
        serde_json::from_str(include_str!("../../../fixtures/genomes/fm.json")).unwrap();
    let mut reference = genome.clone();
    let source = reference.graph.stereo[0];
    let id = reference
        .graph
        .nodes
        .iter()
        .map(|node| node.id)
        .max()
        .unwrap()
        + 1;
    reference.graph.nodes.push(Node {
        id,
        version: OPERATOR_VERSION,
        operator: Operator::Gain { linear: 1.0 },
    });
    reference.graph.edges.push(Edge {
        from: source,
        to: id,
        input: 0,
    });
    reference.graph.stereo = [id; 2];
    let envelope = genome
        .graph
        .nodes
        .iter()
        .find(|node| matches!(node.operator, Operator::Adsr { .. }))
        .unwrap()
        .id;
    let mut pair = [genome, reference].map(|g| {
        Engine::new(compile(&g).unwrap(), 48000, 42)
            .unwrap()
            .smooth_voice_stealing()
    });
    for frame in 0..24000 {
        for engine in &mut pair {
            if frame % 160 == 0 && frame < 1440 {
                engine.handle_midi(Midi::NoteOn {
                    note: (48 + frame / 160) as u8,
                    velocity: 99,
                });
            }
            if frame == 2000 {
                assert!(engine.set_amp_envelope(envelope, [0.03, 0.05, 0.39, 0.15]));
            }
            if frame == 8000 {
                engine.handle_midi(Midi::AllNotesOff);
            }
        }
        let actual = pair[0].frame(0.0);
        let expected = pair[1].frame(0.0);
        assert_eq!(actual.map(f32::to_bits), expected.map(f32::to_bits));
    }
}
