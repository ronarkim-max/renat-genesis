"""Check a genesis-host-test --factory-bank export using only Python stdlib."""

import argparse
import binascii
import hashlib
import math
import struct
import wave
from pathlib import Path

LEGACY_DUET_SHA256 = 'b8f2da90e4c6f43e628bebc818bba1941f128f7f4406984afe23f60b91fa35b7'


def midi_note_count(data, frames):
    header = b'MThd' + struct.pack('>IHHH', 6, 0, 1, 24000)
    assert data[:14] == header
    assert data[14:18] == b'MTrk'
    assert int.from_bytes(data[18:22], 'big') == len(data) - 22
    pos, frame, count = 22, 0, 0
    active = {}
    while pos < len(data):
        delta = 0
        for _ in range(4):
            byte = data[pos]
            pos += 1
            delta = (delta << 7) | (byte & 0x7f)
            if byte < 128:
                break
        else:
            raise ValueError('delta exceeds four bytes')
        frame += delta
        status, key, velocity = data[pos:pos + 3]
        pos += 3
        if status == 0xff:
            assert (key, velocity, pos, frame) == (0x2f, 0, len(data), frames)
            assert not any(active.values())
            return count
        assert 0 <= frame < frames and key <= 127 and velocity <= 127
        if status == 0x90:
            assert velocity > 0
            active[key] = active.get(key, 0) + 1
            count += 1
        else:
            assert status == 0x80 and active.get(key, 0) > 0
            active[key] -= 1
    raise ValueError('missing SMF end-of-track')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('directory', type=Path)
    parser.add_argument('--legacy-linux-golden', action='store_true',
                        help='require the published Linux x86-64 Duet WAV hash')
    args = parser.parse_args()
    patches = sorted(args.directory.glob('*.rgsi'))
    assert len(patches) == 7
    scores = []
    total_notes = 0
    for index, patch in enumerate(patches):
        state = patch.read_bytes()
        assert state[:8] == b'RGSI\x02\x01\x16\x00'
        assert len(state) == 188
        assert binascii.crc32(state[:-4]) == int.from_bytes(state[-4:], 'little')
        levels = struct.unpack_from('<22d', state, 8)
        assert all(math.isfinite(v) and 0 <= v <= 1 for v in levels)
        assert abs(levels[4] - index / 6) < 1e-9
        wav_path = patch.with_suffix('.wav')
        with wave.open(str(wav_path), 'rb') as audio:
            assert (audio.getframerate(), audio.getnchannels(), audio.getsampwidth()) == (48000, 2, 3)
            frames = audio.getnframes()
            assert len(audio.readframes(frames)) == frames * 6
        digest = hashlib.sha256(wav_path.read_bytes()).hexdigest()
        if index == 0 and args.legacy_linux_golden:
            assert digest == LEGACY_DUET_SHA256, 'Duet changed relative to the published demo'
        midi = patch.with_suffix('.mid').read_bytes()
        notes = midi_note_count(midi, frames)
        assert notes > 0
        scores.append(hashlib.sha256(midi).digest())
        total_notes += notes
        print(f'{patch.stem} frames={frames} notes={notes} state_bytes={len(state)} sha256={digest}')
    assert len(set(scores)) == 7
    print(f'Validated {len(scores)} distinct MIDI scores, {total_notes} notes and 7 project states.')


if __name__ == '__main__':
    main()
