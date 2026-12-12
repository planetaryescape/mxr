import assert from 'node:assert/strict';
import test from 'node:test';
import { dependencyCycles, handlerDependencies, modulePathOverrides } from './check-rust-module-paths.mjs';

test('detects ordinary and conditional Rust module path attributes', () => {
  assert.deepEqual(modulePathOverrides([
    '#[path = "../other/src/lib.rs"]',
    'mod a;',
    '# [cfg_attr(unix,',
    '    path /* configured */ = "unix.rs")]',
    'mod b;',
    '#[cfg_attr(any(unix, windows), allow(dead_code), cfg_attr(unix, r#path = "unix.rs"))]',
    'mod c;',
    '#[r#path = "raw.rs"] mod raw;',
    'mod inner { #![path = "subdir"] mod child; }',
  ].join('\n')), [1, 3, 6, 8, 9]);
});

test('ignores source examples and legal module declarations', () => {
  assert.deepEqual(modulePathOverrides([
    '/// #[path = "docs.rs"]',
    '/* #[path = "comment.rs"] */',
    'const EXAMPLE: &str = r#"#[path = "example.rs"]"#;',
    '#[cfg_attr(unix, allow(dead_code))]',
    '#[cfg_attr(path = "feature", allow(dead_code))]',
    '#[cfg_attr(any(path = "feature", unix), cfg_attr(path = "other", allow(dead_code)))]',
    'mod ordinary;',
  ].join('\n')), []);
});

test('finds a transitive cycle through a grouped import and a nested file', () => {
  const graph = handlerDependencies(new Map([
    ['desk.rs', 'use super::{helper, mail::{self, Message}};'],
    ['mail/mod.rs', 'mod list;'],
    ['mail/list.rs', 'use super::super::labels::Label;'],
    ['labels.rs', 'fn load() { crate::handler::desk::load() }'],
    ['helper.rs', 'pub fn help() {}'],
  ]));
  assert.deepEqual([...graph.get('desk')], ['helper', 'mail']);
  assert.deepEqual(dependencyCycles(graph), [['desk', 'mail', 'labels', 'desk']]);
});

test('ignores test modules, strings, comments and references within a handler', () => {
  const graph = handlerDependencies(new Map([
    ['inbox.rs', 'use super::mail;'],
    ['mail/mod.rs', [
      '// super::inbox::load()',
      'const EXAMPLE: &str = "use super::inbox;";',
      '#[cfg(test)]',
      'mod tests {',
      '    use crate::handler::inbox;',
      '}',
    ].join('\n')],
    ['mail/list.rs', 'use super::inbox;'],
    ['mail/tests.rs', 'use crate::handler::inbox;'],
  ]));
  assert.deepEqual([...graph.get('mail')], []);
  assert.deepEqual(dependencyCycles(graph), []);
});
