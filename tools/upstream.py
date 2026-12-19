# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: AGPL-3.0-only
"""Says what has changed in what lector follows (tools/upstream.txt) since we last looked.

usage: python3 -I tools/upstream.py

For a git line it asks GitHub for the newest commit of the ref and, if it is not ours, for the files changed since
ours (GitHub's compare API), and keeps those under the paths of the line. For a draft line it asks the IETF
datatracker for the draft's revision and state. For the chrome line it asks Chrome's release dashboard for the
stable version on Linux. It downloads only these answers and runs nothing it downloads.

Exit status: 0 if nothing that concerns lector has changed, 1 if something has, 2 if a check failed.
The idea comes from pqc-rattle's tools/upstream.py (GPL-3.0); this script is written anew.
"""
import json
import os
import subprocess
import sys
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
SHOWN = 20


def fetch_json(url):
    request = urllib.request.Request(url, headers={'User-Agent': 'lector-upstream', 'Accept': 'application/json'})
    with urllib.request.urlopen(request, timeout=60) as answer:
        return json.load(answer)


def newest_commit(repository, ref):
    done = subprocess.run(['git', 'ls-remote', 'https://github.com/' + repository, ref],
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=120)
    if done.returncode != 0:
        raise RuntimeError(done.stderr.decode(errors='replace').strip()[-200:])
    words = done.stdout.decode().split()
    if not words:
        raise RuntimeError(ref + ' is gone')
    return words[0]


def under(name, paths):
    for p in paths:
        if p == '.' or name == p or name.startswith(p.rstrip('/') + '/'):
            return True
    return False


def check_git(words, paths):
    repository, ref, ours = words
    newest = newest_commit(repository, ref)
    if newest.startswith(ours):
        return None
    compare = fetch_json('https://api.github.com/repos/%s/compare/%s...%s' % (repository, ours, newest))
    if compare.get('status') not in ('ahead', 'identical'):
        return ['%s is not an ancestor of %s: the history was rewritten (%s)' % (ours, newest[:12], compare.get('status'))]
    files = [f['filename'] for f in compare.get('files', [])]
    hit = [f for f in files if under(f, paths)]
    note = []
    if len(files) >= 300:
        note = ['GitHub lists at most 300 changed files: look at the whole comparison']
    if not hit and not note:
        return None
    shown = hit[:SHOWN] + (['... and %d more' % (len(hit) - SHOWN)] if len(hit) > SHOWN else [])
    return ['https://github.com/%s/compare/%s...%s' % (repository, ours, newest[:12])] + shown + note


def check_draft(words, _):
    name, revision, state = words
    now = fetch_json('https://datatracker.ietf.org/doc/%s/doc.json' % name)
    changes = []
    if now.get('rev') != revision:
        changes.append('revision %s, we follow %s: https://author-tools.ietf.org/iddiff?url1=%s-%s&url2=%s-%s'
                       % (now.get('rev'), revision, name, revision, name, now.get('rev')))
    if now.get('state') != state:
        rfc = [h['name'] for h in now.get('rev_history', []) if h.get('name', '').startswith('rfc')]
        changes.append('state %s, was %s %s' % (now.get('state'), state, ' '.join(rfc)))
    return changes or None


def check_chrome(words, _):
    (major,) = words
    now = fetch_json('https://chromiumdash.appspot.com/fetch_releases?channel=Stable&platform=Linux&num=1')
    version = now[0]['version']
    if version.split('.')[0] != major:
        return ['stable Chrome on Linux is %s, lector looks like %s: capture the hello and headers again' % (version, major)]
    return None


def main():
    changed = failed = 0
    for line in open(os.path.join(HERE, 'upstream.txt')):
        line = line.strip()
        if not line or line.startswith('#'):
            continue
        parts = [p.split() for p in line.split(' : ')]
        kind, words = parts[0][0], parts[0][1:]
        paths = parts[1] if kind == 'git' and len(parts) > 1 else []
        here = parts[-1]
        try:
            result = {'git': check_git, 'draft': check_draft, 'chrome': check_chrome}[kind](words, paths)
        except Exception as e:
            failed += 1
            print('FAILED  %s: %s' % (' '.join(parts[0]), e))
            continue
        if result:
            changed += 1
            print('CHANGED %s  (concerns %s)' % (' '.join(parts[0]), ' '.join(here)))
            for r in result:
                print('        ' + r)
        else:
            print('same    ' + ' '.join(parts[0]))
    return 2 if failed else (1 if changed else 0)


if __name__ == '__main__':
    sys.exit(main())
