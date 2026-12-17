// MoonGet → MoonGet, the FoolMoon download manager. Run once in the repository's root: node scripts/rebrand.mjs
// Names the user sees, files, crates and the host's registration change; the aria2 wire words of the original ("hd*" fields
// and "hd." methods) stay, so MoonFiles and any aria2 client keep speaking to it. The original's copyright stays (LICENSE, NOTICE).
import { existsSync, readdirSync, readFileSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const moves = [
  ['crates/moonget/moonget.rc', 'crates/moonget/moonget.rc'],
  ['crates/moonget/moonget.ico', 'crates/moonget/moonget.ico'],
  ['crates/moonget', 'crates/moonget'],
  ['crates/mg-engine', 'crates/mg-engine'],
  ['crates/mg-torrent', 'crates/mg-torrent'],
  ['assets/moonget-256.png', 'assets/moonget-256.png'],
  ['assets/moonget.ico', 'assets/moonget.ico'],
  ['assets/moonget.png', 'assets/moonget.png'],
  ['assets/moonget.svg', 'assets/moonget.svg'],
];
for (const [a, b] of moves) if (existsSync(a)) renameSync(a, b);
// the original's store listing and its pictures are its own
for (const d of ['store', 'tools/store_pictures.py']) rmSync(d, { recursive: true, force: true });

const words = [
  // registrations first: they hold the other words
  ['com.foolmoon.moonget', 'com.foolmoon.moonget'],
  ['moonget@foolmoon', 'moonget@foolmoon'],
  ['MoonGet.Torrent', 'MoonGet.Torrent'],
  ['MoonGet.Magnet', 'MoonGet.Magnet'],
  ['MoonGetTest-', 'MoonGetTest-'],
  ['mg-engine', 'mg-engine'], ['mg_engine', 'mg_engine'],
  ['mg-torrent', 'mg-torrent'], ['mg_torrent', 'mg_torrent'],
  ['MoonGet', 'MoonGet'], ['MoonGet', 'MoonGet'], ['moonget', 'moonget'],
  ['show_in_moonfiles', 'show_in_moonfiles'],
  // host.json as MoonFiles writes it
  ['path("MoonFiles")', 'path("MoonFiles")'],
  ['pub moonfiles:', 'pub moonfiles:'], ['p.moonfiles', 'p.moonfiles'], ['moonfiles: path', 'moonfiles: path'],
  ['moonfiles.exe', 'moonfiles.exe'], ['"MoonFiles"', '"MoonFiles"'],
  ['github.com/zaorenn/moonfiles', 'github.com/zaorenn/moonfiles'],
  ['github.com/zaorenn/moonget', 'github.com/zaorenn/moonget'], ['zaorenn/moonget', 'zaorenn/moonget'],
  ['MoonFiles', 'MoonFiles'],
  ['VALUE "CompanyName", "FoolMoon"', 'VALUE "CompanyName", "FoolMoon"'],
  ['VALUE "LegalCopyright", "MIT, zaorenn; Özer Güzel (gelenmedya)"', 'VALUE "LegalCopyright", "MIT, zaorenn; Özer Güzel (gelenmedya)"'],
];
const text = /\.(rs|toml|md|rc|json|js|html|css|mjs|py|yml|yaml|svg|txt|lock)$/;
const skip = new Set(['.git', 'target', 'vendor', 'LICENSE', 'NOTICE']);
const walk = d => readdirSync(d).flatMap(n => skip.has(n) ? [] : statSync(join(d, n)).isDirectory() ? walk(join(d, n)) : [join(d, n)]);
let changed = 0;
for (const f of walk('.')) {
  if (!text.test(f)) continue;
  const was = readFileSync(f, 'utf8');
  let s = was;
  for (const [a, b] of words) s = s.split(a).join(b);
  if (s !== was) { writeFileSync(f, s); changed++; }
}
console.log(`${changed} files`);
