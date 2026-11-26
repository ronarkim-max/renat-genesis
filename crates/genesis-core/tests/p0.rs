use genesis_core::dsp::{Engine, EngineError, Event, Midi, VOICES};
use genesis_core::ir::{compile, snapshot, CompileError, Edge, Genome, Operator, MAX_NODES};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct CountAllocations;

thread_local! {
    static COUNTER: Cell<Option<usize>> = const { Cell::new(None) };
}

fn count() {
    let _ = COUNTER.try_with(|counter| {
        if let Some(value) = counter.get() {
            counter.set(Some(value + 1));
        }
    });
}

// Test executable only. Delegate all allocation operations to System.
unsafe impl GlobalAlloc for CountAllocations {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count();
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountAllocations = CountAllocations;

fn genome(name: &str) -> Genome {
    let json = match name {
        "fm" => include_str!("../../../fixtures/genomes/fm.json"),
        "ring" => include_str!("../../../fixtures/genomes/ring.json"),
        "sine" => include_str!("../../../fixtures/genomes/sine.json"),
        _ => panic!("unknown reference graph"),
    };
    serde_json::from_str(json).unwrap()
}

fn note(frame: usize, note: u8) -> Event {
    Event {
        frame,
        midi: Midi::NoteOn {
            note,
            velocity: 127,
        },
    }
}

fn engine(name: &str, rate: u32) -> Engine {
    Engine::new(compile(&genome(name)).unwrap(), rate, 42).unwrap()
}

#[test]
fn rejects_invalid_graphs_and_canonicalizes_permutations() {
    let original = genome("sine");
    let mut graph = original.clone();
    graph.graph.nodes.reverse();
    graph.graph.edges.reverse();
    assert_eq!(snapshot(&original, 42), snapshot(&graph, 42));

    let mut graph = original.clone();
    graph.graph.edges[0].input = 2;
    assert!(matches!(
        compile(&graph),
        Err(CompileError::UnknownInput(_))
    ));

    graph.graph.edges[0] = Edge {
        from: 2,
        to: 2,
        input: 0,
    };
    assert!(matches!(
        compile(&graph),
        Err(CompileError::PortMismatch(..))
    ));

    let mut graph = original.clone();
    graph.graph.nodes[1].operator = Operator::Sine { ratio: f32::NAN };
    assert!(matches!(compile(&graph), Err(CompileError::Parameter(2))));

    let mut graph = original.clone();
    graph
        .graph
        .nodes
        .resize(MAX_NODES + 1, graph.graph.nodes[0]);
    assert!(matches!(compile(&graph), Err(CompileError::ResourceLimit)));

    let mut graph = original;
    let output = graph.graph.stereo[0];
    let edge = graph
        .graph
        .edges
        .iter_mut()
        .find(|e| e.to == output && e.input == 0)
        .unwrap();
    edge.from = output;
    assert!(matches!(compile(&graph), Err(CompileError::Cycle)));
}

#[test]
fn a440_and_release_at_supported_rates() {
    for rate in [44_100, 48_000, 96_000] {
        let mut engine = engine("sine", rate);
        let rate = rate as usize;
        let off = rate + 17;
        let mut output = vec![[0.0; 2]; rate * 2];
        engine
            .process(
                &mut output,
                &[
                    note(17, 69),
                    Event {
                        frame: off,
                        midi: Midi::NoteOff { note: 69 },
                    },
                ],
            )
            .unwrap();
        assert!(output[..18].iter().all(|&sample| sample == [0.0; 2]));
        let crossings: Vec<_> = output[..off]
            .windows(2)
            .enumerate()
            .filter(|(_, pair)| pair[0][0] <= 0.0 && pair[1][0] > 0.0)
            .map(|(index, _)| index)
            .collect();
        let measured = (crossings.len() - 1) as f64 * rate as f64
            / (crossings.last().unwrap() - crossings[0]) as f64;
        assert!((measured - 440.0).abs() <= 1.0, "{measured} Hz");
        assert!(output[off..off + 100]
            .iter()
            .any(|sample| sample[0].abs() > 0.01));
        assert!(output[off + rate / 4..]
            .iter()
            .all(|&sample| sample == [0.0; 2]));
        assert_eq!(engine.active_voices(), 0);
    }
}

#[test]
fn repeat_and_block_partitions_are_sample_identical() {
    for name in ["fm", "ring"] {
        let events = [
            note(9, 57),
            note(64, 69),
            Event {
                frame: 4097,
                midi: Midi::AllNotesOff,
            },
        ];
        for rate in [44_100, 48_000, 96_000] {
            let mut reference = vec![[0.0; 2]; 32_768];
            engine(name, rate).process(&mut reference, &events).unwrap();
            assert!(reference
                .iter()
                .flatten()
                .all(|sample| sample.is_finite() && sample.abs() <= 1.0));
            assert!(reference.iter().any(|sample| sample[0].abs() > 0.04));
            for partition in [64, 128, 512, 1024, 32_768] {
                let mut candidate = vec![[0.0; 2]; reference.len()];
                let mut voice_engine = engine(name, rate);
                for (block, output) in candidate.chunks_mut(partition).enumerate() {
                    let start = block * partition;
                    let stop = start + output.len();
                    let local: Vec<_> = events
                        .iter()
                        .filter(|e| (start..stop).contains(&e.frame))
                        .map(|e| Event {
                            frame: e.frame - start,
                            ..*e
                        })
                        .collect();
                    voice_engine.process(output, &local).unwrap();
                }
                assert_eq!(candidate, reference);
                assert_eq!(voice_engine.guarded_samples(), 0);
            }
        }
    }
}

#[test]
fn polyphony_preserves_separate_state() {
    for patch in ["fm", "ring"] {
        let mut a = [[0.0; 2]; 512];
        let mut b = a;
        let mut both = a;
        engine(patch, 48_000)
            .process(&mut a, &[note(0, 57)])
            .unwrap();
        engine(patch, 48_000)
            .process(&mut b, &[note(137, 69)])
            .unwrap();
        engine(patch, 48_000)
            .process(&mut both, &[note(0, 57), note(137, 69)])
            .unwrap();
        for ((a, b), both) in a.into_iter().zip(b).zip(both) {
            assert!((a[0] + b[0] - both[0]).abs() <= 1e-7);
        }
    }
}

#[test]
fn stealing_releases_and_processing_do_not_allocate() {
    let mut engine = engine("sine", 48_000);
    let notes: [Event; VOICES + 1] = std::array::from_fn(|index| note(0, 60 + index as u8));
    let mut block = [[0.0; 2]; 128];
    let all_off = [Event {
        frame: 19,
        midi: Midi::AllNotesOff,
    }];
    COUNTER.with(|counter| counter.set(Some(0)));
    let result = engine.process(&mut block, &notes);
    let active = engine.active_voices();
    let result_off = engine.process(&mut block, &all_off);
    for _ in 0..91 {
        engine.process(&mut block, &[]).unwrap();
    }
    let allocations = COUNTER.with(|counter| counter.replace(None)).unwrap();
    assert_eq!(allocations, 0);
    result.unwrap();
    result_off.unwrap();
    assert_eq!(active, VOICES);
    assert_eq!(engine.active_voices(), 0);
    assert!(block.iter().all(|&sample| sample == [0.0; 2]));

    let mut reference = [[0.0; 2]; 128];
    let mut actual = reference;
    let mut actual_engine = Engine::new(compile(&genome("sine")).unwrap(), 48_000, 42).unwrap();
    let mut reference_engine = Engine::new(compile(&genome("sine")).unwrap(), 48_000, 42).unwrap();
    actual_engine.process(&mut actual, &notes).unwrap();
    reference_engine
        .process(&mut reference, &notes[1..])
        .unwrap();
    for (a, b) in actual.into_iter().zip(reference) {
        assert!((a[0] - b[0]).abs() <= 1e-7);
    }
}

#[test]
fn malformed_events_do_not_change_output_or_state() {
    let mut engine = engine("sine", 48_000);
    let mut block = [[0.25; 2]; 64];
    assert_eq!(
        engine.process(&mut block, &[note(0, 69), note(64, 72)]),
        Err(EngineError::Event(1))
    );
    assert_eq!(engine.active_voices(), 0);
    assert_eq!(block, [[0.25; 2]; 64]);
}

#[test]
fn seeded_noise_repeats_and_changes_with_seed() {
    let mut graph = genome("sine");
    graph.graph.nodes[1].operator = Operator::Noise;
    graph.graph.edges.remove(0);
    let plan = compile(&graph).unwrap();
    let render = |seed| {
        let mut output = [[0.0; 2]; 1024];
        Engine::new(plan.clone(), 48_000, seed)
            .unwrap()
            .process(&mut output, &[note(0, 69)])
            .unwrap();
        output
    };
    assert_eq!(render(42), render(42));
    assert_ne!(render(42), render(43));
}

#[test]
#[ignore = "release benchmark; run explicitly and report hardware"]
fn benchmark_eight_voices() {
    use std::time::Instant;
    let mut engine = engine("ring", 48_000);
    let mut block = [[0.0; 2]; 128];
    let notes: [Event; VOICES] = std::array::from_fn(|index| note(0, 48 + 3 * index as u8));
    engine.process(&mut block, &notes).unwrap();
    for _ in 0..375 {
        engine.process(&mut block, &[]).unwrap();
    }
    let mut ns = [0; 3750];
    for duration in &mut ns {
        let before = Instant::now();
        engine
            .process(std::hint::black_box(&mut block), &[])
            .unwrap();
        *duration = before.elapsed().as_nanos();
    }
    assert_eq!(engine.active_voices(), 8);
    ns.sort_unstable();
    let percentile = |per_mille| ns[(ns.len() * per_mille as usize).div_ceil(1000) - 1];
    let misses = ns
        .iter()
        .filter(|&&duration| duration * 48_000 > 128_000_000_000)
        .count();
    println!("48k/128/8 ring voices, 10s signal, 3750 blocks: p99={} ns p99.9={} ns max={} ns misses={misses} guarded={}", percentile(990), percentile(999), percentile(1000), engine.guarded_samples());
}

#[test]
fn identified_noteoff_releases_the_matching_overlapping_voice() {
    let mut target = engine("sine", 48_000);
    target.handle_midi_with_id(
        Midi::NoteOn {
            note: 57,
            velocity: 51,
        },
        101,
    );
    let mut first = [[0.0; 2]; 144];
    target.process(&mut first, &[]).unwrap();
    target.handle_midi_with_id(
        Midi::NoteOn {
            note: 57,
            velocity: 126,
        },
        102,
    );
    target.handle_midi_with_id(Midi::NoteOff { note: 57 }, 102);
    target.handle_midi_with_id(Midi::NoteOff { note: 57 }, 999);
    let mut tail = vec![[0.0; 2]; 16_000];
    target.process(&mut tail, &[]).unwrap();
    assert_eq!(target.active_voices(), 1);
    let mut reference = engine("sine", 48_000);
    reference.handle_midi(Midi::NoteOn {
        note: 57,
        velocity: 51,
    });
    reference.process(&mut first, &[]).unwrap();
    let mut expected = vec![[0.0; 2]; tail.len()];
    reference.process(&mut expected, &[]).unwrap();
    assert_eq!(tail[12_000..], expected[12_000..]);
    target.handle_midi_with_id(Midi::NoteOff { note: 57 }, 101);
    target.process(&mut tail, &[]).unwrap();
    assert_eq!(target.active_voices(), 0);
}

#[test]
fn smoothed_steal_preserves_the_displaced_voice_at_the_event() {
    let mut hard = engine("sine", 48_000);
    let mut smooth = engine("sine", 48_000).smooth_voice_stealing();
    let mut one = engine("sine", 48_000);
    for pitch in 57..65 {
        for engine in [&mut hard, &mut smooth] {
            engine.handle_midi(Midi::NoteOn {
                note: pitch,
                velocity: 110,
            });
        }
    }
    one.handle_midi(Midi::NoteOn {
        note: 57,
        velocity: 110,
    });
    let mut last = 0.0;
    for _ in 0..501 {
        hard.frame(0.0);
        smooth.frame(0.0);
        last = one.frame(0.0)[0];
    }
    assert!(last.abs() > 0.005);
    for engine in [&mut hard, &mut smooth] {
        engine.handle_midi(Midi::NoteOn {
            note: 67,
            velocity: 110,
        });
    }
    assert!((smooth.frame(0.0)[0] - hard.frame(0.0)[0] - last).abs() < 1e-6);
    for _ in 0..384 {
        smooth.frame(0.0);
        hard.frame(0.0);
    }
    assert!((smooth.frame(0.0)[0] - hard.frame(0.0)[0]).abs() < 1e-6);
}

#[test]
fn pedal_holds_only_key_up_voices_and_clears_on_panic() {
    let mut synth = engine("sine", 48_000);
    let on = Midi::NoteOn {
        note: 60,
        velocity: 100,
    };
    let off = Midi::NoteOff { note: 60 };
    synth.handle_midi_with_id(on, 1);
    synth.sustain(true);
    synth.handle_midi_with_id(off, 1);
    synth.handle_midi_with_id(on, 2);
    let mut tail = vec![[0.0; 2]; 16_000];
    synth.process(&mut tail, &[]).unwrap();
    assert_eq!(synth.active_voices(), 2);
    synth.sustain(false);
    synth.process(&mut tail, &[]).unwrap();
    assert_eq!(synth.active_voices(), 1);
    synth.sustain(true);
    synth.handle_midi_with_id(off, 2);
    synth.handle_midi(Midi::AllNotesOff);
    synth.process(&mut tail, &[]).unwrap();
    assert_eq!(synth.active_voices(), 0);
    synth.handle_midi(on);
    synth.handle_midi(off);
    synth.process(&mut tail, &[]).unwrap();
    assert_eq!(synth.active_voices(), 0);

    synth.sustain(true);
    synth.reset();
    synth.handle_midi(on);
    synth.handle_midi(off);
    synth.process(&mut tail, &[]).unwrap();
    assert_eq!(synth.active_voices(), 0);
}

#[test]
fn pedal_fifo_repeated_notes_and_outdated_ids_after_steal() {
    let mut synth = engine("sine", 48_000);
    let on = Midi::NoteOn {
        note: 56,
        velocity: 100,
    };
    let off = Midi::NoteOff { note: 56 };
    synth.sustain(true);
    synth.handle_midi(on);
    synth.handle_midi(off);
    synth.handle_midi(on);
    synth.handle_midi(off);
    synth.sustain(false);
    let mut tail = vec![[0.0; 2]; 16_000];
    synth.process(&mut tail, &[]).unwrap();
    assert_eq!(synth.active_voices(), 0);

    synth.sustain(true);
    for id in 0..8 {
        synth.handle_midi_with_id(on, id);
    }
    synth.handle_midi_with_id(off, 4);
    synth.handle_midi_with_id(on, 8);
    synth.handle_midi_with_id(off, 4);
    synth.sustain(false);
    synth.process(&mut tail, &[]).unwrap();
    assert_eq!(synth.active_voices(), 8);
    synth.handle_midi_with_id(off, 8);
    synth.process(&mut tail, &[]).unwrap();
    assert_eq!(synth.active_voices(), 7);
}
