#!/usr/bin/env python3
# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: AGPL-3.0-only
"""Writes src/html_tables.rt, the tables of lector's HTML tokenizer (src/tokenizer.rt).
Usage: tools/html_tables.py ENTITIES_JSON. ENTITIES_JSON is the standard's list of named character references,
https://html.spec.whatwg.org/entities.json (13.5 of the HTML standard)."""
import json, os, sys

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, '..', 'src', 'html_tables.rt')

# Byte classes: the tokenizer copies a run of bytes until one whose class meets the state's stop set.
CLASSES = [
    ('LT', b'<'), ('AMP', b'&'), ('NUL', b'\0'), ('WS', b'\t\n\x0c '), ('SLASH', b'/'), ('GT', b'>'),
    ('DQ', b'"'), ('SQ', b"'"), ('DASH', b'-'), ('EQ', b'='), ('RB', b']'), ('QM', b'?'),
]
# The C1 controls that a numeric reference maps elsewhere (13.2.5.84, the table after "control-character-reference").
C1 = {0x80: 0x20AC, 0x82: 0x201A, 0x83: 0x0192, 0x84: 0x201E, 0x85: 0x2026, 0x86: 0x2020, 0x87: 0x2021, 0x88: 0x02C6,
      0x89: 0x2030, 0x8A: 0x0160, 0x8B: 0x2039, 0x8C: 0x0152, 0x8E: 0x017D, 0x91: 0x2018, 0x92: 0x2019, 0x93: 0x201C,
      0x94: 0x201D, 0x95: 0x2022, 0x96: 0x2013, 0x97: 0x2014, 0x98: 0x02DC, 0x99: 0x2122, 0x9A: 0x0161, 0x9B: 0x203A,
      0x9C: 0x0153, 0x9E: 0x017E, 0x9F: 0x0178}


def rows(values, per=24):
    values = list(values)
    return '\n'.join('    ' + ', '.join(str(v) for v in values[i:i + per]) + ',' for i in range(0, len(values), per))


def table(name, kind, values, doc):
    values = list(values)
    return f'/// {doc}\npub static {name}: [{kind}; {len(values)}] = [\n{rows(values)}\n];\n'


def main(path):
    refs = json.load(open(path, encoding='utf-8'))
    full = sorted(k[1:-1].encode() for k in refs if k.endswith(';'))
    legacy = sorted(k[1:].encode() for k in refs if not k.endswith(';'))
    assert len(full) + len(legacy) == len(refs) and len(full) < 65536
    index = {n: i for i, n in enumerate(full)}
    names, starts, points = bytearray(), [], []
    for n in full:
        starts.append(len(names))
        names += n
        cps = refs['&' + n.decode() + ';']['codepoints']
        assert 1 <= len(cps) <= 2
        points += cps + [0] * (2 - len(cps))
    starts.append(len(names))
    lnames, lstarts, lindex = bytearray(), [], []
    for n in legacy:
        assert refs['&' + n.decode()]['codepoints'] == refs['&' + n.decode() + ';']['codepoints']
        lstarts.append(len(lnames))
        lnames += n
        lindex.append(index[n])
    lstarts.append(len(lnames))
    assert len(names) < 65536 and max(len(n) for n in full) <= 31 and max(len(n) for n in legacy) <= 6

    out = ['// Copyright 2026 olivetty (https://github.com/olivetty)', '// SPDX-License-Identifier: AGPL-3.0-only', '',
           '//! The tables of the HTML tokenizer (src/tokenizer.rt). Written by tools/html_tables.py from the standard\'s',
           '//! https://html.spec.whatwg.org/entities.json: do not edit by hand.', '']
    for bit, (name, _) in enumerate(CLASSES):
        out.append(f'pub const {name}: u16 = {1 << bit};')
    out.append('')
    cls = [sum(1 << bit for bit, (_, chars) in enumerate(CLASSES) if b in chars) for b in range(256)]
    out.append(table('CLASS', 'u16', cls, 'The classes of each byte, as the constants above.'))
    out.append(table('C1', 'u32', [C1.get(0x80 + i, 0) for i in range(32)],
                     'What a numeric reference to 0x80 + i becomes; 0 where it stays.'))
    out.append(table('NAMES', 'u8', names, f'The {len(full)} names that end in `;`, without it, sorted and joined.'))
    out.append(table('STARTS', 'u16', starts, 'Where each of NAMES starts, and then where the last one ends.'))
    out.append(table('POINTS', 'u32', points, 'The code points of each name: two each, the second 0 if it has one.'))
    out.append(table('LEGACY', 'u8', lnames,
                     f'The {len(legacy)} names that may also come without `;` (all of them are in NAMES too).'))
    out.append(table('LEGACY_STARTS', 'u16', lstarts, 'Where each of LEGACY starts, and then where the last one ends.'))
    out.append(table('LEGACY_INDEX', 'u16', lindex, 'The place of each of LEGACY in NAMES.'))
    open(OUT, 'w').write('\n'.join(out))
    print(f'{OUT}: {len(full)} names with ;, {len(legacy)} without, {len(names)} bytes of names')


if __name__ == '__main__':
    main(sys.argv[1])
