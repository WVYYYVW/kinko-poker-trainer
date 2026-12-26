// アプリの更新に使うファイルを確かめ、latest.json を作る。GitHub の Actions で動かす。
//   node scripts/latest.mjs make  <フォルダー>   署名を tauri.conf.json の公開鍵で確かめ、latest.json を書く
//   node scripts/latest.mjs notes                 今の版の「変わったこと」を出す
import { createHash, createPublicKey, verify } from 'node:crypto';
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const root = new URL('../', import.meta.url);
const conf = JSON.parse(readFileSync(new URL('src-tauri/tauri.conf.json', root), 'utf8')), { version } = conf;

function notes() {
  const text = readFileSync(new URL('CHANGELOG.md', root), 'utf8').replace(/\r\n/g, '\n');
  const part = text.split(/^## /m).slice(1).find((x) => x.split('\n')[0].trim() === version);
  if (!part) throw new Error(`CHANGELOG.md に ${version} がありません`);
  return part.slice(part.indexOf('\n')).trim();
}

/** minisign の署名を確かめる。鍵の取り違えや、署名の後の書き換えを、公開する前に見つける */
function check(file, sig) {
  const lines = (b64) => Buffer.from(b64.trim(), 'base64').toString('utf8').split(/\r?\n/);
  const key = Buffer.from(lines(conf.plugins.updater.pubkey)[1], 'base64'), s = lines(sig), one = Buffer.from(s[1], 'base64');
  if (one.subarray(0, 2).toString() !== 'ED' || !one.subarray(2, 10).equals(key.subarray(2, 10))) throw new Error(`${file}: 署名の鍵が、アプリに入れた公開鍵と違います`);
  const pub = createPublicKey({ format: 'der', type: 'spki', key: Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), key.subarray(10)]) });
  const body = one.subarray(10), comment = s[2].replace(/^trusted comment: /, '');
  if (!verify(null, createHash('blake2b512').update(readFileSync(file)).digest(), pub, body)) throw new Error(`${file}: 署名が合いません`);
  if (!verify(null, Buffer.concat([body, Buffer.from(comment)]), pub, Buffer.from(s[3], 'base64'))) throw new Error(`${file}: 署名の説明が合いません`);
  if (!comment.split('\t').some((x) => x === `version:${version}`)) throw new Error(`${file}: 署名に版 ${version} が入っていません (${comment})`);
}

function make(folder) {
  const files = readdirSync(folder), url = `${conf.plugins.updater.endpoints[0].split('/releases/')[0]}/releases/download/v${version}/`;
  const one = (end) => {
    const name = files.find((f) => f.endsWith(end) && f.includes(`_${version}_`));
    if (!name) throw new Error(`${end} がありません`);
    const signature = readFileSync(join(folder, name + '.sig'), 'utf8').trim();
    check(join(folder, name), signature);
    return { signature, url: url + encodeURIComponent(name) };
  };
  const mac = one('_universal.app.tar.gz');
  const out = { version, notes: notes(), pub_date: new Date().toISOString(), platforms: { 'windows-x86_64': one('_x64-setup.exe'), 'darwin-aarch64': mac, 'darwin-x86_64': mac } };
  writeFileSync(join(folder, 'latest.json'), JSON.stringify(out, null, 2) + '\n');
  console.log(`latest.json: ${version}、署名はどれも正しい`);
}

const [what, folder] = process.argv.slice(2);
if (what === 'make' && folder) make(folder);
else if (what === 'notes') console.log(notes());
else { console.error('使い方: node scripts/latest.mjs make <フォルダー> | notes'); process.exit(1); }
