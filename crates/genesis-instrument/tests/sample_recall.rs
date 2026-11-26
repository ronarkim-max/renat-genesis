//! Samples are carried by the ecosystem itself. Reload the portable JSON in
//! memory and compare the rendered result, including the prepared graft.
use genesis_core::dsp::Midi;
use genesis_core::ir::Operator;
use genesis_core::sample::SampleError;
use genesis_instrument::{
    bank::{factory_patch, Patch},
    Instrument,
};

fn wav() -> Vec<u8> {
    let count = 4093_u32;
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + count * 2).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes());
    wav.extend([1, 0, 1, 0]);
    wav.extend(32_000_u32.to_le_bytes());
    wav.extend(64_000_u32.to_le_bytes());
    wav.extend([2, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend((count * 2).to_le_bytes());
    for i in 0..count {
        let x = (std::f32::consts::TAU * 713.0 * i as f32 / 32_000.).sin();
        wav.extend(((x * 27_000.) as i16).to_le_bytes());
    }
    wav
}

fn voice(patch: Patch, selection: f32) -> Vec<[f32; 2]> {
    let mut synth = Instrument::from_patch(48_000, patch).unwrap();
    synth.set_parameter(3, selection);
    synth.midi(Midi::NoteOn {
        note: 60,
        velocity: 108,
    });
    (0..20_000).map(|_| synth.frame()).collect()
}

#[test]
fn embedded_wave_survives_patch_clone_and_serialization() {
    let original = factory_patch(2).unwrap();
    let mut patch = original.clone();
    let node = patch.organisms[0]
        .genome
        .graph
        .nodes
        .iter()
        .find(|n| matches!(n.operator, Operator::Granular { .. }))
        .unwrap()
        .id;
    let wav = wav();
    let id = patch.import_sample(0, node, &wav, 60).unwrap();
    assert_eq!(patch.import_sample(0, node, &wav, 60).unwrap(), id);
    assert_eq!(patch.samples.len(), 1);
    let bytes = serde_json::to_vec(&patch).unwrap();
    assert!(patch.import_sample(0, node, &[1, 2, 3], 60).is_err());
    assert_eq!(serde_json::to_vec(&patch).unwrap(), bytes);

    for topology in [0.0, 1.0] {
        let a = voice(patch.clone(), topology);
        let b = voice(serde_json::from_slice(&bytes).unwrap(), topology);
        assert_eq!(a, b);
        let before = voice(original.clone(), topology);
        assert!(a
            .iter()
            .zip(before)
            .any(|(x, y)| (x[0] - y[0]).abs() > 0.001));
    }
    patch.samples.clear();
    assert!(matches!(
        patch.prepare_samples(),
        Err(SampleError::MissingAsset)
    ));
    assert!(Instrument::from_patch(48_000, patch).is_none());
}
