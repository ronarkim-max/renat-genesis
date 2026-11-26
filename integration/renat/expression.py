"""Exchange the mono, constant-pitch oscillator subset with Renat expression voices.

The .expr file is ordinary editable Renat source. Node labels retain GENESIS IDs.
Inputs are Hertz through x, seconds through t, and no global assets are required.
"""
import argparse
import json
from pathlib import Path
import re
import subprocess
import tempfile

NODE = r'n(\d+)'
NUMBER = r'([0-9]+(?:\.[0-9]+)?(?:[eE][+-]?\d+)?)'
FORMS = {
    'pitch': ('x', 'x', (), None),
    'sine': ('sin(2*pi*t*min(n{0}*{p},0.49/dt))',
             rf'sin\(2\*pi\*t\*min\({NODE}\*{NUMBER},0\.49/dt\)\)', (1,), 'ratio'),
    'phase_mod': ('sin(2*pi*t*min(n{0},0.49/dt)+n{1}*{p})',
             rf'sin\(2\*pi\*t\*min\({NODE},0\.49/dt\)\+{NODE}\*{NUMBER}\)',(1,2),'radians'),
    'gain': ('n{0}*{p}', rf'{NODE}\*{NUMBER}', (1,), 'linear'),
    'ring': ('n{0}*n{1}', rf'{NODE}\*{NODE}', (1,2), None),
    'mix': ('(n{0}+n{1})*0.5', rf'\({NODE}\+{NODE}\)\*0\.5', (1,2), None),
    'add': ('n{0}+n{1}', rf'{NODE}\+{NODE}', (1,2), None),
}


def to_expr(genome):
    graph = genome['graph']
    if graph['stereo'][0] != graph['stereo'][1]:
        raise ValueError('the Renat expression voice has one output')
    pending = dict(sorted((n['id'], n['operator']) for n in graph['nodes']))
    emitted, lines = set(), []
    while pending:
        for i, op in list(pending.items()):
            inputs = [e['from'] for e in sorted(graph['edges'], key=lambda e: e['input']) if e['to'] == i]
            if set(inputs) - emitted:
                continue
            if op['op'] not in FORMS:
                raise ValueError(f"unsupported Renat operator at n{i}: {op['op']}")
            form, _, _, field = FORMS[op['op']]
            lines.append(f'n{i}=' + form.format(*inputs, p=op.get(field)) + ';')
            emitted.add(i)
            del pending[i]
            break
        else:
            raise ValueError('cycle or missing source')
    return '\n'.join(lines + [f"n{graph['stereo'][0]}"]) + '\n'


def to_genome(source, name):
    statements = [''.join(s.split()) for s in source.split(';')]
    out = re.fullmatch(NODE, statements.pop())
    if not out:
        raise ValueError('expected a node output')
    nodes, edges, seen = [], [], set()
    for line in statements:
        label, expression = line.split('=',1)
        binding = re.fullmatch(NODE, label)
        if not binding:
            raise ValueError('unsupported node label')
        target = int(binding[1])
        for op, (_, pattern, slots, field) in FORMS.items():
            m = re.fullmatch(pattern, expression)
            if m:
                operator = {'op':op}
                if field:
                    operator[field] = float(m[len(slots)+1])
                for port, group in enumerate(slots):
                    upstream = int(m[group])
                    if upstream not in seen:
                        raise ValueError('stateful or forward reference is outside the exchange subset')
                    edges.append({'from':upstream,'to':target,'input':port})
                nodes.append({'id':target,'version':1,'operator':operator})
                seen.add(target)
                break
        else:
            raise ValueError(f'unsupported expression at {label}')
    return {'schema_version':1,'id':name,'graph':{'nodes':nodes,'edges':edges,'stereo':[int(out[1])]*2}}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('action', choices=['export','import'])
    parser.add_argument('source',type=Path)
    parser.add_argument('destination',type=Path)
    parser.add_argument('--cli',default='target/release/genesis-cli')
    parser.add_argument('--id',default='renat.expression')
    args = parser.parse_args()
    if args.source.stat().st_size > 1048576:
        parser.error('source exceeds 1 MiB')
    if args.action == 'export':
        subprocess.run([args.cli,'validate',args.source],check=True)
        result = to_expr(json.loads(args.source.read_text()))
        if len(result)>2000 or result.count(';')>8:
            parser.error('expression exceeds the target text or named-state budget')
    else:
        result = json.dumps(to_genome(args.source.read_text(),args.id),indent=2)+'\n'
        with tempfile.NamedTemporaryFile(suffix='.json',mode='w') as f:
            f.write(result); f.flush()
            subprocess.run([args.cli,'validate',f.name],check=True)
    with args.destination.open('x') as f:
        f.write(result)


if __name__=='__main__':
    main()
