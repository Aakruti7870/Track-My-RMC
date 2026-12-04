const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const os = require('node:os');
const crypto = require('node:crypto');
const { createRequire } = require('node:module');
const { Readable } = require('node:stream');
const { execFileSync } = require('node:child_process');
const cliPackage = require.resolve('@expo/cli/package.json');
const cliRequire = createRequire(cliPackage);
const tar = cliRequire('tar');
const { extractNpmTarballAsync } = require(path.join(path.dirname(cliPackage), 'build/src/utils/npm.js'));

test('patched Expo extracts a compressed npm template and preserves checksum, filter and renaming', async (t) => {
  const root = await fs.mkdtemp(path.join(os.tmpdir(), 'expo-tar-regression-'));
  t.after(() => fs.rm(root, { recursive: true, force: true }));
  const input = path.join(root, 'input');
  const output = path.join(root, 'output');
  const archive = path.join(root, 'template.tgz');
  await fs.mkdir(path.join(input, 'package', 'android'), { recursive: true });
  await fs.writeFile(path.join(input, 'package', 'android', 'HelloWorld.txt'), 'native template');
  await fs.writeFile(path.join(input, 'package', 'gitignore'), 'node_modules');
  await fs.writeFile(path.join(input, 'package', 'excluded.txt'), 'excluded');
  await tar.create({ cwd: input, file: archive, gzip: true }, ['package']);
  const bytes = await fs.readFile(archive);
  const checksum = await extractNpmTarballAsync(Readable.from([bytes.subarray(0, 20), bytes.subarray(20)]), {
    name: 'TrackMyRMC', cwd: output, strip: 1, checksumAlgorithm: 'sha256',
    filter: (entry) => !entry.endsWith('excluded.txt'),
  });
  assert.equal(checksum, crypto.createHash('sha256').update(bytes).digest('hex'));
  assert.equal(await fs.readFile(path.join(output, 'android', 'trackmyrmc.txt'), 'utf8'), 'native template');
  assert.equal(await fs.readFile(path.join(output, '.gitignore'), 'utf8'), 'node_modules');
  await assert.rejects(fs.access(path.join(output, 'excluded.txt')), { code: 'ENOENT' });
});

test('patched Expo propagates source stream failures and adapter is idempotent', async (t) => {
  const root = await fs.mkdtemp(path.join(os.tmpdir(), 'expo-tar-error-'));
  t.after(() => fs.rm(root, { recursive: true, force: true }));
  async function* broken() {
    yield Buffer.from('partial input');
    throw new Error('intentional fixture read failure');
  }
  await assert.rejects(extractNpmTarballAsync(Readable.from(broken()), { cwd: root, name: 'Fixture' }));
  const adapter = path.join(__dirname, 'patch-expo-tar.cjs');
  execFileSync(process.execPath, [adapter]);
  execFileSync(process.execPath, [adapter]);
});
