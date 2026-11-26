# Synthesis system 0.3

| Stage | Current evidence |
|---|---|
| P0 | PASS for the previous two deterministic WAVs and six new operator families. |
| P1 | Linux SDK validator 47/47. Loaded-host recall and 128/257-frame renders passed. Long real-time acceptance is open. The 750-block host sweep missed 3 deadlines on Tidal Choir. The preceding 30-minute Duet result also missed deadlines. Windows/MSVC and actual Ableton are BLOCKED pending a working runner and DAW. |
| P2 | Variable populations execute typed DSP with delayed inter-organism signals. Offline reproduction measures resource energy, breeds behavioural traits and graphs, records lineage and retires organisms at capacity. Native Parent/Offspring compares a prepared graft. The native Breed button starts a separate worker. Adopt child loads the resulting ecosystem through the component restore path. Undo restores the previous slot and graph. The CLI also exposes seed and protection settings. |
| P3 | Offline rendered descriptors, MAP-Elites bins, archive reload, explicit preference memory and undo. The editor supports a fresh generation from an adopted patch and one-step undo. Full native archive and historical branch browsing remain open. |
| P4 | FAIL for demonstrated improvement. First held-out median coverage 10.5 learned, 13 uniform, 14 fixed. A second preregistered trial selected uniform weights and matched uniform at 12 bins against fixed at 14. Both experiments have ten independent evaluation seeds. |
| P5 | Portable edited ecosystem → VST preset → plugin → reopened project passed. Actual Renat bilateral execution and editing remain unverified. |
| P6 | A bounded composite definition was expanded, rendered, hashed and reproduced before local registry approval. A forged audio hash is rejected. Isolated promotion of new operators, trust and version migration remain open. |
| Listening | NOT RUN. The six FLACs, MIDI scores and state files are available for listening. |

The WAV for Duet matched the previous SHA-256 b8f2da90e4c6f43e628bebc818bba1941f128f7f4406984afe23f60b91fa35b7. The edited Rift project replaces its chaos node with a PM node and changes the route weight. The SDK host measured normalized RMS difference 0.310053 and recovered the edited graph after reopening. See bank-host.log, custom-host.log, pairwise.tsv, metrics.tsv and timing.tsv.

Reproduce with Cargo test and the SDK build instructions under plugin/vst3. Run genesis-host-test BUNDLE --factory-bank NEW_DIRECTORY, then python3 plugin/vst3/tests/check-factory-bank.py NEW_DIRECTORY. Use genesis-host-test BUNDLE --compare-presets rift.vstpreset reed.vstpreset for embedded projects. The discovery and species Cargo examples run offline. See the original acceptance matrix for historical evidence.

## Delivered build and native tests

[Linux x86_64 ZIP](Genesis-0.3-Linux-x86_64.zip) contains a VST3 bundle and dependency notices. SHA-256 is `dca68755edbd834e7da95edf137c1aeeb191e0cce00eec8ff764c44dd65b0954`. The host loaded the extracted package for both the edited Rift and the actual Alloy offspring. Parent/offspring level-normalized RMS difference was 0.960791 with identical re-opened renders. The UI smoke used the official editorhost, selected all seven programs, bred Tidal Choir, adopted into the custom slot, then undid adoption. Post-undo pixels matched the initial Tidal Choir capture exactly. During this test an unresolved SDK MemoryStream symbol surfaced only on Adopt. Compiling the SDK's MemoryStream implementation into the plugin fixed the failure. [Adopted program](views/adopted.png) · [Reverted program](views/undo.png) · [Host comparison](generation-host.log)

Checkout files include the complete [parent](parent.json) and [child](child.json) ecosystems and their portable VST presets. For the local operator lab use `cargo run -p genesis-core --example operator_lab -- fixtures/operators/folded-sidebands.json`. Its 16,384-frame receipt is stored in operator-receipt.json. The lab accepts typed local data and rechecks measurements before registration. Production OS isolation for untrusted, externally supplied candidates is still open.

The 30-minute-equivalent Linux host rerun processed 675,000 Duet blocks at 48 kHz, 128 samples and eight held notes. It missed the 2.667 ms elapsed-time budget **3,158 times**. Calling-thread CPU time also exceeded the budget 1,465 times. P99 was 1.772 ms and p99.9 was 6.633 ms. Other tests and compilers shared the cloud machine. This is an in-memory SDK run, not a measurement of audible dropouts on a Windows audio device. The zero-miss acceptance criterion remains FAIL. [Raw measurements](soak.log)
