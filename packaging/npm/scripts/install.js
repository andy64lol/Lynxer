#!/usr/bin/env node
// Download the release binary matching this platform. Kept dependency-free:
// Node's built-in fetch and fs are enough for a single release asset.
const fs = require('fs');
const path = require('path');
const version = require('../package.json').version;

const os = { linux: 'linux', win32: 'windows', darwin: 'darwin' }[process.platform];
const arch = { x64: 'amd64', arm64: 'arm64' }[process.arch];
if (!os || !arch) {
  console.error(`wynxer: unsupported platform ${process.platform}/${process.arch}`);
  process.exit(1);
}
if (os === 'darwin') {
  console.error('wynxer: macOS builds are not published yet');
  process.exit(1);
}

const ext = process.platform === 'win32' ? '.exe' : '';
const url = `https://github.com/andy64lol/Lynxer/releases/download/v${version}/wynxer-${os}-${arch}${ext}`;
const target = path.join(__dirname, '..', 'bin', `wynxer${ext}`);

(async () => {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`download failed: ${response.status} ${url}`);
  fs.mkdirSync(path.dirname(target), { recursive: true });
  fs.writeFileSync(target, Buffer.from(await response.arrayBuffer()), { mode: 0o755 });
  console.log(`wynxer: installed ${target}`);
})().catch((error) => {
  console.error(`wynxer: ${error.message}`);
  process.exit(1);
});
