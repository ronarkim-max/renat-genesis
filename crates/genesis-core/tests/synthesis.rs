use genesis_core::dsp::{Engine, Midi};
use genesis_core::ir::{compile, CompileError, Edge, Genome, Graph, Node, Operator};

fn families() -> [Operator; 6] {
    [
        Operator::FeedbackFm { feedback: 0.61 },
        Operator::Granular { grain_ms: 52.0 },
        Operator::Modal { decay: 0.56 },
        Operator::Spectral { stretch: 0.58 },
        Operator::Chaos { instability: 0.74 },
        Operator::WavefoldTable { shape: 0.65 },
    ]
}

fn graph(op: Operator) -> Genome {
    let nodes = [Operator::Pitch, Operator::Neighbor, op]
        .into_iter()
        .enumerate()
        .map(|(index, operator)| Node {
            id: index as u32,
            version: 1,
            operator,
        })
        .collect();
    Genome {
        schema_version: 1,
        id: "probe".into(),
        graph: Graph {
            nodes,
            edges: vec![
                Edge {
                    from: 0,
                    to: 2,
                    input: 0,
                },
                Edge {
                    from: 1,
                    to: 2,
                    input: 1,
                },
            ],
            stereo: [2, 2],
        },
    }
}

fn sounding(op: Operator, rate: u32, seed: u64) -> Engine {
    let mut engine = Engine::new(compile(&graph(op)).unwrap(), rate, seed).unwrap();
    engine.handle_midi(Midi::NoteOn {
        note: 57,
        velocity: 100,
    });
    engine
}

fn render(op: Operator, drive: f32, timbre: f32, seed: u64) -> Vec<f32> {
    let mut engine = sounding(op, 48_000, seed);
    engine.set_timbre(timbre);
    let samples = (0..12_000)
        .map(|i| {
            let signal = (std::f32::consts::TAU * 221.0 * i as f32 / 48_000.0).sin();
            engine.frame(drive * signal)[0]
        })
        .collect();
    assert_eq!(engine.guarded_samples(), 0);
    samples
}

#[test]
fn accepts_family_contract_and_rejects_illegal_ranges_and_ports() {
    for op in families() {
        let mut g = graph(op);
        assert!(compile(&g).is_ok());
        g.graph.edges[1].from = 0;
        assert!(matches!(compile(&g), Err(CompileError::PortMismatch(..))));
    }
    for invalid in [
        Operator::FeedbackFm { feedback: 1.01 },
        Operator::Granular { grain_ms: 7.9 },
        Operator::Modal { decay: f32::NAN },
        Operator::Spectral { stretch: -1.0 },
        Operator::Chaos {
            instability: f32::INFINITY,
        },
        Operator::WavefoldTable { shape: 1.1 },
    ] {
        assert!(matches!(
            compile(&graph(invalid)),
            Err(CompileError::Parameter(2))
        ));
    }
}

#[test]
fn every_family_changes_with_audio_excitation_and_timbre_and_replays_exactly() {
    for op in families() {
        let a = render(op, 0.48, 0.0, 42);
        assert!(a.iter().all(|s| s.is_finite() && s.abs() < 0.13));
        assert!(a.iter().any(|s| s.abs() > 0.002), "{op:?}");
        assert_eq!(a, render(op, 0.48, 0.0, 42));
        for b in [render(op, 0.0, 0.0, 42), render(op, 0.48, -0.24, 42)] {
            let mean_square_diff =
                a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f32>() / a.len() as f32;
            assert!(mean_square_diff > 1e-7, "{op:?} {mean_square_diff}");
        }
    }
}

#[test]
fn granular_uses_seeded_grain_onsets_and_modal_rings_after_impulse() {
    let op = Operator::Granular { grain_ms: 40.0 };
    assert_ne!(render(op, 0.0, 0.0, 17), render(op, 0.0, 0.0, 19));

    let mut modal = sounding(Operator::Modal { decay: 0.55 }, 48_000, 42);
    assert_eq!(modal.frame(0.0), [0.0; 2]);
    modal.frame(1.0);
    let signal: Vec<_> = (0..48_000).map(|_| modal.frame(0.0)[0]).collect();
    let peak = |s: &[f32]| s.iter().fold(0.0_f32, |p, x| p.max(x.abs()));
    assert!(peak(&signal[100..1000]) > 0.002);
    assert!(peak(&signal[44_000..]) < peak(&signal[..1000]) * 0.001);
}

#[test]
fn highest_keys_and_rates_are_finite_for_every_family() {
    for rate in [8000, 44_100, 96_000, 384_000] {
        for op in families() {
            let mut e = sounding(op, rate, 101);
            e.set_pitch_ratio(8.0);
            e.handle_midi(Midi::NoteOn {
                note: 127,
                velocity: 127,
            });
            for i in 0..8192 {
                let sample = e.frame(if i % 2 == 0 { 1.0 } else { -1.0 });
                assert!(sample.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
            }
            assert_eq!(e.guarded_samples(), 0);
        }
    }
}

#[test]
fn live_amp_override_targets_one_stable_envelope_id() {
    let mut g: Genome =
        serde_json::from_str(include_str!("../../../fixtures/genomes/sine.json")).unwrap();
    let mut e = Engine::new(compile(&g).unwrap(), 48_000, 21).unwrap();
    let envelope = [0.0, 0.08, 0.72, 0.05];
    assert!(!e.set_amp_envelope(1, envelope));
    assert!(!e.set_amp_envelope(4, [f32::NAN, 0.0, 0.5, 0.0]));
    assert!(e.set_amp_envelope(4, envelope));
    g.graph
        .nodes
        .iter_mut()
        .find(|n| n.id == 4)
        .unwrap()
        .operator = Operator::Adsr {
        attack: envelope[0],
        decay: envelope[1],
        sustain: envelope[2],
        release: envelope[3],
    };
    let mut reference = Engine::new(compile(&g).unwrap(), 48_000, 21).unwrap();
    for engine in [&mut e, &mut reference] {
        engine.handle_midi(Midi::NoteOn {
            note: 69,
            velocity: 110,
        });
    }
    for i in 0..6000 {
        if i == 2000 {
            for engine in [&mut e, &mut reference] {
                engine.handle_midi(Midi::NoteOff { note: 69 });
            }
        }
        assert_eq!(e.frame(0.0), reference.frame(0.0));
    }
    assert_eq!(e.active_voices(), 0);
}

#[test]
fn spectral_stretch_moves_overtones_while_preserving_the_fundamental() {
    fn amplitude(samples: &[f32], hz: f64) -> f64 {
        let omega = std::f64::consts::TAU * hz / 48_000.0;
        let (mut re, mut im) = (0.0, 0.0);
        for (i, sample) in samples.iter().enumerate() {
            let (s, c) = (omega * i as f64).sin_cos();
            re += c * f64::from(*sample);
            im += s * f64::from(*sample);
        }
        re.hypot(im) * 2.0 / samples.len() as f64
    }
    for stretch in [0.0, 0.8] {
        let mut synth = sounding(Operator::Spectral { stretch }, 48_000, 17);
        let samples: Vec<_> = (0..48_000).map(|_| synth.frame(0.0)[0]).collect();
        let second = 440.0 * (1.0 + 0.08 * f64::from(stretch) * 3.0).sqrt();
        assert!(amplitude(&samples, 220.0) > 0.04);
        assert!(amplitude(&samples, second) > 0.02);
        if stretch > 0.0 {
            assert!(amplitude(&samples, 440.0) < 0.002);
        }
    }
}

#[test]
fn feedback_creates_overtones_without_an_external_modulator() {
    let a = render(Operator::FeedbackFm { feedback: 0.0 }, 0.0, 0.0, 1);
    let b = render(Operator::FeedbackFm { feedback: 0.45 }, 0.0, 0.0, 1);
    // Half-period shift should cancel a clean sine (fractional-period rounding
    // leaves a small residual), while even feedback sidebands survive it.
    let shift = (48_000.0_f32 / (220.0 * 2.0)).round() as usize;
    let residual = |x: &[f32]| {
        x.iter()
            .skip(2000)
            .zip(x.iter().skip(2000 + shift))
            .map(|(a, b)| (a + b).powi(2))
            .sum::<f32>()
    };
    assert!(residual(&b) > 50.0 * residual(&a));
}

#[test]
fn dormant_subgraphs_keep_their_slots_but_do_not_consume_audio_ticks() {
    let op = Operator::Granular { grain_ms: 20.0 };
    let mut g = graph(op);
    // Added after the active chain so its seed slots remain identical.
    g.graph.nodes.push(Node {
        id: 5,
        version: 1,
        operator: Operator::Modal { decay: 1.5 },
    });
    g.graph.edges.extend([
        Edge {
            from: 0,
            to: 5,
            input: 0,
        },
        Edge {
            from: 2,
            to: 5,
            input: 1,
        },
    ]);
    let plan = compile(&g).unwrap();
    assert_eq!(plan.active_nodes(), 3);
    let mut synth = Engine::new(plan, 48_000, 42).unwrap();
    synth.handle_midi(Midi::NoteOn {
        note: 57,
        velocity: 100,
    });
    let mut reference = sounding(op, 48_000, 42);
    for _ in 0..4096 {
        assert_eq!(synth.frame(0.0), reference.frame(0.0));
    }

    // A later silence/output edit can re-activate the dormant definitions.
    g.graph.stereo[1] = 5;
    assert_eq!(compile(&g).unwrap().active_nodes(), 4);
}
