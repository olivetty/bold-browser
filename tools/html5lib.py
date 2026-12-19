#!/usr/bin/env python3
# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: AGPL-3.0-only
"""Runs html5lib's tokenizer tests (https://github.com/html5lib/html5lib-tests, MIT) against lector's tokenizer.
Usage: tools/html5lib.py TOKENIZER_DIR OUT_DIR. TOKENIZER_DIR is the `tokenizer` folder of html5lib-tests. Each test
runs once in each of its initial states; tokens are compared, parse errors are not. Writes OUT_DIR/cases.txt (what
lector reads), OUT_DIR/answers.txt (what it said) and OUT_DIR/failures.txt."""
import collections, glob, json, os, re, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
LECTOR = os.environ.get('LECTOR', os.path.join(HERE, '..', 'bazel-bin', 'lector_fast'))
STATES = {'Data state': 0, 'RCDATA state': 1, 'RAWTEXT state': 2, 'Script data state': 3, 'PLAINTEXT state': 4,
          'CDATA section state': 25}


def unescape(s):
    return re.sub(r'\\u([0-9A-Fa-f]{4})', lambda m: chr(int(m.group(1), 16)), s)


def utf8(s):
    # Lone surrogates of the doubly escaped tests pass through the tokenizer as their bytes.
    return s.encode('utf-8', 'surrogatepass')


def expected(test):
    fix = unescape if test.get('doubleEscaped') else (lambda s: s)
    out = []
    for tok in test['output']:
        kind = tok[0]
        if kind == 'Character':
            data = utf8(fix(tok[1]))
            if out and out[-1][0] == 'C':
                out[-1] = ('C', out[-1][1] + data)
            else:
                out.append(('C', data))
        elif kind == 'StartTag':
            attrs = tuple(sorted((utf8(fix(k)), utf8(fix(v))) for k, v in tok[2].items()))
            out.append(('S', utf8(fix(tok[1])), attrs, len(tok) > 3 and tok[3] is True))
        elif kind == 'EndTag':
            out.append(('E', utf8(fix(tok[1]))))
        elif kind == 'Comment':
            out.append(('M', utf8(fix(tok[1]))))
        elif kind == 'ProcessingInstruction':
            out.append(('P', utf8(fix(tok[1])), utf8(fix(tok[2]))))
        elif kind == 'DOCTYPE':
            name, public, system, correct = tok[1:5]
            out.append(('D', None if name is None else utf8(fix(name)), None if public is None else utf8(fix(public)),
                        None if system is None else utf8(fix(system)), not correct))
        else:
            raise ValueError(kind)
    return out


def parse(line):
    """lector's answer: `id` then tokens, as selftest.rs writes them."""
    fields = line.split(' ')
    out = []
    h = lambda x: None if x == '~' else bytes.fromhex(x)
    for f in fields[1:]:
        kind, _, rest = f.partition(':')
        parts = rest.split(':')
        if kind == 'C':
            data = h(parts[0])
            if out and out[-1][0] == 'C':
                out[-1] = ('C', out[-1][1] + data)
            else:
                out.append(('C', data))
        elif kind == 'S':
            attrs = []
            if parts[2]:
                for a in parts[2].split(','):
                    k, _, v = a.partition('=')
                    attrs.append((h(k), h(v)))
            out.append(('S', h(parts[0]), tuple(sorted(attrs)), parts[1] == '1'))
        elif kind == 'E':
            out.append(('E', h(parts[0])))
        elif kind == 'M':
            out.append(('M', h(parts[0])))
        elif kind == 'P':
            out.append(('P', h(parts[0]), h(parts[1])))
        elif kind == 'D':
            out.append(('D', h(parts[0]), h(parts[1]), h(parts[2]), parts[3] == '1'))
    return fields[0], out


def main(folder, out):
    os.makedirs(out, exist_ok=True)
    cases, want, where = [], {}, {}
    for path in sorted(glob.glob(os.path.join(folder, '*.test'))):
        data = json.load(open(path, encoding='utf-8'))
        for i, test in enumerate(data.get('tests', []) + data.get('xmlViolationTests', [])):
            if 'xmlViolationTests' in data:
                continue  # these expect the XML coercion of 13.2.9, which lector does not do
            text = unescape(test['input']) if test.get('doubleEscaped') else test['input']
            last = test.get('lastStartTag')
            for state in test.get('initialStates', ['Data state']):
                cid = f'{len(cases)}'
                cases.append(f'{cid} {STATES[state]} {utf8(last).hex() if last else "-"} {utf8(text).hex() or "-"}')
                want[cid] = expected(test)
                where[cid] = (os.path.basename(path), test['description'], state, text)
    open(os.path.join(out, 'cases.txt'), 'w').write('\n'.join(cases) + '\n')
    run = subprocess.run([LECTOR, '--tokens', os.path.join(out, 'cases.txt')], capture_output=True, text=True)
    open(os.path.join(out, 'answers.txt'), 'w').write(run.stdout)
    got = dict(parse(line) for line in run.stdout.splitlines() if line)
    passed, failed = collections.Counter(), collections.Counter()
    lines = []
    for cid, w in want.items():
        name = where[cid][0]
        if got.get(cid) == w:
            passed[name] += 1
        else:
            failed[name] += 1
            lines.append(f'{cid} {where[cid]!r}\n  want {w!r}\n  got  {got.get(cid)!r}')
    open(os.path.join(out, 'failures.txt'), 'w').write('\n'.join(lines) + '\n')
    for name in sorted(set(passed) | set(failed)):
        print(f'{name:32} {passed[name]:5} pass {failed[name]:5} fail')
    print(f'{"all":32} {sum(passed.values()):5} pass {sum(failed.values()):5} fail (runs: one per initial state)')
    return 0 if not failed else 1


if __name__ == '__main__':
    sys.exit(main(sys.argv[1], sys.argv[2]))
