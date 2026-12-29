#!/usr/bin/env python3
# implements: ci/release-from-ci
"""Validate public payloads and publish without replacing an existing asset."""
import argparse
import base64
import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
from urllib.parse import urlencode

REPO = 'bitomule/homebrew-tap'
FORMULA = f'repos/{REPO}/contents/Formula/alondra.rb'
# What a release GitHub Actions uploaded holds beside the archives: their checksums and source commit.
MANIFEST = 'manifest.json'
ROOT = pathlib.Path(__file__).resolve().parents[2]
TARGETS = ('aarch64-apple-darwin',)
# The Agent SDK host: Node, the SDK and the host in one signed executable, and what it was built from.
HOST = 'sdk/alondra-host'
HOST_MANIFEST = 'sdk/alondra-host.json'
CODEX_HOST = 'codex/alondra-codex-host'
CODEX_MANIFEST = 'codex/alondra-codex-host.json'
ANTIGRAVITY_HOST = 'antigravity/alondra-antigravity-host'
ANTIGRAVITY_MANIFEST = 'antigravity/alondra-antigravity-host.json'
HOST_MANIFESTS = {HOST_MANIFEST, CODEX_MANIFEST, ANTIGRAVITY_MANIFEST}
BINARIES = {'alondra', 'alondrad', 'alondrad-launcher', 'alondra-spec', HOST, CODEX_HOST, ANTIGRAVITY_HOST}
# What `claude plugin validate --strict` asks of a plugin beyond its manifest (README and icon).
PLUGIN_PRESENTATION_FILES = (
    'plugin/README.md', 'plugin/.claude-plugin/icon.png',
    'plugin-orchestrator/README.md', 'plugin-orchestrator/.claude-plugin/icon.png',
)
PUBLIC_FILES = {
    'alondra', 'alondrad', 'alondrad-launcher', 'alondra-spec', HOST, HOST_MANIFEST, CODEX_HOST, CODEX_MANIFEST,
    ANTIGRAVITY_HOST, ANTIGRAVITY_MANIFEST, '.claude-plugin/marketplace.json',
    'plugin/bin/alondra', 'plugin/.mcp.json', 'plugin/hooks/hooks.json',
    *PLUGIN_PRESENTATION_FILES,
    'plugin/.claude-plugin/plugin.json', 'plugin/skills/alondra/SKILL.md', 'plugin/skills/spec-design/SKILL.md', 'plugin/skills/spec-validation/SKILL.md',
    'plugin/skills/failure-review/SKILL.md',
    'plugin-orchestrator/.mcp.json', 'plugin-orchestrator/.claude-plugin/plugin.json',
    'plugin-orchestrator/skills/alondra-orchestrator/SKILL.md',
    'plugin-orchestrator/bin/alondra',
    'LICENSE.md', 'THIRD_PARTY_NOTICES.md', 'sdk/NODE_LICENSE', 'codex/NODE_LICENSE', 'antigravity/NODE_LICENSE',
}
LICENSE_FILES = {'LICENSE.md', 'THIRD_PARTY_NOTICES.md', 'sdk/NODE_LICENSE', 'codex/NODE_LICENSE', 'antigravity/NODE_LICENSE'}
# Where each runtime file is copied from when it is not at the same path in the checkout.
ASSET_SOURCES = {
    'plugin-orchestrator/bin/alondra': 'plugin/bin/alondra',
    'sdk/NODE_LICENSE': 'deploy/brew/node/LICENSE',
    'codex/NODE_LICENSE': 'deploy/brew/node/LICENSE',
    'antigravity/NODE_LICENSE': 'deploy/brew/node/LICENSE',
}
SPEC_FILES = {'alondra-spec', 'plugin/skills/spec-design/SKILL.md', 'plugin/skills/spec-validation/SKILL.md'}
# The plugin's worktree hooks: 0.3.90 to 0.3.92 shipped no hook at all.
HOOK_FILES = {'plugin/hooks/hooks.json'}
# The guide of the review of repeated failures.
REVIEW_FILES = {'plugin/skills/failure-review/SKILL.md'}
PRE_REVIEW_FILES = PUBLIC_FILES - REVIEW_FILES
PRE_WORKTREE_HOOK_FILES = PRE_REVIEW_FILES - HOOK_FILES
PRE_PRESENTATION_FILES = PRE_WORKTREE_HOOK_FILES - set(PLUGIN_PRESENTATION_FILES)
PRE_SPEC_FILES = PRE_PRESENTATION_FILES - SPEC_FILES
PRE_ANTIGRAVITY_FILES = PRE_SPEC_FILES - {ANTIGRAVITY_HOST, ANTIGRAVITY_MANIFEST, 'antigravity/NODE_LICENSE'}
PRE_LICENSE_FILES = PRE_ANTIGRAVITY_FILES - LICENSE_FILES
PRE_CODEX_FILES = PRE_LICENSE_FILES - {CODEX_HOST, CODEX_MANIFEST}
PRE_SDK_FILES = PRE_CODEX_FILES - {HOST, HOST_MANIFEST}
PRE_LAUNCHER_FILES = PRE_SDK_FILES - {'alondrad-launcher'}
# Every release published before the node veto moved into the host (0.3.89 and older) shipped the
# plugin's veto hook, and those before the node mod was removed (0.3.87 and older) shipped the mod too.
MOD_FILES = {'plugin/hooks/register.ts', 'plugin/tests/register.test.ts', 'plugin/tests/holds.test.ts'}
PUBLISHED_FILES = (PUBLIC_FILES, PRE_REVIEW_FILES, PRE_WORKTREE_HOOK_FILES, PRE_PRESENTATION_FILES, PRE_PRESENTATION_FILES | HOOK_FILES) + tuple(files | HOOK_FILES | MOD_FILES for files in (
    PRE_PRESENTATION_FILES, PRE_SPEC_FILES, PRE_ANTIGRAVITY_FILES, PRE_LICENSE_FILES, PRE_CODEX_FILES, PRE_SDK_FILES, PRE_LAUNCHER_FILES))


def version(value):
    if not re.fullmatch(r'(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)', value):
        raise ValueError('Release version must be stable MAJOR.MINOR.PATCH')
    return value


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def stage_assets(root, destination):
    """Copy explicit runtime files; materialize only the known orchestrator wrapper."""
    root = root.resolve()
    alias = root / 'plugin-orchestrator/bin'
    if not alias.is_symlink() or alias.readlink() != pathlib.Path('../plugin/bin'):
        raise ValueError('Unexpected orchestrator bin alias; review the packaging mapping')
    for name in sorted(PUBLIC_FILES - BINARIES - HOST_MANIFESTS):
        source_name = ASSET_SOURCES.get(name, name)
        source = root / source_name
        if not source.is_file() or source.resolve() != source:
            raise ValueError(f'Runtime source missing or contains an unexpected symlink: {source_name}')
        output = destination / name
        output.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, output)


PROVIDER_HOSTS = {'claude': (HOST, HOST_MANIFEST), 'codex': (CODEX_HOST, CODEX_MANIFEST),
                  'antigravity': (ANTIGRAVITY_HOST, ANTIGRAVITY_MANIFEST)}
STAGE_HOST_MODES = {'stage-host': 'claude', 'stage-codex-host': 'codex', 'stage-antigravity-host': 'antigravity'}


def stage_host(host, built, destination, *, provider="claude"):
    """The signed host and its manifest: the SDK and Node it carries, from the Bazel build's
    manifest, and the SHA256 of the bytes that ship."""
    source = json.loads(built.read_text())
    if source.get('laboratory') is not False:
        raise ValueError('The host is not the release host target')
    if provider not in PROVIDER_HOSTS:
        raise ValueError('Unknown runtime provider')
    executable, host_manifest = PROVIDER_HOSTS[provider]
    output = destination / executable
    output.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(host, output)
    manifest = {'sdk': source['sdk'], 'node': source['node'], 'bundle_sha256': source['bundle_sha256'], 'sha256': sha(output)}
    (destination / host_manifest).write_text(json.dumps(manifest, indent=2, sort_keys=True) + '\n')


def validate_archive(path, allowed=(PUBLIC_FILES,)):
    """Exact allowlist: no source trees, links, app bundles, credentials or extras. `allowed` holds
    the exact file sets accepted; only a release already published may match an older one."""
    known = set().union(*allowed)
    with tarfile.open(path, 'r:gz') as archive:
        files = set()
        for member in archive.getmembers():
            name = member.name.removeprefix('./').rstrip('/')
            if member.isdir() and any(p.startswith(name + '/') for p in known):
                continue
            if not member.isfile() or name not in known or name in files:
                raise ValueError(f'Unexpected public archive entry: {member.name}')
            files.add(name)
        if files not in allowed:
            raise ValueError(f'Missing public files: {sorted(allowed[0] - files)}')


def render(ver, directory):
    version(ver)
    values = {'VERSION': ver}
    for target, key in zip(TARGETS, ('ARM_SHA256',)):
        archive = directory / f'alondra-{ver}-{target}.tar.gz'
        validate_archive(archive)
        values[key] = sha(archive)
    formula = (ROOT / 'deploy/brew/alondra.rb.in').read_text()
    for key, value in values.items():
        formula = formula.replace(f'@{key}@', value)
    if re.search(r'@[A-Z_0-9]+@', formula):
        raise ValueError('Unresolved formula placeholder')
    return formula


def gh(*args, payload=None, token=None):
    """`token` replaces the one `gh` would use; it goes in the environment, never in the arguments."""
    result = subprocess.run(['gh', *args], input=json.dumps(payload) if payload is not None else None,
                            text=True, capture_output=True, env={**os.environ, 'GH_TOKEN': token} if token else None)
    if result.returncode:
        raise RuntimeError(result.stderr.strip())
    return result.stdout


def api(endpoint, payload=None, method=None, token=None):
    args = ['api', '--hostname', 'github.com', endpoint]
    if payload is not None:
        args += ['--method', method or 'PUT', '--input', '-']
    elif method:
        args += ['--method', method]
    return json.loads(gh(*args, payload=payload, token=token))


def optional_api(endpoint):
    try:
        return api(endpoint)
    except RuntimeError as error:
        if '(HTTP 404)' not in str(error):
            raise
        # A masked auth/repository failure must not look like a missing formula.
        api(f'repos/{REPO}')
        return None


def identifier(value):
    if type(value) is not int or value <= 0:
        raise RuntimeError('REST response has no valid numeric ID')
    return value


def pages(endpoint):
    page = 1
    while True:
        items = api(f'{endpoint}?per_page=100&page={page}')
        if not isinstance(items, list) or any(not isinstance(item, dict) for item in items):
            raise RuntimeError('Invalid REST list response')
        yield from items
        if len(items) < 100:
            return
        page += 1


def release_assets(release_id):
    assets = {}
    for asset in pages(f'repos/{REPO}/releases/{identifier(release_id)}/assets'):
        identifier(asset.get('id'))
        name = asset.get('name')
        if not isinstance(name, str) or name in assets:
            raise RuntimeError('Invalid or duplicate release asset name')
        assets[name] = asset
    return assets


def lookup_release(tag):
    # The authenticated list includes drafts. Never infer absence from a tag
    # endpoint's 404, which may instead hide a draft or missing permissions.
    api(f'repos/{REPO}')
    matches = []
    for item in pages(f'repos/{REPO}/releases'):
        identifier(item.get('id'))
        if not isinstance(item.get('tag_name'), str):
            raise RuntimeError('Invalid REST release listing')
        if item['tag_name'] == tag:
            matches.append(item)
    if len(matches) > 1:
        raise RuntimeError('Multiple releases use the requested tag')
    if not matches:
        return None
    release = api(f'repos/{REPO}/releases/{identifier(matches[0].get("id"))}')
    if release.get('tag_name') != tag or type(release.get('draft')) is not bool:
        raise RuntimeError('Invalid REST release response')
    identifier(release.get('id'))
    return release


def upload_asset(release_id, path):
    # Full URL avoids gh treating uploads.github.com as an Enterprise /api/v3
    # endpoint. gh normalizes *.github.com for authentication; no token in argv.
    endpoint = f'https://uploads.github.com/repos/{REPO}/releases/{identifier(release_id)}/assets?{urlencode({"name": path.name})}'
    asset = json.loads(gh('api', '--hostname', 'uploads.github.com', endpoint,
        '--method', 'POST', '--header', 'Content-Type: application/octet-stream',
        '--input', str(path)))
    identifier(asset.get('id'))
    if asset.get('name') != path.name or asset.get('state') != 'uploaded':
        raise RuntimeError('Upload did not return the expected complete asset')
    return asset


def download_asset(asset_id, destination):
    with destination.open('wb') as output:
        result = subprocess.run(['gh', 'api', '--hostname', 'github.com',
            f'repos/{REPO}/releases/assets/{identifier(asset_id)}',
            '--header', 'Accept: application/octet-stream', '--allow-escape-sequences'],
            stdout=output, stderr=subprocess.PIPE)
    if result.returncode:
        raise RuntimeError(result.stderr.decode(errors='replace').strip())


def create_draft(tag, ver):
    release = api(f'repos/{REPO}/releases', {
        'tag_name': tag, 'draft': True, 'name': f'Alondra {ver}',
        'body': 'Signed macOS CLI, TUI, daemon and Claude integration. Install: brew install bitomule/tap/alondra',
    }, method='POST')
    if release.get('tag_name') != tag or release.get('draft') is not True:
        raise RuntimeError('Release creation did not return the expected draft')
    return release


def sync_assets(release_id, assets, paths):
    """Uploads what the release lacks and proves every asset holds exactly the bytes of its file."""
    with tempfile.TemporaryDirectory() as temp:
        for path in paths:
            existing = path.name in assets
            asset = assets[path.name] if existing else upload_asset(release_id, path)
            if asset.get('state') != 'uploaded':
                raise ValueError('Existing release asset is incomplete; inspect manually')
            downloaded = pathlib.Path(temp) / path.name
            download_asset(asset['id'], downloaded)
            if sha(downloaded) != sha(path):
                raise ValueError(f'Immutable asset differs: {path.name}. Reuse the original signed archives.')
            assets[path.name] = asset


def upload_draft(ver, directory):
    """Leaves the archives and their manifest in a draft release: never public, never tagged, no formula."""
    tag = f'alondra-v{ver}'
    archives = [directory / f'alondra-{ver}-{target}.tar.gz' for target in TARGETS]
    for path in archives:
        validate_archive(path)
    release = lookup_release(tag)
    if release is not None and not release['draft']:
        raise ValueError('Published release is immutable; release a new version')
    if release is None:
        release = create_draft(tag, ver)
    release_id = identifier(release.get('id'))
    assets = release_assets(release_id)
    files = [*archives, directory / MANIFEST]
    if set(assets) - {path.name for path in files}:
        raise ValueError('Unexpected existing release assets; inspect manually')
    sync_assets(release_id, assets, files)


def refuse_in_actions():
    if os.environ.get('GITHUB_ACTIONS') == 'true':
        raise RuntimeError('Inside GitHub Actions only deploy/brew/ci-release.py releases')


def published_formula():
    """The public formula's text and blob, or None for both when the tap has none."""
    current = optional_api(FORMULA)
    return (base64.b64decode(current['content']).decode(), current['sha']) if current else (None, None)


def publish(ver, directory):
    formula = render(ver, directory)  # fail closed before any external mutation
    tag = f'alondra-v{ver}'
    release = lookup_release(tag)  # successful authenticated listing proves absence
    old, blob = published_formula()
    if old is not None:
        match = re.search(r'^  version "([0-9.]+)"$', old, re.M)
        if not match:
            raise ValueError('Cannot determine existing formula version')
        if tuple(map(int, match[1].split('.'))) > tuple(map(int, ver.split('.'))):
            raise ValueError('Refusing to downgrade the public formula')
        if match[1] == ver and old != formula:
            raise ValueError('Same version already has different formula; issue a new version')
    if release is None:
        release = create_draft(tag, ver)
    release_id = identifier(release.get('id'))
    assets = release_assets(release_id)
    names = set(assets)
    archives = [directory / f'alondra-{ver}-{target}.tar.gz' for target in TARGETS]
    expected = {p.name for p in archives}
    if names - expected - {MANIFEST}:
        raise ValueError('Unexpected existing release assets; inspect manually')
    if not release['draft'] and names - {MANIFEST} != expected:
        raise ValueError('Published release is incomplete; do not mutate it')
    sync_assets(release_id, assets, archives)
    # Catch unexpected concurrent uploads before making the release public.
    latest = release_assets(release_id)
    if set(latest) - {MANIFEST} != expected or any(latest[name]['id'] != assets[name]['id'] for name in expected):
        raise ValueError('Release assets changed during verification')
    if release['draft']:
        published = api(f'repos/{REPO}/releases/{release_id}',
            {'draft': False, 'make_latest': 'false'}, method='PATCH')
        if published.get('draft') is not False:
            raise RuntimeError('Release remains a draft; formula was not updated')
    if old == formula:
        return
    # GitHub Contents API compares the original blob SHA, preventing lost updates.
    payload = {'message': f'alondra {ver}', 'content': base64.b64encode(formula.encode()).decode()}
    if blob:
        payload['sha'] = blob
    api(FORMULA, payload)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mode', choices=('validate', 'render', 'publish', 'stage-assets', *STAGE_HOST_MODES))
    parser.add_argument('version')
    parser.add_argument('path', type=pathlib.Path, nargs='?')
    parser.add_argument('--host', type=pathlib.Path)
    parser.add_argument('--host-manifest', type=pathlib.Path)
    args = parser.parse_args()
    version(args.version)
    if args.mode == 'publish':
        refuse_in_actions()
    if args.path is None:
        parser.error('the following arguments are required: path')
    if args.mode == 'stage-assets':
        stage_assets(ROOT, args.path)
    elif args.mode in STAGE_HOST_MODES:
        stage_host(args.host, args.host_manifest, args.path, provider=STAGE_HOST_MODES[args.mode])
    elif args.mode == 'validate':
        validate_archive(args.path)
    elif args.mode == 'render':
        print(render(args.version, args.path), end='')
    else:
        publish(args.version, args.path)


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, ValueError) as error:
        print(f'Release publisher stopped: {error}', file=sys.stderr)
        sys.exit(1)
