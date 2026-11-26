# Synthesis system 0.3

| Stage | Current evidence |
|---|---|
| P0 | PASS for the previous two deterministic WAVs and six new operator families. |
| P1 | Linux SDK validator 47/47. Loaded-host recall and 128/257-frame renders passed. Long real-time acceptance is open. The 750-block host sweep missed 3 deadlines on Tidal Choir. The preceding 30-minute Duet result also missed deadlines. Windows/MSVC and actual Ableton are BLOCKED pending a working runner and DAW. |
| P2 | Variable populations execute typed DSP with delayed inter-organism signals. Offline reproduction measures resource energy, breeds behavioural traits and graphs, records lineage and retires organisms at capacity. Native Parent/Offspring compares a prepared graft. Free breeding and population turnover currently run through the CLI. |
| P3 | Offline rendered descriptors, MAP-Elites bins, archive reload, explicit preference memory and undo. Native archive browsing and multi-generation adoption remain open. |
| P4 | FAIL for demonstrated improvement. First held-out median coverage 10.5 learned, 13 uniform, 14 fixed. A second preregistered trial selected uniform weights and matched uniform at 12 bins against fixed at 14. Both experiments have ten independent evaluation seeds. |
| P5 | Portable edited ecosystem → VST preset → plugin → reopened project passed. Actual Renat bilateral execution and editing remain unverified. |
| P6 | Bounded typed composite registry under development. Isolated promotion of new operators, trust and version migration remain open. |
| Listening | NOT RUN. The six FLACs, MIDI scores and state files are available for listening. |

The WAV for Duet matched the previous SHA-256 b8f2da90e4c6f43e628bebc818bba1941f128f7f4406984afe23f60b91fa35b7. The edited Rift project replaces its chaos node with a PM node and changes the route weight. The SDK host measured normalized RMS difference 0.310053 and recovered the edited graph after reopening. See bank-host.log, custom-host.log, pairwise.tsv, metrics.tsv and timing.tsv.

Reproduce with Cargo test and the SDK build instructions under plugin/vst3. Run genesis-host-test BUNDLE --factory-bank NEW_DIRECTORY, then python3 plugin/vst3/tests/check-factory-bank.py NEW_DIRECTORY. Use genesis-host-test BUNDLE --compare-presets rift.vstpreset reed.vstpreset for embedded projects. The discovery and species Cargo examples run offline. See the original acceptance matrix for historical evidence.
