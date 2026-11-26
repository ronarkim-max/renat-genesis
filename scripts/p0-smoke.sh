#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

mkdir -p "$PWD/artifacts"
output=${1:-$(mktemp -d "$PWD/artifacts/p0.XXXXXXXX")}
mkdir -p "$output"
for patch in fm ring; do
    cargo run --release --locked -q -p genesis-cli -- validate "fixtures/genomes/$patch.json"
    cargo run --release --locked -q -p genesis-cli -- render \
        --genome "fixtures/genomes/$patch.json" --events fixtures/events/chord.json \
        --seed 42 --sample-rate 48000 --out "$output/$patch.wav"
done
python3 scripts/check-p0-audio.py "$output"
