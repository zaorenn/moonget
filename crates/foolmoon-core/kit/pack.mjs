// Makes an app's installer out of a folder, and signs it when the release key is there.
//
//   node kit/pack.mjs <payload folder> <out folder> [--version 1.3.0]
//
// What the app is called comes from foolmoon.json in the folder this is run from:
//   { "id": "moonfiles", "name": "MoonFiles", "dir": "MoonFiles", "exe": "moonfiles.exe",
//     "aumid": "FoolMoon.MoonFiles" (this when it is left out),
//     "repo": "https://github.com/zaorenn/moonfiles", "license": "MIT", "showLicense": false }
// and the version from Cargo.toml, so there is one place that says it.
import { execFileSync } from 'node:child_process';
import { createHash, createPrivateKey, createPublicKey, sign, verify } from 'node:crypto';
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

/** The public half of FoolMoon's release key, as in the launcher's updater.rs. */
const KEY = 'dddaa1007d26ed9b8606584f2d61b883423fa2689a315d41f5609485fc9895fb';
const KIT = dirname(fileURLToPath(import.meta.url));

const args = process.argv.slice(2);
const opt = n => { const i = args.indexOf('--' + n); return i < 0 ? undefined : args.splice(i, 2)[1]; };
const asked = opt('version');
const [payload, out] = args.map(a => resolve(a));
if (!payload || !out) { console.error('usage: node kit/pack.mjs <payload folder> <out folder>'); process.exit(2); }

const app = JSON.parse(readFileSync('foolmoon.json', 'utf8'));
const version = asked ?? app.version ?? readFileSync('Cargo.toml', 'utf8').match(/^version\s*=\s*"([^"]+)"/m)?.[1];
if (!/^\d+\.\d+\.\d+(-[0-9a-z.]+)?$/i.test(version ?? '')) { console.error(`not a version: ${version}`); process.exit(1); }
if (!existsSync(join(payload, app.exe))) { console.error(`${app.exe} is not in ${payload}`); process.exit(1); }

// the list of files goes along, so an update and the uninstaller remove exactly what was put there
const files = [], folders = [];
const walk = rel => {
  for (const e of readdirSync(join(payload, rel), { withFileTypes: true })) {
    const p = rel ? rel + '\\' + e.name : e.name;
    if (e.isDirectory()) { walk(p); folders.push(p); } else if (p !== 'files.txt' && p !== 'folders.txt') files.push(p);
  }
};
walk('');
const wide = l => Buffer.from('\ufeff' + l.map(x => x + '\r\n').join(''), 'utf16le');
writeFileSync(join(payload, 'files.txt'), wide(files));
writeFileSync(join(payload, 'folders.txt'), wide(folders));

// (Tauri brings its own copy of NSIS, in a folder with or without the version in its name)
const tauri = join(process.env.LOCALAPPDATA ?? '', 'tauri');
const found = [process.env.MAKENSIS, ...(existsSync(tauri) ? readdirSync(tauri).filter(d => /^NSIS/i.test(d)).sort().reverse().map(d => join(tauri, d, 'makensis.exe')) : []), 'C:/Program Files (x86)/NSIS/makensis.exe', 'C:/Program Files/NSIS/makensis.exe'].find(p => p && existsSync(p));
if (!found) { console.error('NSIS is needed: winget install NSIS.NSIS, or set MAKENSIS'); process.exit(1); }
mkdirSync(out, { recursive: true });
const name = `${app.setup ?? app.name}_${version}_x64-setup.exe`, file = join(out, name);
// foolmoon.json "restart": [["moonfiles.exe", "--background"], …]: each that runs when the install begins is started again at its end
let restart = null;
if (Array.isArray(app.restart) && app.restart.length) {
  restart = join(out, `.${app.id}-restart.nsh`);
  const look = app.restart.map(([exe], i) => `  StrCpy $R4 "$INSTDIR\\${exe}"\n  Call Running\n  StrCpy $Restart${i} $R9`).join('\n');
  const run = app.restart.map(([exe, args = ''], i) => `  \${If} $Restart${i} = 1\n    Exec '"$INSTDIR\\${exe}" ${args}'\n  \${EndIf}`).join('\n');
  mkdirSync(out, { recursive: true });
  writeFileSync(restart, `${app.restart.map((_, i) => `Var Restart${i}`).join('\n')}\n!macro RESTART_LOOK\n${look}\n!macroend\n!macro RESTART_DO\n${run}\n!macroend\n`);
}
const def = { ID: app.id, AUMID: app.aumid ?? `FoolMoon.${app.name}`, NAME: app.name, VERSION: version, VERSION4: version.replace(/-.*/, '') + '.0', EXE: app.exe, DIR: app.dir, PAYLOAD: payload, OUT: file, KIT, ICON: [join(KIT, 'icons', app.id + '.ico'), join(KIT, 'setup.ico')].find(existsSync), REPO: app.repo, LICENSE: app.license, ...(app.showLicense ? { LEGAL: resolve('LICENSE') } : {}), ...(app.afterInstall ? { AFTER: app.afterInstall } : {}), ...(restart ? { RESTART: restart } : {}) };
execFileSync(found, ['/V2', '/WX', '/INPUTCHARSET', 'UTF8', ...Object.entries(def).map(([k, v]) => `/D${k}=${v}`), join(KIT, 'setup.nsi')], { stdio: 'inherit' });

const sha = createHash('sha256').update(readFileSync(file)).digest('hex');
writeFileSync(file + '.sha256', `${sha.toUpperCase()}  ${name}`);
const pem = process.env.UPDATE_SIGNING_KEY ?? '';
if (pem.includes('PRIVATE KEY')) {
  const msg = Buffer.from(`FoolMoon update\n${name}\n${sha}\n`), sig = sign(null, msg, createPrivateKey(pem));
  const pub = createPublicKey({ key: { kty: 'OKP', crv: 'Ed25519', x: Buffer.from(KEY, 'hex').toString('base64url') }, format: 'jwk' });
  if (!verify(null, msg, pub, sig)) { console.error('UPDATE_SIGNING_KEY is not FoolMoon’s release key; the launcher would refuse this installer.'); process.exit(1); }
  writeFileSync(file + '.sig', sig.toString('hex'));
} else if (process.env.GITHUB_REF_TYPE === 'tag') {
  console.error('UPDATE_SIGNING_KEY is not set; a release is not made without a signature.');
  process.exit(1);
}
console.log(`${basename(file)}  ${files.length} files  sha256 ${sha}${existsSync(file + '.sig') ? '  signed' : '  not signed'}`);
