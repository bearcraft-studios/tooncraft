"""Builds and packs plugins (docs/plugins.md, "Building it").

Each folder under plugins/ is a plugin: manifest.json, a Rust crate built against sdk/tooncraft-plugin
(to plugin.wasm), and optionally assets/, README.md, LICENSE and CHANGELOG.md. This builds each one
for wasm32-unknown-unknown and writes its .craft-plugin file, the same bytes from the same sources
(entries in name order, one fixed date).

    python tools/pack_plugin.py [NAME...]           # into dist/
    python tools/pack_plugin.py --bundle [NAME...]  # into crates/core/bundled-plugins/, for the app

With --bundle, beside each file goes <name>.sources: the SHA-256 of the sources it was built from
(the plugin's folder and the SDK), which the core's tests hold the file to.
Needs Rust with the wasm32-unknown-unknown target.

The universal plugins (one file for every Craft app, built from the shared plugins' sources, not
here) are taken in as they are:

    python tools/pack_plugin.py --take NAME FILE "where it is built"

which copies FILE to crates/core/bundled-plugins/NAME.craft-plugin and writes NAME.made beside it:
the file's SHA-256 and where it is built, which the core's tests hold the file to.
"""

import hashlib
import io
import json
import os
import subprocess
import sys
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PLUGINS = os.path.join(ROOT, 'plugins')
SDK = os.path.join(ROOT, 'sdk', 'tooncraft-plugin')
BUNDLED = os.path.join(ROOT, 'crates', 'core', 'bundled-plugins')
DIST = os.path.join(ROOT, 'dist')
TARGET = os.environ.get('TOONCRAFT_PLUGIN_TARGET', os.path.join(ROOT, 'target', 'plugins'))
DATE = (1980, 1, 1, 0, 0, 0)
EXTRAS = ['README.md', 'LICENSE', 'CHANGELOG.md']


def files_under(folder, prefix=''):
    """The files under `folder` as (path with `/`, full path), in name order, without builds."""
    out = []
    for name in sorted(os.listdir(folder)):
        if name.startswith('.') or name in ('target', 'dist'):
            continue
        full = os.path.join(folder, name)
        if os.path.isdir(full):
            out.extend(files_under(full, prefix + name + '/'))
        else:
            out.append((prefix + name, full))
    return out


def sources_digest(name):
    """The SHA-256 of what plugin `name` is built from: its folder and the SDK, line ends as LF."""
    digest = hashlib.sha256()
    for root, label in ((os.path.join(PLUGINS, name), 'plugin/'), (SDK, 'sdk/')):
        for path, full in files_under(root):
            with open(full, 'rb') as f:
                data = f.read().replace(b'\r\n', b'\n')
            digest.update((label + path).encode())
            digest.update(len(data).to_bytes(8, 'little'))
            digest.update(data)
    return digest.hexdigest()


def std_source(folder):
    """The `--remap-path-prefix` that names the standard library's source as rustc does without the
    rust-src component (/rustc/<its commit>/): with it installed, rustc names the local copy instead
    (in the user's toolchain folder)."""
    def rustc(*args):
        return subprocess.run(['rustc', *args], cwd=folder, capture_output=True, text=True, check=True).stdout
    sysroot = rustc('--print', 'sysroot').strip()
    commit = next(line.split(':', 1)[1].strip() for line in rustc('-vV').splitlines() if line.startswith('commit-hash:'))
    return f"--remap-path-prefix={os.path.join(sysroot, 'lib', 'rustlib', 'src', 'rust')}=/rustc/{commit}/"


def build(name):
    """Plugin `name`'s module, built for release, with no local path in it: a panic's location names
    its source file, so the repository, cargo's home and the standard library's source go in under
    fixed names."""
    folder = os.path.join(PLUGINS, name)
    env = dict(os.environ)
    cargo_home = env.get('CARGO_HOME') or os.path.join(os.path.expanduser('~'), '.cargo')
    flags = [f'--remap-path-prefix={ROOT}=/tooncraft', f'--remap-path-prefix={cargo_home}=/cargo', std_source(folder)]
    env.pop('RUSTFLAGS', None)
    env['CARGO_ENCODED_RUSTFLAGS'] = '\x1f'.join(flags)
    env['CARGO_INCREMENTAL'] = '0'
    subprocess.run(['cargo', 'build', '--release', '--locked', '--target', 'wasm32-unknown-unknown', '--target-dir',
                    TARGET], cwd=folder, check=True, env=env)
    crate = name.replace('-', '_')
    with open(os.path.join(TARGET, 'wasm32-unknown-unknown', 'release', crate + '.wasm'), 'rb') as f:
        return f.read()


def pack(name, code):
    """Plugin `name`'s file: its manifest, its module, its assets and extras."""
    folder = os.path.join(PLUGINS, name)
    entries = [('manifest.json', os.path.join(folder, 'manifest.json'))]
    assets = os.path.join(folder, 'assets')
    if os.path.isdir(assets):
        entries.extend(('assets/' + p, full) for p, full in files_under(assets))
    entries.extend((e, os.path.join(folder, e)) for e in EXTRAS if os.path.isfile(os.path.join(folder, e)))
    out = io.BytesIO()
    with zipfile.ZipFile(out, 'w') as z:
        def add(path, data):
            info = zipfile.ZipInfo(path, DATE)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = 0o100644 << 16
            z.writestr(info, data, compresslevel=9)
        with open(entries[0][1], 'rb') as f:
            text = f.read().replace(b'\r\n', b'\n')
        json.loads(text)
        add('manifest.json', text)
        add('plugin.wasm', code)
        for path, full in entries[1:]:
            with open(full, 'rb') as f:
                add(path, f.read())
    return out.getvalue()


def take(name, path, made_where):
    """A universal plugin file taken in as it is, with its SHA-256 and where it is built."""
    with open(path, 'rb') as f:
        data = f.read()
    os.makedirs(BUNDLED, exist_ok=True)
    with open(os.path.join(BUNDLED, name + '.craft-plugin'), 'wb') as f:
        f.write(data)
    with open(os.path.join(BUNDLED, name + '.made'), 'w', newline='') as f:
        f.write(f'{hashlib.sha256(data).hexdigest()}\n{made_where.strip()}\n')
    print(f'{name}: {len(data)} bytes, taken in')


def main(args):
    if args[:1] == ['--take']:
        if len(args) != 4:
            sys.exit('--take NAME FILE "where it is built"')
        take(args[1], args[2], args[3])
        return
    bundle = '--bundle' in args
    names = [a for a in args if not a.startswith('--')] or sorted(
        n for n in os.listdir(PLUGINS) if os.path.isfile(os.path.join(PLUGINS, n, 'manifest.json')))
    to = BUNDLED if bundle else DIST
    os.makedirs(to, exist_ok=True)
    for name in names:
        data = pack(name, build(name))
        with open(os.path.join(to, name + '.craft-plugin'), 'wb') as f:
            f.write(data)
        if bundle:
            with open(os.path.join(to, name + '.sources'), 'w', newline='') as f:
                f.write(sources_digest(name) + '\n')
        print(f'{name}: {len(data)} bytes')


if __name__ == '__main__':
    main(sys.argv[1:])
