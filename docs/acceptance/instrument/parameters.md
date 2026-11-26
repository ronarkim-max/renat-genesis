# Host parameter and project-state contract

Both VST3 class IDs are the IDs published with Duet. Processor/controller communication uses these stable parameter IDs. The processor exposes one note channel and stereo f32 output. Continuous DAW automation follows VST3 piecewise-linear queues in sample time. Menu selections switch at their event offsets. A program switch and topology transition are smoothed by the sound engine. The processor reports a fixed 13.1-second upper bound on release and effect tails, including imported envelopes.

| ID | Host parameter | Normalized default | Host display or selection |
|---:|---|---:|---|
| 0 | Species Blend | .40 | 0–100% |
| 1 | Coupling | .32 | 0–100% |
| 2 | Output | .75 | 0–100%, unity at 75% |
| 3 | Topology | 0 | Parent, Offspring |
| 4 | Program | 0 | See factory bank below |
| 5 | Shape | .5 | 0–100%, program-specific |
| 6 | Attack | .5 | 0–100% |
| 7 | Decay | .5 | 0–100% |
| 8 | Sustain | .5 | 0–100% |
| 9 | Release | .5 | 0–100% |
| 10 | Cutoff | .5 | 0–100% |
| 11 | Resonance | .5 | 0–100% |
| 12 | Motion Rate | .5 | 0–100% |
| 13 | Motion Depth | .5 | 0–100% |
| 14 | Drive | .5 | 0–100% |
| 15 | Space | .5 | 0–100% |
| 16 | Route Source | 0 | LFO, Velocity, Amp Envelope, Ecosystem |
| 17 | Route Target | 0 | Colour, Coupling, Filter, Stereo |
| 18 | Route Amount | .5 | −100% to +100% |
| 19 | Tune | .5 | −12 to +12 semitones |
| 20 | Performance Bend | .5 | −2 to +2 semitones, also mapped from MIDI pitch bend |
| 21 | Glide | 0 | 0–100% |

Legacy channel-mode assignments retain their internal IDs. All Notes Off (CC123) maps to 65536, All Sounds Off (CC120) to 65537 and sustain (CC64) to 65538. Pedal state and playing voices are transient.

## Embedded factory bank, revision 1

| Ordinal | Program | Normalized host value |
|---:|---|---|
| 0 | Duet | 0 |
| 1 | Alloy Strike | 1/6 |
| 2 | Grain Veil | 2/6 |
| 3 | Rift Bass | 3/6 |
| 4 | Feedback Bloom | 4/6 |
| 5 | Prism Lead | 5/6 |
| 6 | Tidal Choir | 1 |

Ordinal indices and their DSP definitions belong to the bank revision. An engine update that changes the sound of a saved program requires preservation of the old bank and explicit version handling.

## State stream

Version 2 writes exactly 188 bytes. The first eight bytes are the ASCII magic `RGSI`, format version 2, bank revision 1, parameter count 22 and zero reserved byte. The next 176 bytes are IEEE 754 binary64 values in parameter-ID order, little-endian. The final four bytes are a little-endian IEEE CRC-32 over the preceding 184 bytes. All normalized values must be finite and inside [0, 1]. A menu value must equal the binary64 result of dividing its ordinal by its step count. The processor and controller validate the entire payload before adopting any value.

The original 16-byte `RGSI` v1 stream still loads. The decoder restores its three one-ppm controls and topology bit, selects Duet, and initializes the additional controls to their documented defaults. In either version the factory bank comes from the plug-in binary. Recall reproduces a performance from its start. Per-voice phases, held keys, filter memories and effect tails are performance state and are cleared on a transport discontinuity.

## Edited ecosystems

Version 3 embeds a custom ecosystem and installs it in ordinal 1. The host program browser displays that slot as **Custom**. Duet and the other five factory slots are still selectable. Saving from any slot preserves both the currently selected program and the edited ecosystem.

The v3 header is ASCII `RGSI`, format 3 as little-endian u16, bank revision 1 as little-endian u16, and JSON byte count as little-endian u32. Next come the same 22 normalized binary64 values, then the original JSON bytes, then a little-endian IEEE CRC-32 covering every preceding byte. The allowed JSON size is 1 byte to 1 MiB. Factory-only instances continue to save in v2.

The UI validates the state and prepares the replacement Rust engine before publishing its project. An active processor takes a prepared engine at the next block boundary, drops held notes and tails, and returns its old engine for non-RT destruction. A second restore can supersede a pending one. Sample-rate changes rebuild the embedded ecosystem at the host's new rate. Invalid JSON, graph validation errors, unsupported versions and checksum failures preserve the previous project. This is a whole-preset recall; live topology automation within a preset retains its own crossfade.
