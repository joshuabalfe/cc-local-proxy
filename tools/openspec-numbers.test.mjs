// Checks that every OpenSpec change is numbered cclp-<N>-<name> and that no
// two changes share a number. Run with `npm test`.
import { readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import assert from 'node:assert/strict';

const CHANGES = 'openspec/changes';
const ARCHIVE = join(CHANGES, 'archive');

const dirs = (path) => readdirSync(path).filter((name) => statSync(join(path, name)).isDirectory());

// Every change folder, active and archived. Archiving adds a YYYY-MM-DD- prefix.
const changes = () => [
  ...dirs(CHANGES)
    .filter((name) => name !== 'archive')
    .map((name) => ({ folder: join(CHANGES, name), name })),
  ...dirs(ARCHIVE).map((name) => ({
    folder: join(ARCHIVE, name),
    name: name.replace(/^\d{4}-\d{2}-\d{2}-/, ''),
  })),
];

const number = (name) => {
  const match = /^cclp-([1-9][0-9]*)-[a-z0-9]/.exec(name);
  return match ? Number(match[1]) : undefined;
};

test('every change is named cclp-<N>-<name>', () => {
  for (const { folder, name } of changes())
    assert.notEqual(number(name), undefined, `${folder} should be named cclp-<N>-<name>`);
});

test('no two changes share a number', () => {
  const seen = new Map();
  for (const { folder, name } of changes()) {
    const n = number(name);
    if (n === undefined) continue;
    assert.equal(seen.get(n), undefined, `${folder} reuses cclp-${n} (also ${seen.get(n)})`);
    seen.set(n, folder);
  }
});
