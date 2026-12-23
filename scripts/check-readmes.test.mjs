import assert from 'node:assert/strict';
import test from 'node:test';
import { checkReadmes } from './check-readmes.mjs';

function audit(files) {
  return checkReadmes(new Set(Object.keys(files)), path => files[path]);
}

test('resolves local links against each tracked document', () => {
  assert.deepEqual(audit({
    'docs/README.md': '[`guide`](../guide%20book.md?raw#top) ![diagram](./images/a.svg) [home](../)',
    'guide book.md': '',
    'docs/images/a.svg': '',
    'AGENTS.md': '[docs](docs/) [top](#top) [site](https://mxr.sh) [template](__URL__)',
    'CONTRIBUTING.md': '[guide]: <guide book.md>',
    'other.md': '[ignored](missing)',
  }), { count: 3, errors: [] });
});

test('reports broken links, images, references and invalid escapes with line numbers', () => {
  assert.deepEqual(audit({
    'docs/AGENTS.md': '[one](no.md#here)\n<img src="x.svg">\n[link]: path\n[bad](%ZZ)',
  }).errors, [
    'docs/AGENTS.md:1: missing link target no.md',
    'docs/AGENTS.md:2: missing link target x.svg',
    'docs/AGENTS.md:3: missing link target path',
    'docs/AGENTS.md:4: invalid link encoding %ZZ',
  ]);
});

test('ignores example links but checks shell commands in code fences', () => {
  assert.deepEqual(audit({
    'README.md': '`[sample](missing)`\n~~~md\n[example](missing)\n~~~\n```sh\n./scripts/test\n```',
  }).errors, ['README.md:6: missing script ./scripts/test']);
});

test('resolves npm tasks and script files from the directory of each command', () => {
  const manifest = JSON.stringify({ scripts: { test: 'node --test', build: 'tsc' } });
  assert.deepEqual(audit({
    'site/package.json': manifest,
    'clients/cli/package.json': manifest,
    'clients/cli/README.md': 'npm test\nnpm --prefix ../../site run build',
    'scripts/check': '',
    'README.md': '```sh\n(cd site && npm test)\n./scripts/check\ncd site\nnpm run build\n```\n`npm --prefix site test`',
    'CONTRIBUTING.md': 'npm --prefix site run unknown\nnpm --prefix app test',
  }).errors, [
    'CONTRIBUTING.md:1: npm --prefix site run unknown missing in site/package.json',
    'CONTRIBUTING.md:2: npm --prefix app test missing in app/package.json',
  ]);
});

test('checks package names rather than binary names and flags personal paths', () => {
  assert.deepEqual(audit({
    'core/foo/Cargo.toml': '[package]\nname = "foo"\n[[bin]]\nname = "bar"',
    'scripts/cargo-test': '',
    'README.md': 'cargo test -p foo\ncargo build --locked --package=bar\n/home/person/code/mxr\nscripts/cargo-test -p missing',
  }).errors, [
    'README.md:2: missing Cargo package bar',
    'README.md:3: replace the personal home directory with a portable path',
    'README.md:4: missing Cargo package missing',
  ]);
});

test('resolves root-relative and balanced parenthesised destinations from nested documents', () => {
  assert.deepEqual(audit({
    'docs/README.md': '[home](/) [intro](/guide.md) [draft](/docs/(draft).md) [deep](a(b(c)).md "title")[absent](x(y).md)',
    'guide.md': '',
    'docs/(draft).md': '',
    'docs/a(b(c)).md': '',
  }).errors, ['docs/README.md:1: missing link target x(y).md']);
});

test('flags personal paths in nested entry documents', () => {
  assert.deepEqual(audit({
    'docs/AGENTS.md': '/Users/example/project',
    'clients/app/CONTRIBUTING.md': '/home/example/project',
  }).errors, [
    'docs/AGENTS.md:1: replace the personal home directory with a portable path',
    'clients/app/CONTRIBUTING.md:1: replace the personal home directory with a portable path',
  ]);
});
