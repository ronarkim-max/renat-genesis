use genesis_core::dsp::Midi;
use genesis_instrument::{bank::factory_patch, Instrument, PROGRAM_NAMES};

fn note(key: u8, vel: u8) -> Midi {
    Midi::NoteOn {
        note: key,
        velocity: vel,
    }
}

fn phrase(instrument: &mut Instrument, program: usize, controls: &[(usize, f32)]) -> Vec<[f32; 2]> {
    instrument.reset();
    instrument.set_parameter(4, program as f32 / 6.0);
    for &(id, value) in controls {
        instrument.set_parameter(id, value);
    }
    instrument.midi_with_id(note(53, 115), 20);
    (0..18000)
        .map(|i| {
            if i == 7200 {
                instrument.midi_with_id(note(65, 94), 21);
            }
            if i == 11500 {
                instrument.midi(Midi::AllNotesOff);
            }
            instrument.frame()
        })
        .collect()
}

fn difference(a: &[[f32; 2]], b: &[[f32; 2]]) -> f64 {
    (a.iter()
        .zip(b)
        .flat_map(|(l, r)| [l[0] - r[0], l[1] - r[1]])
        .map(|x| f64::from(x).powi(2))
        .sum::<f64>()
        / (2 * a.len()) as f64)
        .sqrt()
}

#[test]
fn all_programs_are_audible_coupled_structural_graphs_with_portable_recall() {
    let mut stock = Instrument::new(24000).unwrap();
    for (index, name) in PROGRAM_NAMES.iter().enumerate().skip(1) {
        let input = factory_patch(index).unwrap();
        let json = serde_json::to_vec(&input).unwrap();
        let decoded = serde_json::from_slice(&json).unwrap();
        let mut imported = Instrument::from_patch(24000, decoded).unwrap();
        let base = phrase(&mut stock, index, &[(1, 0.32), (3, 0.0)]);
        let same = phrase(&mut imported, 1, &[(1, 0.32), (3, 0.0)]);
        assert_eq!(base, same, "{name} self-contained recall");
        let peak = base
            .iter()
            .flatten()
            .map(|x| x.abs())
            .fold(0.0f32, f32::max);
        assert!(base.iter().flatten().all(|x| x.is_finite()) && (0.005..1.0).contains(&peak));
        let isolated = phrase(&mut stock, index, &[(1, 0.0)]);
        let child = phrase(&mut stock, index, &[(1, 0.32), (3, 1.0)]);
        let coupling = difference(&base, &isolated);
        let graft = difference(&base, &child);
        println!("{name}: peak={peak:.5}, coupling difference RMS={coupling:.6}, graft difference RMS={graft:.6}");
        assert!(coupling > 0.00001 && graft > 0.0001, "{name}");
        assert_eq!(
            input.offspring().unwrap().genome,
            input.offspring().unwrap().genome
        );
    }
}

#[test]
fn edited_program_preserves_other_factory_slots_and_import_rejects_invalid_routes() {
    let mut edited = factory_patch(1).unwrap();
    edited.cutoff_hz = 100.0;
    let mut imported = Instrument::from_patch(24000, edited.clone()).unwrap();
    let mut stock = Instrument::new(24000).unwrap();
    assert!(difference(&phrase(&mut imported, 1, &[]), &phrase(&mut stock, 1, &[])) > 0.001);
    assert_eq!(phrase(&mut imported, 5, &[]), phrase(&mut stock, 5, &[]));
    edited.routes[0].to = usize::MAX;
    assert!(Instrument::from_patch(24000, edited).is_none());
}

#[test]
fn performance_matrix_and_synthesis_controls_change_live_sound() {
    let stock = || Instrument::new(24000).unwrap();
    let base = phrase(&mut stock(), 5, &[]);
    for id in [5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 19, 20, 21] {
        let altered = phrase(&mut stock(), 5, &[(id, 0.9)]);
        let rms = difference(&base, &altered);
        assert!(rms > 1e-5, "performance control {id}: {rms}");
    }
    for source in 0..4 {
        for target in 0..4 {
            let altered = phrase(
                &mut stock(),
                5,
                &[
                    (16, source as f32 / 3.0),
                    (17, target as f32 / 3.0),
                    (18, 1.0),
                ],
            );
            let rms = difference(&base, &altered);
            assert!(rms > 1e-5, "matrix {source} -> {target}: {rms}");
        }
    }
}
