//! Each integration test binary has its own allocator. Track this test thread
//! only, after the embedded programs and their cross have been prepared.
use genesis_core::dsp::Midi;
use genesis_instrument::Instrument;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::time::Instant;

thread_local! { static COUNT: Cell<Option<usize>> = const { Cell::new(None) }; }

struct Allocator;
fn count() {
    let _ = COUNT.try_with(|counter| {
        if let Some(n) = counter.get() {
            counter.set(Some(n + 1));
        }
    });
}
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count();
        unsafe {
            System.dealloc(ptr, layout);
        }
    }
}

#[global_allocator]
static ALLOCATOR: Allocator = Allocator;

fn play_chord(instrument: &mut Instrument) {
    for note in [48, 52, 55, 59, 62, 66, 69, 72] {
        instrument.midi(Midi::NoteOn {
            note,
            velocity: 106,
        });
    }
}

#[test]
fn render_switch_steal_release_reset_without_heap_traffic() {
    let mut instrument = Instrument::new(48_000).unwrap();
    COUNT.with(|c| c.set(Some(0)));
    play_chord(&mut instrument);
    for _ in 0..256 {
        black_box(instrument.frame());
    }
    instrument.set_parameter(3, 1.0);
    instrument.midi(Midi::NoteOn {
        note: 76,
        velocity: 83,
    });
    for _ in 0..512 {
        black_box(instrument.frame());
    }
    instrument.midi(Midi::AllNotesOff);
    for _ in 0..256 {
        black_box(instrument.frame());
    }
    instrument.reset();
    assert_eq!(COUNT.with(|c| c.replace(None)), Some(0));
}

#[test]
#[ignore = "run explicitly in release and report the machine/scheduling conditions"]
fn profile_coupled_instrument() {
    const BLOCKS: usize = 3750;
    let mut instrument = Instrument::new(48_000).unwrap();
    play_chord(&mut instrument);
    let mut durations = [0; BLOCKS];
    for n in &mut durations {
        let start = Instant::now();
        for _ in 0..128 {
            black_box(instrument.frame());
        }
        *n = start.elapsed().as_nanos();
    }
    durations.sort_unstable();
    println!("48kHz/128/8 MIDI voices, 3 simultaneous Genome plans, 3750 offline blocks: p99={} ns p99.9={} ns max={} ns misses={}",
        durations[(BLOCKS*99).div_ceil(100)-1], durations[(BLOCKS*999).div_ceil(1000)-1], durations[BLOCKS-1],
        durations.iter().filter(|&&duration| duration * 48_000 > 128_000_000_000).count());
}
