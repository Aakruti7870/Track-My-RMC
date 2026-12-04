// Expo SDK 54 calls tar's old writable-stream extraction API. Keep the
// security-fixed tar 8 release and adapt this one pinned Expo CLI caller.
// Refuse unknown versions or source shapes rather than silently weakening tar.
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const { createRequire } = require('node:module');
const manifest = require.resolve('@expo/cli/package.json');
const expoRequire = createRequire(manifest);
const cliVersion = JSON.parse(fs.readFileSync(manifest, 'utf8')).version;
if (cliVersion !== '54.0.27') throw new Error('Review Expo tar adapter for CLI ' + cliVersion);
const tarFile = expoRequire.resolve('tar');
let tarRoot = path.dirname(tarFile);
while (!fs.existsSync(path.join(tarRoot, 'package.json'))) {
  const parent = path.dirname(tarRoot);
  if (parent === tarRoot) throw new Error('Cannot locate tar package metadata');
  tarRoot = parent;
}
let tarManifest = JSON.parse(fs.readFileSync(path.join(tarRoot, 'package.json'), 'utf8'));
while (tarManifest.name !== 'tar') {
  const parent = path.dirname(tarRoot);
  if (parent === tarRoot) throw new Error('Cannot locate tar package metadata');
  tarRoot = parent;
  if (fs.existsSync(path.join(tarRoot, 'package.json'))) {
    tarManifest = JSON.parse(fs.readFileSync(path.join(tarRoot, 'package.json'), 'utf8'));
  }
}
if (tarManifest.version !== '8.1.2') throw new Error('Review Expo adapter for tar ' + tarManifest.version);
const file = path.join(path.dirname(manifest), 'build/src/utils/npm.js');
const source = fs.readFileSync(file, 'utf8');
const marker = '/* TrackMyRMC: tar 8 async-iterable adapter */';
const replacement = `/* TrackMyRMC: tar 8 async-iterable adapter */
    async function* archiveInput() {
        for await (const chunk of stream) {
            hash.update(chunk);
            yield chunk;
        }
    }
    await require('tar').extract({
        input: archiveInput(),
        cwd,
        filter,
        onEntry: require('./createFileTransform').createEntryResolver(name),
        strip: strip ?? 1,
        strict: true
    }, fileList);
    return hash.digest('hex');`;
const normalize = s => s.replace(/\s+/g, ' ').trim();
if (source.includes(marker)) {
  if (!normalize(source).includes(normalize(replacement))) throw new Error('Unexpected existing Expo tar adapter');
} else {
  const start = source.indexOf('async function extractNpmTarballAsync(');
  if (start < 0 || source.indexOf('async function extractNpmTarballAsync(', start + 1) >= 0) {
    throw new Error('Cannot identify pinned Expo extraction function');
  }
  const original = /const transformStream = new [^;\n]+;\s*transformStream\.on\(['"]data['"],\s*\(chunk\)\s*=>\s*\{\s*hash\.update\(chunk\);\s*\}\);\s*await pipeline\(stream,\s*transformStream,\s*\(0,\s*[^\n]+?\.extract\)\(\{\s*cwd,\s*filter,\s*onentry:\s*\(0,\s*[^\n]+?\.createEntryResolver\)\(name\),\s*strip:\s*strip\s*\?\?\s*1\s*\},\s*fileList\)\);\s*return hash\.digest\(['"]hex['"]\);/g;
  const matches = [...source.matchAll(original)];
  if (matches.length !== 1 || matches[0].index <= start) {
    throw new Error('Unexpected Expo CLI extraction implementation; refusing dependency patch');
  }
  const match = matches[0];
  fs.writeFileSync(file, source.slice(0, match.index) + replacement + source.slice(match.index + match[0].length));
}
console.log('Verified Expo CLI 54.0.27 tar 8.1.2 compatibility adapter');
