#!/usr/bin/env python3
# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: AGPL-3.0-only
"""Runs the HTML tree construction tests of web-platform-tests (html/syntax/parsing/*.dat, the format of
html5lib-tests) through `lector --tree`, and compares each tree.
Usage: tools/wpt_tree.py DAT_DIR OUT_DIR [NAME...]   (LECTOR names the binary, default bazel-bin/lector_fast)
Writes OUT_DIR/cases.txt, OUT_DIR/answers.txt and OUT_DIR/failures.txt, and prints the passes of each file.
Cases marked #script-on run with scripting on; all others with it off, as lector runs no script."""
import glob, os, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
LECTOR = os.environ.get('LECTOR', os.path.join(HERE, '..', 'bazel-bin', 'lector_fast'))


def tests(path):
    """The tests of one .dat file, read as html5lib's TestData reads them: a line starting with # is a heading, #data
    starts a test, and each section loses its last newline."""
    out, cur, key = [], None, None
    for line in open(path, 'rb').read().splitlines(keepends=True):
        if line.startswith(b'#'):
            heading = line[1:].strip().decode()
            if heading == 'data' and cur is not None:
                out.append(cur)
                cur = None
            if cur is None:
                cur = {}
            key = heading
            cur[key] = b''
        elif key is not None:
            cur[key] += line
    if cur is not None:
        out.append(cur)
    for t in out:
        for k, v in t.items():
            if v.endswith(b'\n'):
                t[k] = v[:-1]
    return out


def main(dat_dir, out_dir, names):
    os.makedirs(out_dir, exist_ok=True)
    cases, expected = [], {}
    files = sorted(glob.glob(os.path.join(dat_dir, '*.dat')))
    for path in files:
        name = os.path.basename(path)[:-4]
        if names and name not in names:
            continue
        for i, t in enumerate(tests(path)):
            if 'document' not in t:
                continue
            cid = f'{name}:{i}'
            scripting = '1' if 'script-on' in t else '0'
            context = t.get('document-fragment', b'').strip()
            cases.append(f'{cid} {scripting} {context.hex() or "-"} {t["data"].hex() or "-"}')
            expected[cid] = (t['data'], context, scripting, t['document'].decode('utf-8', 'replace'))
    open(os.path.join(out_dir, 'cases.txt'), 'w').write('\n'.join(cases) + '\n')
    run = subprocess.run([LECTOR, '--tree', os.path.join(out_dir, 'cases.txt')], capture_output=True, timeout=600)
    answers = run.stdout.decode('utf-8', 'replace')
    open(os.path.join(out_dir, 'answers.txt'), 'w').write(answers)
    got, cid = {}, None
    for line in answers.split('\n'):
        if line.startswith('#case '):
            cid = line[6:]
            got[cid] = []
        elif cid is not None:
            got[cid].append(line)
    per, fails = {}, []
    for cid, (data, context, scripting, want) in expected.items():
        mine = '\n'.join(got.get(cid, [])).rstrip('\n')
        ok = mine == want.rstrip('\n')
        f = cid.split(':')[0]
        p = per.setdefault(f, [0, 0])
        p[0 if ok else 1] += 1
        if not ok:
            fails.append(f'== {cid} scripting={scripting} context={context.decode()}\n{data.decode("utf-8", "replace")}'
                         f'\n-- want\n{want}\n-- got\n{mine}\n')
    open(os.path.join(out_dir, 'failures.txt'), 'w').write('\n'.join(fails))
    total = [0, 0]
    for f, (ok, bad) in sorted(per.items()):
        print(f'{f:<40} {ok:5} pass {bad:5} fail')
        total[0] += ok
        total[1] += bad
    print(f'{"all":<40} {total[0]:5} pass {total[1]:5} fail')
    if run.returncode != 0:
        print(f'lector exited with {run.returncode}: {run.stderr.decode("utf-8", "replace")[-500:]}')
    return total[1] == 0


if __name__ == '__main__':
    if len(sys.argv) < 3:
        print(__doc__)
        sys.exit(2)
    sys.exit(0 if main(sys.argv[1], sys.argv[2], sys.argv[3:]) else 1)
