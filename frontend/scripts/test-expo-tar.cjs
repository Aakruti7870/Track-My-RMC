'use strict';
const assert = require('node:assert/strict');
const { test } = require('node:test');
const fs = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const crypto = require('node:crypto');
const { Readable } = require('node:stream');
const { createRequire } = require('node:module');
const expoManifest = require.resolve('@expo/cli/package.json');
const expoRequire = createRequire(expoManifest);
const tar = expoRequire('tar');
const { extractNpmTarballAsync } = require(path.join(path.dirname(expoManifest), 'build/src/utils/npm.js'));

test('Expo tar adapter preserves stream checksum, path rewriting and file filtering', async () => {
  const temp = await fs.mkdtemp(path.join(os.tmpdir(), 'tmrmc-expo-tar-'));
  try {
    const source = path.join(temp, 'source');
    const cwd = path.join(temp, 'out');
    const archive = path.join(temp, 'fixture.tgz');
    await fs.mkdir(path.join(source, 'package'), { recursive: true });
    await fs.writeFile(path.join(source, 'package', 'gitignore'), 'node_modules\n');
    await fs.writeFile(path.join(source, 'package', 'keep.txt'), 'keep');
    await fs.writeFile(path.join(source, 'package', 'omit.txt'), 'omit');
    await tar.create({ cwd: source, file: archive, gzip: true }, ['package']);
    const bytes = await fs.readFile(archive);
    const sum = await extractNpmTarballAsync(Readable.from([bytes]), {
      cwd, name: 'Synthetic', checksumAlgorithm: 'sha256',
      filter: entryPath => !entryPath.endsWith('omit.txt'),
    });
    assert.equal(sum, crypto.createHash('sha256').update(bytes).digest('hex'));
    assert.equal(await fs.readFile(path.join(cwd, '.gitignore'), 'utf8'), 'node_modules\n');
    assert.equal(await fs.readFile(path.join(cwd, 'keep.txt'), 'utf8'), 'keep');
    await assert.rejects(fs.access(path.join(cwd, 'omit.txt')));
  } finally {
    await fs.rm(temp, { recursive: true, force: true });
  }
});

test('Expo tar adapter rejects an interrupted source stream', async () => {
  const cwd = await fs.mkdtemp(path.join(os.tmpdir(), 'tmrmc-expo-tar-error-'));
  try {
    const stream = Readable.from((async function* () {
      throw new Error('synthetic interrupted archive');
    })());
    await assert.rejects(extractNpmTarballAsync(stream, { cwd, name: 'Synthetic' }));
  } finally {
    await fs.rm(cwd, { recursive: true, force: true });
  }
});
