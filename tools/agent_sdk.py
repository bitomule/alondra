#!/usr/bin/env python3
"""`make agent-sdk [VERSION=x]`: raise the Agent SDK everywhere the checkout names its version."""
# implements: pinned-tools
import json
import pathlib
import re
import subprocess
import sys
import urllib.request

ROOT = pathlib.Path(__file__).absolute().parents[1]
PACKAGE = '@anthropic-ai/claude-agent-sdk'
REGISTRY = f'https://registry.npmjs.org/{PACKAGE}'
MANIFEST = 'agent-host/package.json'
NOTICES_TOOL = 'tools/third_party_notices.py'
GENERATED = {'agent-host/pnpm-lock.yaml', 'THIRD_PARTY_NOTICES.md'}
VERSION = re.compile(r'\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?')


class Failure(Exception):
    pass


def fetch_packument():
    request = urllib.request.Request(REGISTRY, headers={'User-Agent': 'alondra-agent-sdk', 'Accept': 'application/vnd.npm.install-v1+json'})
    with urllib.request.urlopen(request, timeout=60) as response:
        return json.load(response)


def tracked_files(root):
    listed = subprocess.run(['git', 'ls-files', '-z'], cwd=root, check=True, capture_output=True, text=True).stdout
    return [name for name in listed.split('\0') if name]


def update_lock(root):
    subprocess.run(['bazelisk', 'run', '@host_pnpm//:pnpm', '--', '--dir', str(root / 'agent-host'), 'install', '--lockfile-only'], cwd=root, check=True)


def notices(root, mode):
    subprocess.run([sys.executable, str(root / NOTICES_TOOL), mode], cwd=root, check=True)


def attempt(what, step, *args):
    try:
        return step(*args)
    except Exception as error:
        raise Failure(f'{what}: {error}') from error


def release(version):
    return tuple(int(part) for part in version.split('-')[0].split('.')), '-' not in version


def target_version(current, wanted, packument):
    if wanted:
        if wanted not in packument['versions']:
            raise Failure(f'the Agent SDK {wanted} is not published')
        return wanted
    newest = packument['dist-tags']['latest']
    return current if release(current) >= release(newest) else newest


def rename(path, old, new):
    try:
        text = path.read_bytes().decode()
    except UnicodeDecodeError:
        return
    renamed = re.sub(rf'(?<![\d.]){re.escape(old)}(?![\w-]|\.\d)', new, text)
    if renamed != text:
        path.write_bytes(renamed.encode())


def raise_sdk(root, wanted, registry, tracked, lock, notices):
    current = json.loads((root / MANIFEST).read_text())['dependencies'][PACKAGE]
    if wanted and not VERSION.fullmatch(wanted):
        raise Failure(f'{wanted!r} is not a version')
    if wanted != current:
        packument = attempt('the npm registry did not answer', registry)
        new = target_version(current, wanted, packument)
    if wanted == current or new == current:
        print(f'Agent SDK {current} is already ' + ('the version asked for' if wanted else 'the newest'))
        return

    files = [name for name in attempt('git could not list the files', tracked, root)
             if (root / name).is_file() and not (root / name).is_symlink()]
    before = {name: (root / name).read_bytes() for name in files}
    try:
        for name in files:
            # A spec's examples are the user's text, not a pin.
            if name not in GENERATED and not name.startswith('specs/'):
                rename(root / name, current, new)
        attempt('the lock file could not be updated', lock, root)
        attempt('the licenses could not be generated', notices, root, 'generate')
        attempt('the licenses did not pass their check', notices, root, 'check')
    except BaseException:
        for name, data in before.items():
            path = root / name
            if not path.is_file() or path.read_bytes() != data:
                path.write_bytes(data)
        raise

    print(f'Agent SDK {current} → {new}')
    for name, data in before.items():
        if (root / name).read_bytes() != data:
            print(f'  {name}')


def main(argv, root=ROOT, registry=fetch_packument, tracked=tracked_files, lock=update_lock, notices=notices):
    if len(argv) > 1:
        print('usage: agent_sdk.py [VERSION]', file=sys.stderr)
        return 2
    try:
        raise_sdk(root, argv[0] if argv else '', registry, tracked, lock, notices)
    except Failure as failure:
        print(f'agent-sdk: {failure}', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
