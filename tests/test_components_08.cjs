// Run from the repository with node --test tests/test_components_08.cjs.
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const test = require('node:test');
const crypto = require('node:crypto');
const root = path.resolve(__dirname, '..');
const read = (...p) => fs.readFileSync(path.join(root, ...p), 'utf8');
const readKit = version => JSON.parse(read('version', version, 'universal-vpn', 'BUILD-INFO.json')).images;
const source = readKit('0.77b');
const target = readKit('0.8b');
const rsc = read('scripts', 'prepare-components-08.rsc');
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const rows = new Map(Array.from(rsc.matchAll(/^:if \(\$current="([a-f0-9]{64})"\) do=\{ :set params "([^"]+)" \}$/gm),
  m => [m[1], m[2].split(' ')]));
test('Only the four matching upstream images are allowed', () => {
  assert.deepEqual([...rows.keys()].sort(), Object.values(source).map(v => v.image_id).sort());
  assert.equal((rsc.match(/^\/container shell /gm)||[]).length, 1);
  assert(!/\/container (?:add|remove|set|stop|start)\b|\/import\b|\/ip firewall/.test(rsc));
  assert(rsc.includes('Only official 0.77b images'));
  assert(rsc.length < 65535);
});
for (const [file, info] of Object.entries(target)) {
  test(file+' pins the correct OCI layer and two pairs of executable hashes', () => {
    const row = rows.get(source[file].image_id);
    const field = file.endsWith('-upx.tar') ? 'packed_' : '';
    const pair = v => [v[field+'core_sha256'], v[field+'panel_sha256']];
    assert.equal(row.length, 9);
    assert.deepEqual(row.slice(0, 3), [file, String(info.bytes), info.sha256]);
    assert.match(row[3], /^[0-9a-f]{64}$/);
    assert.deepEqual(row.slice(4,8), [...pair(source[file]), ...pair(info)]);
    assert(Number(row[8])*1024 > info.sizes.panel+info.sizes.core);
    const local = path.join(root,'output','release-0.8b',file);
    if (fs.existsSync(local)) {
      const tar=fs.readFileSync(local);
      assert.equal(sha(tar), info.sha256);
      assert(tar.includes('blobs/sha256/'+row[3]));
    }
  });
}
test('Only verified candidates in the local update slots become visible', () => {
  const sh = Array.from(rsc.matchAll(/^:set program \(\$program \. (".*")\)$/gm),
    m => JSON.parse(m[1].replaceAll('\\$', '$'))).join('');
  assert(sh.includes('https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/$1'));
  assert(sh.includes('flock -n'));
  assert(sh.includes('$(hash "$arc")'));
  assert(sh.indexOf('Invalid archive') < sh.indexOf('tar -xOf'));
  assert(sh.indexOf('Invalid binaries') < sh.indexOf('then publish mihomo'));
  assert(sh.includes('then publish panel'));
  assert(!sh.includes('/etc/mihomo/') && !sh.includes('native/edit'));
});
