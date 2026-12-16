"""Extract CPython 3.14.4's Unicode 16.0.0 character names for `\\N{...}`.

Usage: python tools/unicode_names.py UNICODENAME_DB_H OUTPUT_DIR

UNICODENAME_DB_H must be Modules/unicodename_db.h from CPython tag v3.14.4
(git blob acc85cb0b4ef3c1bb9783f59ef304f97dbbb077c); any other input is
refused. OUTPUT_DIR receives two tables read by src/regex/names.rs:

- names_dawg.bin: the packed name graph, byte for byte.
- names_points.bin: one little-endian 24-bit code point per graph position,
  with aliases resolved and named sequences stored as FFFFFF.

The script also expands the derived Hangul, CJK unified and Tangut names and
prints the SHA-256 of all single-point names, sorted by name and written as
NAME, a tab, six uppercase hex digits and a newline.

The tables are derived from CPython and the Unicode Character Database; copies
must carry src/regex/NAMES_NOTICE.txt, src/regex/LICENSE-CPYTHON.txt and
src/regex/LICENSE-UNICODE.txt.
"""
import hashlib
import re
import sys
from pathlib import Path

SOURCE_SHA256 = "b756b8c66e7b73d4e177fa75e88c466322b158c1cbef276d5a4b5dea865c72b5"
PREFIXES = ["HANGUL SYLLABLE ", "CJK UNIFIED IDEOGRAPH-", "TANGUT IDEOGRAPH-"]
# Unicode/CPython ranges of derived names, as also written in names.rs.
DERIVED = [
    (0x3400, 0x4DBF, 1), (0x4E00, 0x9FFF, 1), (0xAC00, 0xD7A3, 0),
    (0x17000, 0x187F7, 2), (0x18D00, 0x18D08, 2), (0x20000, 0x2A6DF, 1),
    (0x2A700, 0x2B739, 1), (0x2B740, 0x2B81D, 1), (0x2B820, 0x2CEA1, 1),
    (0x2CEB0, 0x2EBE0, 1), (0x2EBF0, 0x2EE5D, 1), (0x30000, 0x3134A, 1),
    (0x31350, 0x323AF, 1),
]
LEADING = "G GG N D DD R M B BB S SS - J JJ C K T P H".split()
VOWEL = "A AE YA YAE EO E YEO YE O WA WAE OE YO U WEO WE WI YU EU YI I".split()
TRAILING = "- G GG GS N NJ NH D L LG LM LB LS LT LP LH M B BS S SS NG J C K T P H".split()


def jamo(table):
    return ["" if s == "-" else s for s in table]


def array(text, name):
    found = re.search(r"static const [\w ]+ %s\[\] = \{(.*?)\};" % name, text, re.S)
    return [int(v, 0) for v in re.findall(r"0x[0-9A-Fa-f]+|\d+", found.group(1))]


def constant(text, name):
    return int(re.search(r"static const unsigned int %s = (0x[0-9a-f]+);" % name, text).group(1), 0)


def varint(dawg, at):
    value = shift = 0
    while True:
        byte = dawg[at]
        at += 1
        value |= (byte & 0x7F) << shift
        shift += 7
        if not byte & 0x80:
            return value, at


def names(dawg):
    # Graph positions count a final node before its descendants, then edges in
    # stored order, as CPython's _lookup_dawg_packed ranks them.
    stack = [(0, b"")]
    while stack:
        node, prefix = stack.pop()
        code, at = varint(dawg, node)
        if code & 1:
            yield prefix
        edges, target, first = [], at, True
        while True:
            code, at = varint(dawg, at)
            if code == 0 and first:
                break
            first = False
            target += code >> 2
            if code & 2:
                size = 1
            else:
                size = dawg[at]
                at += 1
            edges.append((target, prefix + bytes(dawg[at:at + size])))
            at += size
            if code & 1:
                break
        stack.extend(reversed(edges))


def main(source, out):
    raw = Path(source).read_bytes()
    if hashlib.sha256(raw).hexdigest() != SOURCE_SHA256:
        sys.exit("not CPython v3.14.4 Modules/unicodename_db.h")
    text = raw.decode("ascii")
    ranges = re.search(r"derived_name_ranges\[\] = \{(.*?)\};", text, re.S).group(1)
    found = [tuple(int(v, 0) for v in row) for row in re.findall(r"\{(0x\w+), (0x\w+), (\d)\}", ranges)]
    prefixes = re.findall(r'"([A-Z -]+)"', re.search(r"derived_name_prefixes\[\] = \{(.*?)\};", text, re.S).group(1))
    if found != DERIVED or prefixes != PREFIXES:
        sys.exit("derived names differ from names.rs")
    dawg = array(text, "packed_name_dawg")
    positions = array(text, "dawg_pos_to_codepoint")
    aliases = array(text, "name_aliases")
    alias_start, alias_end = constant(text, "aliases_start"), constant(text, "aliases_end")
    seq_start, seq_end = constant(text, "named_sequences_start"), constant(text, "named_sequences_end")
    points = []
    for point in positions:
        if alias_start <= point < alias_end:
            point = aliases[point - alias_start]
        elif seq_start <= point < seq_end:
            point = 0xFFFFFF
        points.append(point)
    stored = list(names(dawg))
    if len(stored) != len(points) or len(set(stored)) != len(stored):
        sys.exit("graph positions do not match code points")
    single = {name.decode("ascii"): point for name, point in zip(stored, points) if point != 0xFFFFFF}
    leading, vowel, trailing = jamo(LEADING), jamo(VOWEL), jamo(TRAILING)
    for first, last, prefix in DERIVED:
        for point in range(first, last + 1):
            if prefix == 0:
                index = point - 0xAC00
                tail = leading[index // 588] + vowel[index % 588 // 28] + trailing[index % 28]
            else:
                tail = "%X" % point
            name = PREFIXES[prefix] + tail
            if name in single:
                sys.exit("duplicate name " + name)
            single[name] = point
    listing = "".join("%s\t%06X\n" % (name, single[name]) for name in sorted(single))
    out = Path(out)
    (out / "names_dawg.bin").write_bytes(bytes(dawg))
    (out / "names_points.bin").write_bytes(b"".join(p.to_bytes(3, "little") for p in points))
    print("names", len(single), hashlib.sha256(listing.encode("ascii")).hexdigest())
    for name in ("names_dawg.bin", "names_points.bin"):
        print(name, hashlib.sha256((out / name).read_bytes()).hexdigest())


if __name__ == "__main__":
    main(*sys.argv[1:])
