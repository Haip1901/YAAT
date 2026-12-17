// Usage: node scripts/bump.mjs patch|minor|major|X.Y.Z   (small fix -> patch, new feature -> minor)
// Updates the version in every place, so they never drift apart.
import { readFileSync, writeFileSync, existsSync } from 'node:fs';

const kind = process.argv[2];
if (!['patch', 'minor', 'major'].includes(kind) && !/^\d+\.\d+\.\d+$/.test(kind ?? '')) {
  console.error('Usage: node scripts/bump.mjs patch|minor|major|X.Y.Z');
  process.exit(1);
}

const conf = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8'));
let [maj, min, pat] = conf.version.split('.').map(Number);
if (/^\d+/.test(kind)) [maj, min, pat] = kind.split('.').map(Number);
else if (kind === 'major') { maj++; min = 0; pat = 0; }
else if (kind === 'minor') { min++; pat = 0; }
else pat++;
const next = `${maj}.${min}.${pat}`;

function edit(file, fn) {
  if (!existsSync(file)) return;
  writeFileSync(file, fn(readFileSync(file, 'utf8')));
  console.log('updated', file);
}
const json = (s) => s.replace(/("version":\s*")[^"]+(")/, `$1${next}$2`);
edit('src-tauri/tauri.conf.json', json);
edit('package.json', json);
edit('ui/package.json', json);
edit('src-tauri/Cargo.toml', (s) => s.replace(/^version = "[^"]+"/m, `version = "${next}"`));
console.log(`\n${conf.version} -> ${next}\nNext: cargo check -p yaat; git add -A; git commit -m "v${next}"; git tag v${next}; git push; git push --tags`);
