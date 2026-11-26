//! Microbenchmark of each synthesis kernel within an identical three-node
//! playable graph (pitch, received audio, oscillator). Linux thread CPU time
//! excludes scheduler waits. Eight held voices, 48k/128, no ecology or UI.
#[cfg(target_os = "linux")]
mod linux {
    use genesis_core::dsp::{Engine, Midi};
    use genesis_core::ir::{compile, Edge, Genome, Graph, Node, Operator, OPERATOR_VERSION};
    use std::{hint::black_box, time::Instant};

    #[repr(C)]
    struct Timespec {
        seconds: std::ffi::c_long,
        nanos: std::ffi::c_long,
    }
    extern "C" {
        fn clock_gettime(id: i32, time: *mut Timespec) -> i32;
    }
    fn cpu_ns() -> i64 {
        let mut t = Timespec {
            seconds: 0,
            nanos: 0,
        };
        // CLOCK_THREAD_CPUTIME_ID on Linux; glibc writes a non-null timespec.
        assert_eq!(unsafe { clock_gettime(3, &mut t) }, 0);
        t.seconds as i64 * 1_000_000_000 + t.nanos as i64
    }

    pub fn run() {
        use Operator::*;
        println!("kernel\tvoices\tblocks\twall_p50_ns\twall_p99_ns\twall_p999_ns\twall_max_ns\twall_misses\tcpu_p50_ns\tcpu_p99_ns\tcpu_p999_ns\tcpu_max_ns\tcpu_misses");
        for (name, op) in [
            ("phase_mod", PhaseMod { radians: 1.5 }),
            ("feedback_fm", FeedbackFm { feedback: 0.65 }),
            ("modal", Modal { decay: 0.7 }),
            ("granular", Granular { grain_ms: 70.0 }),
            ("chaos", Chaos { instability: 0.5 }),
            ("spectral", Spectral { stretch: 0.3 }),
            ("wavefold", WavefoldTable { shape: 0.5 }),
        ] {
            let g = Genome {
                schema_version: 1,
                id: name.into(),
                graph: Graph {
                    nodes: [Pitch, Neighbor, op]
                        .into_iter()
                        .enumerate()
                        .map(|(i, operator)| Node {
                            id: i as u32,
                            operator,
                            version: OPERATOR_VERSION,
                        })
                        .collect(),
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
            };
            let mut engine = Engine::new(compile(&g).unwrap(), 48000, 42).unwrap();
            for key in [43, 47, 50, 54, 57, 62, 69, 74] {
                engine.handle_midi(Midi::NoteOn {
                    note: key,
                    velocity: 100,
                });
            }
            let mut wall = [0; 1500];
            let mut cpu = [0; 1500];
            for _ in 0..4096 {
                black_box(engine.frame(0.09));
            }
            for (w, c) in wall.iter_mut().zip(&mut cpu) {
                let begin = Instant::now();
                let thread = cpu_ns();
                for n in 0..128 {
                    black_box(engine.frame(if n % 2 == 0 { 0.11 } else { 0.09 }));
                }
                *c = cpu_ns() - thread;
                *w = begin.elapsed().as_nanos() as i64;
            }
            print!("{name}\t8\t1500");
            for list in [&mut wall, &mut cpu] {
                list.sort_unstable();
                for idx in [749, 1484, 1498, 1499] {
                    print!("\t{}", list[idx]);
                }
                print!(
                    "\t{}",
                    list.iter()
                        .filter(|&&v| v * 48000 > 128_000_000_000)
                        .count()
                );
            }
            println!();
        }
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    linux::run();
    #[cfg(not(target_os = "linux"))]
    eprintln!("This benchmark requires Linux CLOCK_THREAD_CPUTIME_ID");
}
