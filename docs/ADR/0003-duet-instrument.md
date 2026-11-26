# Two interacting graphs in the host

Factory program revision 1 embeds two editable, versioned JSON genomes. The build pins Steinberg VST3 SDK 3.8.1 build 84, commit `3cdf9ca5d1f5b1b21e0a86832aa4abe55607bd96`, and its VSTGUI submodule `5db272256172557818b6158cf0bb2c4410bddb25`. The SDK provides the processor/controller and host validator. VSTGUI draws into the host window. The audio thread calls the Rust engine through the small C interface in `plugin/vst3/engine.h`. Playback needs no model, network, sample library or companion application.

## Audible structure

The phase-modulation and ring-modulation organisms each receive the other's previous sample through a bounded control. Blend changes which organism reaches the output. Coupling changes the signal fed into synthesis. A muted contribution to the mix can still modulate its partner. A third prepared graph implements one deterministic cross. It copies the PM excitation branch into the ring parent, remaps node IDs and reconnects the recipient's typed inputs. The child retains the recipient's ring stage, low-pass and envelope. The source genomes and child-to-parent node mapping remain available in the Rust program.

The parent and child both follow the performance. Switching topology crossfades their outputs over 8 ms and feeds the crossfaded output to the other organism. Keeping both paths warm costs CPU throughout a note, including when the child is inaudible. Program revision 1 exposes one cross. Arbitrary graph editing inside the plugin, breeding, a population lifecycle and learning remain open work.

## Recall

Host state stores a versioned factory-program reference, topology and the three normalized controls. The program's graph files and deterministic seed ship in the plugin. Subsequent versions must retain the revision-1 graphs, operator behavior and crossover for compatibility. This contract restores a performance from its start. Mid-note phase, filter memory and envelope snapshots would require an additional format.

## Distribution

The official SDK uses the MIT license. VSTGUI has a BSD-style redistribution notice. The packaging script includes their upstream notices, bundled third-party notices and Rust dependency notices. VST brand usage follows Steinberg's trademark guidelines. This dependency decision introduces no paid service and specifies no distribution license for GENESIS itself.

[SDK and trademark terms](https://github.com/steinbergmedia/vst3sdk/tree/3cdf9ca5d1f5b1b21e0a86832aa4abe55607bd96) · [VSTGUI license](https://github.com/steinbergmedia/vstgui/blob/5db272256172557818b6158cf0bb2c4410bddb25/LICENSE)
