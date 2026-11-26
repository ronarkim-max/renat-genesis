"""Measure reference PCM and compare RMS-normalized spectra without dependencies."""

import hashlib
import math
import struct
import sys
import wave
from pathlib import Path


def spectrum(samples, rate):
    window = [0.5 - 0.5 * math.cos(math.tau * i / (len(samples) - 1))
              for i in range(len(samples))]
    magnitudes = []
    for frequency in range(50, 4_001, 10):
        coeff = 2 * math.cos(math.tau * frequency / rate)
        previous = older = 0.0
        for sample, weight in zip(samples, window):
            current = sample * weight + coeff * previous - older
            older, previous = previous, current
        power = previous ** 2 + older ** 2 - coeff * previous * older
        magnitudes.append(math.sqrt(max(0.0, power)))
    norm = math.sqrt(sum(value ** 2 for value in magnitudes))
    return [value / norm for value in magnitudes]


def analyze(path):
    with wave.open(str(path), 'rb') as audio:
        assert (audio.getnchannels(), audio.getsampwidth()) == (2, 2)
        rate, frames = audio.getframerate(), audio.getnframes()
        pcm = audio.readframes(frames)
    assert (rate, frames) == (48_000, 48_000)
    frames_pcm = list(struct.iter_unpack('<hh', pcm))
    peak = max(abs(sample) for frame in frames_pcm for sample in frame) / 32_767
    rms = math.sqrt(sum(sample ** 2 for frame in frames_pcm for sample in frame)
                    / (2 * frames)) / 32_767
    assert 0.01 < rms < peak < 1.0
    assert all(frame == (0, 0) for frame in frames_pcm[42_000:])
    signal = [left / 32_767 for left, _ in frames_pcm[12_000:16_800]]
    signal_rms = math.sqrt(sum(sample ** 2 for sample in signal) / len(signal))
    print(f'{path} sha256={hashlib.sha256(path.read_bytes()).hexdigest()} '
          f'peak={peak:.6f} rms={rms:.6f} duration={frames / rate:.3f}s')
    return spectrum([sample / signal_rms for sample in signal], rate)


if __name__ == '__main__':
    directory = Path(sys.argv[1])
    fm, ring = (analyze(directory / f'{patch}.wav') for patch in ('fm', 'ring'))
    cosine = sum(a * b for a, b in zip(fm, ring))
    print(f'Level-matched spectral cosine similarity: {cosine:.6f} (must be < 0.90)')
    assert cosine < 0.90
