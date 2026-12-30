# implements: ci/release-from-ci
# implements: ci/changed-files
# implements: apple-beta/with-each-release
"""In-process doubles of the programs a release runs: git, bazelisk, the packager, codesign, security,
notarytool, the upgrade rehearsal and gh (the REST API of the tap and of the source repository).
`subprocess.run` is replaced, so nothing is executed and every call is recorded."""
import gzip
import hashlib
import io
import json
import os
import pathlib
import subprocess
import sys
import tarfile
import urllib.parse
import zipfile
from unittest.mock import patch

IDENTITY = '137E48D7AF54AAA3DFC56B9820DACC897C20AF15'
SUBMISSION = '00000000-0000-0000-0000-000000000001'
TAP = 'bitomule/homebrew-tap'
SOURCE = 'bitomule/alondra'
PREVIOUS = '0.3.104'
LOGIN_KEYCHAIN = '/Users/ana/Library/Keychains/login.keychain-db'


class Cut(Exception):
    """The runner went away: the request never left."""


class Tap:
    """The releases and assets of the tap repository, and every request made to it."""

    def __init__(self):
        self.releases = {}
        self.assets = {}
        self.requests = []
        self.formula = None

    def mutations(self):
        return [request for request in self.requests if request[0] != 'GET']

    def seed(self, tag, files, draft=True):
        release_id = len(self.releases) + 42
        self.releases[release_id] = {'id': release_id, 'tag_name': tag, 'draft': draft}
        self.assets[release_id] = {}
        for name, data in files.items():
            self.add_asset(release_id, name, data)
        return release_id

    def add_asset(self, release_id, name, data):
        asset_id = 1000 + sum(len(assets) for assets in self.assets.values())
        self.assets[release_id][name] = {'id': asset_id, 'name': name, 'state': 'uploaded', 'data': data}

    def draft(self, tag):
        return next((r for r in self.releases.values() if r['tag_name'] == tag), None)

    def asset_files(self, tag):
        release = self.draft(tag)
        return {name: asset['data'] for name, asset in self.assets[release['id']].items()}

    def answer(self, method, endpoint, payload):
        self.requests.append((method, endpoint))
        path, _, query = endpoint.partition('?')
        base = f'repos/{TAP}'
        if path == base:
            return {'default_branch': 'master'}
        if path == f'{base}/releases':
            if method == 'POST':
                release_id = self.seed(payload['tag_name'], {})
                return dict(self.releases[release_id])
            page = urllib.parse.parse_qs(query).get('page', ['1'])[0]
            return [dict(r) for r in self.releases.values()] if page == '1' else []
        if path == f'{base}/contents/Formula/alondra.rb':
            if method == 'PUT':
                self.formula = payload
                return {}
            if self.formula is None:
                raise LookupError('gh: Not Found (HTTP 404)')
            return {'content': self.formula['content'], 'sha': 'blob'}
        for release_id, release in self.releases.items():
            if path == f'{base}/releases/{release_id}':
                if method == 'PATCH':
                    release['draft'] = payload['draft']
                return dict(release)
            if path == f'{base}/releases/{release_id}/assets':
                page = urllib.parse.parse_qs(query).get('page', ['1'])[0]
                records = [{k: v for k, v in a.items() if k != 'data'} for a in self.assets[release_id].values()]
                return records if page == '1' else []
        raise AssertionError(f'Unexpected tap request: {method} {endpoint}')

    def upload(self, endpoint, data):
        self.requests.append(('POST', endpoint))
        url = urllib.parse.urlparse(endpoint)
        release_id = int(url.path.split('/')[5])
        name = urllib.parse.parse_qs(url.query)['name'][0]
        self.add_asset(release_id, name, data)
        return {k: v for k, v in self.assets[release_id][name].items() if k != 'data'}

    def download(self, asset_id):
        self.requests.append(('GET', f'asset {asset_id}'))
        for assets in self.assets.values():
            for asset in assets.values():
                if asset['id'] == asset_id:
                    return asset['data']
        raise AssertionError(f'Unknown asset {asset_id}')


class Source:
    """The tags of the source repository, by the commit each names, and every request made to it."""

    def __init__(self):
        self.tags = {}
        self.objects = {}
        self.requests = []

    def answer(self, method, endpoint, payload):
        self.requests.append((method, endpoint))
        if (method, endpoint) == ('POST', f'repos/{SOURCE}/git/tags'):
            created = f'tag-object-{len(self.objects) + 1}'
            self.objects[created] = payload
            return {'sha': created}
        if (method, endpoint) == ('POST', f'repos/{SOURCE}/git/refs'):
            self.tags[payload['ref'].removeprefix('refs/tags/')] = self.objects[payload['sha']]['object']
            return {'ref': payload['ref']}
        raise AssertionError(f'Unexpected request to the source repository: {method} {endpoint}')


class World:
    """One checkout, one runner or Mac, and the tap, as the programs of a release see them."""

    def __init__(self, root, release, local, ver='0.4.0'):
        self.root = pathlib.Path(root)
        self.release = release
        self.local = local
        self.ver = ver
        self.source = 'c0ffee'
        self.on_main = True
        self.repository = Source()
        self.tags = self.repository.tags
        self.ledger = []
        self.ledger_unreadable = False
        self.failing_tests = set()
        self.failing_case = None
        self.rehearsed = lambda record: record
        self.cut_at = None
        self.failing_mac_tests = False
        self.environments = []
        self.notary_status = 'Accepted'
        self.imported = [IDENTITY]
        self.security_failure = None
        self.tap = Tap()
        self.calls = []
        self.notifications = []
        self.signed = []
        self.packaged = []
        self.notarized = []
        self.key_files = []
        self.without_spec = []
        self.unreadable = []
        self.rule, self.previous, self.rule_released = 'ru1e', 'alondra-v0.3.105', False
        self.compared_with = None
        self.shallow, self.history_unreadable = False, False
        self.keychains = {}
        self.search_list = [LOGIN_KEYCHAIN]
        self.deleted_keychains = []
        self.p12 = None
        self.identifiers = {}
        self.execroot = self.root / 'execroot'
        self.execroot.mkdir()
        self.checkout = self.root / 'checkout'
        (self.checkout / 'agent-host').mkdir(parents=True)
        (self.checkout / 'Cargo.toml').write_text(f'[workspace.package]\nversion = "{ver}"\n')
        for host in ('alondra-host', 'alondra-codex-host', 'alondra-antigravity-host'):
            self.built_file(self.local.RELEASE_TARGETS[host])
            (self.built_file(self.local.RELEASE_TARGETS[host]).with_name(host + '.manifest.json')).write_text(
                json.dumps({'laboratory': False, 'sdk': '0.3.300', 'node': 'v24.19.0', 'bundle_sha256': 'b' * 64}))

    def built_file(self, label):
        path = self.execroot / 'bazel-out' / label.strip('/').replace(':', '/')
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(label.encode())
        return path

    def install(self, test):
        patches = [patch.object(subprocess, 'run', self.run), patch.object(self.local, 'ROOT', self.checkout)]
        for item in patches:
            item.start()
            test.addCleanup(item.stop)

    def commands(self, program):
        return [call for call in self.calls if call[0] == program]

    def rehearsals(self):
        return [call for call in self.commands(sys.executable) if call[1].endswith('upgrade-rehearsal.py')]

    def run(self, argv, check=False, text=False, capture_output=False, input=None, stdout=None, stderr=None, env=None, **kwargs):
        argv = [str(part) for part in argv]
        self.calls.append(tuple(argv))
        self.environment = env
        self.environments.append((tuple(argv), dict(os.environ if env is None else env)))
        out, err, code = self.dispatch(argv, input, stdout)
        if check and code:
            raise subprocess.CalledProcessError(code, argv, out, err)
        if not text:
            out = out if isinstance(out, bytes) else out.encode()
            err = err if isinstance(err, bytes) else err.encode()
        return subprocess.CompletedProcess(argv, code, out, err)

    def dispatch(self, argv, input, stdout):
        program = pathlib.Path(argv[0]).name
        if program == 'git':
            return self.git(argv[1:])
        if program == 'bazelisk':
            return self.bazel(argv[1:])
        if program == 'bash':
            return self.package(argv[2:])
        if program == 'codesign':
            return self.codesign(argv[1:])
        if program == 'security':
            return self.security(argv[1:])
        if program == 'xcrun':
            return self.notarytool(argv[1:])
        if program == 'gh':
            return self.gh(argv[1:], input, stdout)
        if program == 'alondra-spec':
            self.compared_with = argv[argv.index('--base') + 1]
            if self.unreadable:
                return json.dumps({'status': 'unreadable', 'problems': self.unreadable, 'items': []}), '', 2
            items = [{'subject': subject, 'kind': 'suite', 'state': 'missing'} for subject in self.ledger]
            items += [{'subject': path, 'kind': 'file', 'state': 'uncovered'} for path in self.without_spec]
            return json.dumps({'items': items or [{'subject': 'legacy/all-tests', 'kind': 'suite', 'state': 'valid'}]}), '', 1 if items else 0
        if program in ('alondra', 'alondrad'):
            return (f'{program} {self.ver}' if program == 'alondrad' else f'alondra {self.ver} (abc)'), '', 0
        if argv[0] == sys.executable and argv[1].endswith('pending_tests.py'):
            return '', '', 1 if self.failing_mac_tests else 0
        if argv[0] == sys.executable and argv[1].endswith('upgrade-rehearsal.py'):
            return self.rehearse(argv[2:])
        if program == 'asc':
            return '', 'no answer', 1
        if program == 'osascript':
            self.notifications.append(argv[3])
            return '', '', 0
        raise AssertionError(f'Unexpected program: {argv}')

    def git(self, args):
        if args[:2] == ['status', '--porcelain']:
            return '', '', 0
        if args[0] == 'log' and args[-1] == self.local.CHANGED_FILES_RULE:
            return (self.source if self.shallow else self.rule) + '\n', '', 0
        if args[0] == 'describe':
            return ('', 'fatal: No names found\n', 128) if self.shallow else (self.previous + '\n', '', 0)
        if args == ['rev-parse', '--is-shallow-repository']:
            return f'{str(self.shallow).lower()}\n', '', 0
        if args[:2] == ['fetch', '--unshallow']:
            if self.history_unreadable:
                return '', '', 128
            self.shallow = False
            return '', '', 0
        if args[0] == 'merge-base' and args[1] == self.rule:
            return (self.rule if self.rule_released else 'older') + '\n', '', 0
        if args[0] == 'fetch':
            return '', '', 128 if self.ledger_unreadable and any('refs/probata' in arg for arg in args) else 0
        if args[:2] == ['rev-parse', 'HEAD']:
            return self.source + '\n', '', 0
        if args[:2] == ['merge-base', '--is-ancestor']:
            return '', '', 0 if self.on_main else 1
        if args[0] == 'ls-remote':
            tag = args[2].removeprefix('refs/tags/')
            return (f'tag-object\trefs/tags/{tag}\n{self.tags[tag]}\trefs/tags/{tag}^{{}}\n' if tag in self.tags else ''), '', 0
        if args[:2] == ['tag', '--list']:
            return '', '', 0
        if args[0] == 'tag':
            self.tags[args[2]] = args[3]
            return '', '', 0
        if args[0] == 'push':
            return '', '', 0
        if args[0] == 'rev-parse':
            return self.source + '\n', '', 0
        if args[:2] == ['worktree', 'list']:
            return '', '', 0
        raise AssertionError(f'Unexpected git call: {args}')

    def bazel(self, args):
        if args[0] == 'test' and self.failing_tests & set(args):
            return '', '', 3
        if args[0] == 'info':
            return str(self.execroot) + '\n', '', 0
        if args[0] == 'cquery':
            label = next(arg for arg in args if arg.startswith('//'))
            built = self.built_file(label).relative_to(self.execroot)
            if label == '//crates/alondra:alondra-spec':
                return f'{built}\n', '', 0
            return f'{built}\n{built}.clippy.ok\n', '', 0
        return '', '', 0

    def package(self, args):
        ver, target = args[0], args[1]
        ad_hoc_accepted = bool((self.environment or {}).get(self.local.PACKAGE_AD_HOC))
        for path in (args[2:6] + [args[6], args[8], args[10]]):
            entry = next(item for item in reversed(self.signed) if item['binary'] == pathlib.Path(path).name)
            if (entry['identity'] == '-') != ad_hoc_accepted:
                return '', f'executable has the wrong kind of signature: {path}\n', 2
        output = pathlib.Path(args[-1])
        payload = pathlib.Path(args[2]).parent
        self.packaged.append(sorted(path.name for path in payload.iterdir()))
        buffer = io.BytesIO()
        with gzip.GzipFile(fileobj=buffer, mode='wb', mtime=0) as compressed:
            with tarfile.open(fileobj=compressed, mode='w') as archive:
                for name in sorted(self.release.PUBLIC_FILES):
                    body = f'{name} {ver}'.encode()
                    item = tarfile.TarInfo(name)
                    item.size = len(body)
                    archive.addfile(item, io.BytesIO(body))
        (output / f'alondra-{ver}-{target}.tar.gz').write_bytes(buffer.getvalue())
        return '', '', 0

    def codesign(self, args):
        binary = args[-1]
        if '--sign' in args:
            identity = args[args.index('--sign') + 1]
            keychain = args[args.index('--keychain') + 1] if '--keychain' in args else None
            entitlements = args[args.index('--entitlements') + 1] if '--entitlements' in args else None
            self.identifiers[binary] = args[args.index('--identifier') + 1]
            self.signed.append({'identity': identity, 'keychain': keychain, 'binary': pathlib.Path(binary).name,
                                'timestamp': '--timestamp' in args, 'entitlements': entitlements})
            return '', '', 0
        if '--verify' in args:
            return '', '', 0
        entry = next(item for item in reversed(self.signed) if item['binary'] == pathlib.Path(binary).name)
        if '--entitlements' in args:
            return (pathlib.Path(entry['entitlements']).read_bytes() if entry['entitlements'] else b''), '', 0
        identifier = self.identifiers[binary]
        if entry['identity'] == '-':
            return '', f'Identifier={identifier}\nSignature=adhoc\n', 0
        details = (f'Identifier={identifier}\nAuthority=Developer ID Application: Ana (TEAM)\nTimestamp=20 Dec 2026\n'
                   f'TeamIdentifier={self.local.TEAM}\n' + ('Info.plist entries=6\n' if identifier in self.local.WITH_INFO_PLIST else ''))
        return '', details, 0

    def security(self, args):
        command = args[0]
        if command == self.security_failure or (command == 'set-key-partition-list' and not self.imported):
            return '', '', 1
        if command == 'list-keychains':
            if '-s' in args:
                self.search_list = args[args.index('-s') + 1:]
                return '', '', 0
            return ''.join(f'    "{keychain}"\n' for keychain in self.search_list), '', 0
        if command == 'create-keychain':
            self.keychains[args[-1]] = {'alive': True}
            return '', '', 0
        if command == 'import':
            self.p12 = pathlib.Path(args[1]).read_bytes()
            self.p12_password = args[args.index('-P') + 1]
            return '', '', 0
        if command == 'find-identity':
            lines = ''.join(f'  {number}) {hash} "Developer ID Application: Ana (TEAM)"\n' for number, hash in enumerate(self.imported, 1))
            return lines + f'     {len(self.imported)} valid identities found\n', '', 0
        if command == 'delete-keychain':
            if args[1] not in self.keychains:
                return '', '', 50
            self.keychains[args[1]]['alive'] = False
            self.deleted_keychains.append(args[1])
            return '', '', 0
        return '', '', 0

    def notarytool(self, args):
        assert args[:2] == ['notarytool', 'submit'] and '--wait' in args
        with zipfile.ZipFile(args[2]) as bundle:
            self.notarized.append(sorted(bundle.namelist()))
        self.key_files.append({'key': pathlib.Path(args[args.index('--key') + 1]).read_text(),
                               'key_id': args[args.index('--key-id') + 1], 'issuer': args[args.index('--issuer') + 1]})
        return json.dumps({'id': SUBMISSION, 'status': self.notary_status}), '', 0

    def rehearse(self, args):
        self.tap.requests.append(('GET', f'the published release {PREVIOUS}'))
        if self.failing_case:
            return '', f'Upgrade rehearsal failed: case {self.failing_case}: synthetic\n', 1
        archive = pathlib.Path(args[args.index('--new') + 1])
        cases = {case: {} for case in self.local.rehearsal.chosen_cases(PREVIOUS, sdk=True)}
        cases[self.local.FRESH_SDK] = {'session': 'fresh-session'}
        cases[self.local.PREVIOUS_DOCTOR] = {'doctor_exit_code': 0, 'options_sha256': 'a' * 64}
        record = {'schema': 1, 'from': PREVIOUS, 'to': self.ver, 'cases': cases,
                  'archive': {'name': archive.name, 'sha256': hashlib.sha256(archive.read_bytes()).hexdigest()}}
        pathlib.Path(args[args.index('--output') + 1]).write_text(json.dumps(self.rehearsed(record)))
        return '', '', 0

    def gh(self, args, input, stdout):
        assert args[0] == 'api'
        method = args[args.index('--method') + 1] if '--method' in args else 'GET'
        endpoint = args[3]
        if self.cut_at and self.cut_at(method, endpoint):
            raise Cut(f'{method} {endpoint}')
        try:
            if args[2] == 'uploads.github.com':
                answer = self.tap.upload(endpoint, pathlib.Path(args[args.index('--input') + 1]).read_bytes())
            elif endpoint.startswith(f'repos/{TAP}/releases/assets/'):
                data = self.tap.download(int(endpoint.rsplit('/', 1)[1]))
                stdout.write(data)
                return b'', b'', 0
            elif endpoint.startswith(f'repos/{SOURCE}/'):
                answer = self.repository.answer(method, endpoint, json.loads(input))
            else:
                answer = self.tap.answer(method, endpoint, json.loads(input) if input else None)
        except LookupError as error:
            return '', str(error), 1
        return json.dumps(answer), '', 0
