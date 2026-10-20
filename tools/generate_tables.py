"""Generate Python categories and the conservative fold-refusal set.

Build `cargo build --release --example fold_projection`, then run this with
Python 3.14 and --engine pointing to that executable. The JSON summary on stdout
records every difference and the output digest; no runtime Python is required
by the library or either consumer.
"""
import _sre
import argparse
import hashlib
import json
import os
from pathlib import Path
import re._casefix
import subprocess
import sys
import unicodedata

parser = argparse.ArgumentParser()
parser.add_argument('--engine', type=Path, required=True)
parser.add_argument('--output', type=Path, default=Path(__file__).resolve().parents[1] / 'src/unicode.rs')
args = parser.parse_args()
if sys.version_info[:2] != (3, 14):
    raise SystemExit('reference table generation requires Python 3.14')
flags = 0x08000000 if os.name == 'nt' else 0
data = subprocess.check_output([str(args.engine)], creationflags=flags).decode()
engine = {int(k): set(map(int, v.split(','))) for k, v in (line.split(':') for line in data.splitlines())}
groups = {}
for p in range(0x110000):
    if not 0xd800 <= p <= 0xdfff:
        groups.setdefault(_sre.unicode_tolower(p), []).append(p)
python = {}
for lower, points in groups.items():
    equivalent = set(points)
    for extra in re._casefix._EXTRA_CASES.get(lower, ()):
        equivalent.update(groups.get(extra, [extra]))
    if len(equivalent) > 1:
        for point in points:
            python[point] = equivalent
different = []
for p in range(0x110000):
    if 0xd800 <= p <= 0xdfff:
        continue
    left, right = python.get(p, {p}), engine.get(p, {p})
    if left != right:
        different.append(dict(point=p, python=sorted(left), engine=sorted(right)))
special = sorted({p for row in different for p in [row['point'], *row['python'], *row['engine']] if p > 127}
                 | {p for p, group in python.items() if p > 127 and any(q < 128 for q in group)})
blocked = set(special)
assert all((set(row['python']) - blocked) == (set(row['engine']) - blocked)
           for row in different if row['point'] not in blocked)

def ranges(test):
    result = []
    start = last = None
    for p in range(0x110000):
        if test(chr(p)):
            if start is None:
                start = p
            last = p
        elif start is not None:
            result.append((start, last))
            start = None
    if start is not None:
        result.append((start, last))
    return result

tables = {'WORD': ranges(lambda c: c == '_' or c.isalnum()), 'DIGIT': ranges(str.isdecimal), 'SPACE': ranges(str.isspace)}
lines = ['// Generated from Python 3.14 and the pinned regex engine.',
         '// Python Unicode version: ' + unicodedata.unidata_version + '.',
         'pub const SPECIAL_FOLDS: &[u32] = &[' + ','.join(hex(p) for p in special) + '];']
for name, rs in tables.items():
    lines.append('pub const ' + name + ': &[(u32,u32)] = &[' + ','.join(f'({hex(a)},{hex(b)})' for a, b in rs) + '];')
args.output.write_text('\n'.join(lines) + '\n')
subprocess.check_call(['rustfmt', '--edition', '2024', str(args.output)], creationflags=flags)
print(json.dumps(dict(python=sys.version, unicode=unicodedata.unidata_version, scalars=0x110000-2048,
    engine='regex-syntax 0.8.11 / fancy-regex 0.17.0', different=different, refused_points=special,
    category_ranges={k: len(v) for k, v in tables.items()}, table_sha256=hashlib.sha256(args.output.read_bytes()).hexdigest()), indent=1))
