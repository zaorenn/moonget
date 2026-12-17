// Writes the licences of everything a Rust program is built from into one file, and stops when one
// of them asks for more than its notice (a copyleft licence), so that none gets in unseen.
//
//   node kit/notices.mjs <package> <out file> [--own <file with notices that Cargo does not know>] [--allow GPL-3.0,…]
import { execFileSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';

const args = process.argv.slice(2);
const opt = n => { const i = args.indexOf('--' + n); return i < 0 ? undefined : args.splice(i, 2)[1]; };
const own = opt('own'), allow = (opt('allow') ?? '').split(',').filter(Boolean);
const [root, out] = args;
if (!root || !out) { console.error('usage: node kit/notices.mjs <package> <out file>'); process.exit(2); }

const meta = JSON.parse(execFileSync('cargo', ['metadata', '--format-version', '1', '--filter-platform', 'x86_64-pc-windows-msvc'], { maxBuffer: 1 << 30, encoding: 'utf8' }));
const pkgs = new Map(meta.packages.map(p => [p.id, p])), nodes = new Map(meta.resolve.nodes.map(n => [n.id, n]));
const mine = new Set(meta.workspace_members);
const seen = new Set(), todo = meta.packages.filter(p => mine.has(p.id) && root.split(',').includes(p.name)).map(p => p.id);
if (!todo.length) { console.error(`no package ${root} here`); process.exit(1); }
while (todo.length) {
  const id = todo.pop();
  if (seen.has(id)) continue;
  seen.add(id);
  // what only builds or tests the program is not in it
  for (const d of nodes.get(id)?.deps ?? []) if (d.dep_kinds.some(k => k.kind === null)) todo.push(d.pkg);
}

// one way to keep to each licence expression: every AND, and the mildest of every OR
const MILD = ['0BSD', 'Unlicense', 'CC0-1.0', 'MIT-0', 'MIT', 'Zlib', 'ISC', 'BSL-1.0', 'BSD-2-Clause', 'BSD-3-Clause', 'BSD-3-Clause-Clear', 'Apache-2.0', 'Unicode-3.0', 'Unicode-DFS-2016', 'NCSA', 'OFL-1.1', 'Ubuntu-font-1.0', 'CDLA-Permissive-2.0', 'bzip2-1.0.6', 'LicenseRef-UFL-1.0', 'FTL', 'IJG', 'libpng-2.0'];
const tokens = e => e.replace(/\//g, ' OR ').replace(/[()]/g, ' $& ').split(/\s+/).filter(Boolean);
/** The licences kept to, or null when one of them is not mild. */
function choose(e) {
  const t = tokens(e); let i = 0;
  const atom = () => {
    if (t[i] === '(') { i++; const r = or(); i++; return r; }
    let id = t[i++]; if (t[i] === 'WITH') { i += 2; }
    id = id.replace(/\+$/, '');
    return MILD.includes(id) || allow.includes(id) ? [id] : null;
  };
  const and = () => { let r = atom(); while (t[i] === 'AND') { i++; const b = atom(); r = r && b ? [...r, ...b] : null; } return r; };
  const or = () => { let r = and(); while (t[i] === 'OR') { i++; const b = and(); if (!r || (b && MILD.indexOf(b[0]) < MILD.indexOf(r[0]) && MILD.indexOf(b[0]) >= 0)) r = b ?? r; } return r; };
  return or();
}

const texts = new Map(), bad = [], list = [];
for (const id of [...seen].sort((a, b) => pkgs.get(a).name.localeCompare(pkgs.get(b).name))) {
  const p = pkgs.get(id);
  if (mine.has(id)) continue;
  const dir = dirname(p.manifest_path), ids = p.license ? choose(p.license) : null;
  let found = [];
  for (const d of [dir, dirname(dir), dirname(dirname(dir))]) {
    // (a crate inside a larger repository often leaves the text at its top)
    found = existsSync(d) ? readdirSync(d).filter(f => /^(un)?licen[cs]e|^copying|^notice|^copyright/i.test(f) && !/\.(rs|toml|json|html)$/i.test(f)) : [];
    if (found.length || !/[\\/]git[\\/]checkouts[\\/]/.test(dir)) { found = found.map(f => join(d, f)); break; }
  }
  if (!ids && !(p.license_file && allow.includes(p.name))) bad.push(`${p.name} ${p.version}: ${p.license ?? p.license_file ?? 'says nothing'}`);
  const where = p.repository ?? p.homepage ?? '';
  list.push(`${p.name} ${p.version}  ${p.license ?? 'see its text'}  ${where}${p.authors?.length ? `\n    ${p.authors.map(a => a.replace(/\s*<[^>]*>/, '')).join(', ')}` : ''}`);
  for (const f of found) {
    let t; try { t = readFileSync(f, 'utf8').replace(/\r\n/g, '\n').trim(); } catch { continue; }
    if (/apache license/i.test(t.slice(0, 400)) && /LICENSE-APACHE|apache/i.test(f) && found.length > 1 && ids && !ids.includes('Apache-2.0')) continue; // the other one is kept to
    const key = t.replace(/\s+/g, ' ');
    if (!texts.has(key)) texts.set(key, { t, who: [] });
    texts.get(key).who.push(p.name);
  }
}
if (bad.length) { console.error(`Not only a notice:\n  ${bad.join('\n  ')}`); process.exit(1); }
const line = '-'.repeat(80);
const body = [
  'This program contains the work of others, each under its own licence. First the list, then the', 'texts of the licences with the names they were given for.', '',
  ...(own && existsSync(own) ? [readFileSync(own, 'utf8').replace(/\r\n/g, '\n').trim(), '', line, ''] : []),
  ...list, '',
  ...[...texts.values()].flatMap(({ t, who }) => [line, [...new Set(who)].join(', '), line, '', t, '']),
].join('\n');
writeFileSync(out, body.replace(/\n/g, '\r\n'));
console.log(`${list.length} libraries, ${texts.size} licence texts -> ${out}`);
