// Expo CLI 54.0.27 calls tar 7's stream-based extraction API. Keep patched
// tar 8 and migrate only this exact, reviewed caller. Fail closed on drift.
const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const { createRequire } = require('node:module');
const cliPackage = require.resolve('@expo/cli/package.json');
const cliRequire = createRequire(cliPackage);
const cliVersion = JSON.parse(fs.readFileSync(cliPackage, 'utf8')).version;
const tarVersion = JSON.parse(fs.readFileSync(cliRequire.resolve('tar/package.json'), 'utf8')).version;
if (cliVersion !== '54.0.27' || tarVersion !== '8.1.2') {
  throw new Error('Review Expo tar compatibility adapter for changed dependencies');
}
if (Number(process.versions.node.split('.')[0]) < 22) {
  throw new Error('The security-patched tar 8 requires Node.js 22 or newer');
}
const file = path.join(path.dirname(cliPackage), 'build/src/utils/npm.js');
const original = `    const transformStream = new (_stream()).PassThrough();
    transformStream.on('data', (chunk)=>{
        hash.update(chunk);
    });
    await pipeline(stream, transformStream, (0, _tar().extract)({
        cwd,
        filter,
        onentry: (0, _createFileTransform.createEntryResolver)(name),
        strip: strip ?? 1
    }, fileList));`;
const replacement = `    const transformStream = new (_stream()).Transform({
        transform(chunk, encoding, callback) {
            hash.update(chunk);
            callback(null, chunk);
        }
    });
    try {
        await Promise.all([
            (0, _tar().extract)({
                input: transformStream,
                cwd,
                filter,
                onentry: (0, _createFileTransform.createEntryResolver)(name),
                strip: strip ?? 1
            }, fileList),
            pipeline(stream, transformStream)
        ]);
    } finally {
        stream.destroy();
        transformStream.destroy();
    }`;
const source = fs.readFileSync(file, 'utf8');
const normalized = source.replace(replacement, original);
const hash = crypto.createHash('sha256').update(normalized).digest('hex');
if (hash !== '2d2e70e60b45b7a6f5e5ca8b950a7daa40ca2004632bedf77f1f78323d84ebc7' ||
    normalized.split(original).length !== 2) {
  throw new Error('Unexpected Expo npm.js; refusing an unreviewed dependency patch');
}
if (source === normalized) fs.writeFileSync(file, normalized.replace(original, replacement));
console.log('Verified Expo CLI 54.0.27 tar 8 extraction compatibility adapter');
