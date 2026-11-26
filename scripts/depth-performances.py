"""Render three authored performances and their feature-route ablations through VST3."""
import argparse
import array
import copy
import csv
import hashlib
import json
import math
import wave
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

RATE = 48000
BEAT = RATE // 2
PIECES = ('copper-relay', 'fallow-light', 'split-current')


def run(args, **kwargs):
    return subprocess.run([str(arg) for arg in args], check=True, **kwargs)


def vlq(value):
    groups = [value & 127]
    while value >= 128:
        value >>= 7
        groups.append(128 | (value & 127))
    return bytes(reversed(groups))


class Performance:
    """One MIDI channel. Pitches are paired with note-offs in the generated SMF."""
    def __init__(self, title, sections, end):
        self.events = [(0, b'\xff\x03' + vlq(len(title)) + title.encode('ascii')),
                       (0, b'\xff\x51\x03\x07\xa1\x20')]
        self.sections = sections
        for beat, label in sections:
            marker = label.encode('ascii')
            self.events.append((round(BEAT * beat), b'\xff\x06' + vlq(len(marker)) + marker))
        self.end = round(end * BEAT)

    def note(self, beat, duration, key, velocity):
        start = round(BEAT * beat) + 37
        self.events += [(start, bytes((0x90, key, velocity))),
                        (start + round(BEAT * duration), bytes((0x80, key, 0)))]

    def bend(self, beat, wheel):
        self.events.append((round(BEAT * beat), bytes((0xe0, wheel & 127, wheel >> 7))))

    def pedal(self, beat, down):
        self.events.append((round(BEAT * beat), bytes((0xb0, 64, 127 if down else 0))))

    def save(self, path):
        track = bytearray()
        previous = 0
        live = set()
        for frame, event in sorted(self.events, key=lambda row: row[0]):
            if event[0] == 0x90:
                assert event[1] not in live
                live.add(event[1])
            elif event[0] == 0x80:
                live.remove(event[1])
            track.extend(vlq(frame - previous) + event)
            previous = frame
        assert not live and self.end > previous
        track.extend(vlq(self.end - previous) + b'\xff\x2f\x00')
        path.write_bytes(b'MThd' + struct.pack('>IHHH', 6, 0, 1, 24000)
                         + b'MTrk' + struct.pack('>I', len(track)) + track)


def copper():
    s = Performance('Copper Relay', [(0, 'Taps'), (10, 'Ratchet'), (20, 'After-ring')], 35)
    for bar in range(2):
        for t, note, vel in [(0, 43, 112), (1.5, 62, 82), (3, 67, 100), (4.25, 74, 53)]:
            s.note(5*bar + t, .18, note + (bar*2 if note < 50 else 0), vel)
    for i in range(30):
        subdivision = 10 + i/3 + (.018 if i % 3 == 2 else 0)
        s.note(subdivision, .11 if i % 3 else .24, (48,74,69,55,81)[i % 5],
               (117,52,80,95,58,69)[i % 6])
    s.pedal(20, True)
    for i, key in enumerate([43, 55, 62, 66, 74]):
        s.note(20 + i*.60, .45, key, 101 - 7*i)
    s.pedal(24.5, False)
    s.note(26, 1.4, 55, 84)
    s.bend(26.5, 11600)
    s.bend(28, 8192)
    return s


def fallow():
    s = Performance('Fallow Light', [(0, 'Low veil'), (8, 'Open fifths'), (16, 'Recede')], 33)
    for offset, pitches in [(0, (45,52,62)), (8, (43,50,59,66)), (16, (47,54,62,69))]:
        for voice, key in enumerate(pitches):
            delay = voice * (.47 if offset == 8 else .73)
            s.note(offset + delay, 6.65 - delay, key, 68 + ((13 * voice + offset) % 28))
    s.pedal(10, True)
    s.pedal(15.5, False)
    for idx, value in enumerate([8192, 8560, 8890, 9010, 8820, 8500, 8192]):
        s.bend(17.25 + .5*idx, value)
    s.note(23, 2.8, 59, 48)
    return s


def split_current():
    s = Performance('Split Current', [(0, 'Undertow'), (8, 'Fracture'), (16, 'Confluence')], 31)
    for start, intervals in [(0, (0, 0, 7, 10)), (4, (0, 12, 3, -2))]:
        for i, interval in enumerate(intervals):
            s.note(start + [0, 1.5, 2.25, 3.25][i], [.87, .24, .56, .32][i],
                   38 + interval, 107 - 9 * (i % 3))
    for i, key in enumerate((74, 77, 81, 79, 72, 69, 76, 74, 81, 86, 79, 76)):
        s.note(8 + i * .625, .42, key, 76 + 10*(i % 4))
    for i, key in enumerate((38, 41, 36, 43)):
        s.note(16 + i*2, 1.3, key, 98)
        s.note(16.5 + i*2, .68, (74, 79, 72, 81)[i], 74 + 4*i)
    for beat, wheel in [(9.25, 10800), (9.5, 8192), (14.3, 6330),
                        (15.2, 8192), (22.5, 9300), (23.4, 8192)]:
        s.bend(beat, wheel)
    return s


def feature(source, target, name, depth, milliseconds):
    return dict(zip(('from', 'to', 'feature', 'depth', 'response_ms'),
                    (source, target, name, depth, milliseconds)))


def patches(cli):
    def export(index):
        return json.loads(run([cli, 'patch', 'export', index], capture_output=True).stdout)

    metal = export(1)
    metal.update(name='Copper Relay', seed=15791011, cutoff_hz=7020, space=.22)
    metal['feature_routes'] = [feature(0, 1, 'transient', .97, 2.5)]
    grain = export(2)
    grain.update(name='Fallow Light', seed=2236411, cutoff_hz=3850, motion_hz=.17, space=.38)
    grain['behavior'] = [
        dict(uptake=.83, upkeep=.19, symbiosis=.73, competition=.23),
        dict(uptake=.46, upkeep=.61, symbiosis=.57, competition=.79),
    ]
    grain['feature_routes'] = [feature(0, 1, 'resource', -.92, 450),
                               feature(1, 0, 'resource', .86, 630)]
    bass = export(3)
    prism = export(5)
    bass['organisms'][1] = prism['organisms'][0]
    # Preserve the spectral donor's carrier endpoint when it becomes the recipient.
    bass['recipient'] = dict(organism=1, node=prism['donor']['node'])
    bass.update(name='Split Current', seed=8852941, cutoff_hz=4640, drive=1.4, space=.18)
    bass['feature_routes'] = [feature(0, 1, 'brightness', .94, 12),
                              feature(1, 0, 'transient', -.72, 8)]
    return zip((metal, grain, bass), (copper(), fallow(), split_current()))


def reed_source(path):
    # An original 260 ms A3 exciter: a narrow pulse of breath and three detuned
    # partials. Keep its WAV beside the preset so the source can be edited.
    sample_rate = 24000
    pcm = bytearray()
    phase = 0.
    noise = 18734
    previous = 0.
    for i in range(round(.260 * sample_rate)):
        t = i / sample_rate
        phase += 2 * math.pi * 220 * (1 + .018 * math.exp(-35 * t)) / sample_rate
        noise = (1664525 * noise + 1013904223) & 0xffffffff
        previous += .21 * ((noise / 2147483648 - 1) - previous)
        attack = min(1., i / (.018 * sample_rate))
        tail = min(1., (.260 - t) / .032)
        signal = (.39 * math.sin(phase) + .16 * math.sin(2.006 * phase + .31)
                  + .10 * math.sin(3.013 * phase) + .23 * previous)
        pcm.extend(struct.pack('<h', round(32767 * signal * attack * tail * math.exp(-2.6 * t))))
    with wave.open(str(path), 'wb') as wav:
        wav.setparams((1, 2, sample_rate, 0, 'NONE', 'not compressed'))
        wav.writeframes(pcm)


def decode(path):
    out = run(['ffmpeg', '-v', 'error', '-i', path, '-f', 'f32le', '-'], capture_output=True)
    samples = array.array('f')
    samples.frombytes(out.stdout)
    if sys.byteorder != 'little':
        samples.byteswap()
    return samples


def rms(samples):
    return math.sqrt(sum(x*x for x in samples)/len(samples))


def export_flac(source, dest, gain=1.):
    run(['ffmpeg', '-nostdin', '-n', '-v', 'error', '-i', source,
         '-af', f'volume={gain:.17g}:precision=double', '-sample_fmt', 's32',
         '-c:a', 'flac', '-compression_level', '8', dest])


def measure_sections(score, wet, dry):
    result = []
    ends = [round(beat * BEAT) for beat, _ in score.sections[1:]] + [score.end]
    for (start, name), end in zip(score.sections, ends):
        a = wet[2*round(start * BEAT):2*end]
        b = dry[2*round(start * BEAT):2*end]
        difference = math.sqrt(sum((x-y)**2 for x, y in zip(a,b))/len(a))
        power = sum(x*x for x in a)
        base_power = sum(x*x for x in b)
        # RMS first difference / RMS of sample: channel-wise high-frequency activity.
        high = math.sqrt(sum((a[i]-a[i-2])**2 for i in range(2,len(a))) / power)
        base_high = math.sqrt(sum((b[i]-b[i-2])**2 for i in range(2,len(b))) / base_power)
        result.append(dict(section=name, start_seconds=start/2, end_seconds=end/RATE,
                           matched_difference_rms=difference, routed_difference_ratio=high, baseline_difference_ratio=base_high))
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ['cli', 'host', 'bundle', 'out']:
        parser.add_argument('--' + key, required=True, type=Path)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    summary = []
    with tempfile.TemporaryDirectory() as work:
        work = Path(work)
        for stem, (patch, score) in zip(PIECES, patches(args.cli.resolve())):
            target = args.out / stem
            target.mkdir()
            midi = target / (stem + '.mid')
            score.save(midi)
            if stem == 'fallow-light':
                source = target / 'reed-source.wav'
                reed_source(source)
                before, after = work / 'generated.json', work / 'with-reed.json'
                before.write_text(json.dumps(patch))
                run([args.cli.resolve(), 'sample-import', before, 0, 4, source, 57, after])
                patch = json.loads(after.read_text())
            provenance = {
                'copper-relay': {'factory_sources': ['Alloy Strike'], 'edits': ['transient-to-feedback route', 'cutoff', 'space', 'seed']},
                'fallow-light': {'factory_sources': ['Grain Veil'], 'edits': ['original embedded reed-source.wav in organism 0 node 4 (A3)', 'resource traits and reciprocal timbre routes', 'cutoff', 'motion rate', 'space', 'seed']},
                'split-current': {'factory_sources': ['Rift Bass', 'Prism Lead'], 'edits': ['replace organism 1 with Prism Lead organism 0', 'connect donor as recipient', 'reciprocal audio-feature routes', 'cutoff', 'drive', 'space', 'seed']},
            }
            ancestry = dict(method='human-authored factory derivatives', seed=patch['seed'],
                            genome_ids=[o['genome']['id'] for o in patch['organisms']], **provenance[stem])
            (target / 'ancestry.json').write_text(json.dumps(ancestry, indent=2)+'\n')
            for version in ('on', 'off'):
                manifest = copy.deepcopy(patch)
                if version == 'off':
                    manifest['feature_routes'] = []
                spec = target / (version+'.json')
                spec.write_text(json.dumps(manifest, indent=2)+'\n')
                preset = target / (version+'.vstpreset')
                run([args.cli.resolve(), 'preset', 'pack', spec, preset])
                wav = work / (stem + '-' + version + '.wav')
                result = run([args.host.resolve(), args.bundle.resolve(), '--performance', preset, midi, wav],
                             capture_output=True, text=True)
                print(stem, version, result.stdout.strip(), flush=True)
            wet_wave, dry_wave = (work / (stem + '-' + mode + '.wav') for mode in ('on','off'))
            wet, dry = decode(wet_wave), decode(dry_wave)
            gain = rms(wet) / rms(dry)
            if gain * max(abs(x) for x in dry) >= 1.:
                raise RuntimeError('level matching would clip')
            export_flac(wet_wave, target / (stem + '.flac'))
            export_flac(dry_wave, target / 'baseline-matched.flac', gain)
            actual_wet = decode(target / (stem + '.flac'))
            actual_base = decode(target / 'baseline-matched.flac')
            if abs(20*math.log10(rms(actual_wet)/rms(actual_base))) > .001:
                raise RuntimeError('exported FLAC pair differs by more than 0.001 dB RMS')
            section_data = measure_sections(score, actual_wet, actual_base)
            difference = math.sqrt(sum((x-y)**2 for x,y in zip(actual_wet,actual_base))/len(actual_wet))
            if difference < 1e-5:
                raise RuntimeError(stem + ' feature route produced negligible signal change')
            for row in section_data:
                summary.append(dict(piece=stem, ab_rms_gain=gain, **row))
    with (args.out/'sections.tsv').open('w', newline='') as f:
        writer=csv.DictWriter(f, fieldnames=summary[0], delimiter='\t',lineterminator='\n')
        writer.writeheader()
        writer.writerows(summary)
    files = sorted(args.out.glob('*/*')) + [args.out/'sections.tsv']
    (args.out/'SHA256SUMS').write_text(''.join(
        f'{hashlib.sha256(f.read_bytes()).hexdigest()}  {f.relative_to(args.out).as_posix()}\n'
        for f in files))


if __name__ == '__main__':
    main()
