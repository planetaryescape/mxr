import assert from 'node:assert/strict';
import test from 'node:test';
import { modulePathOverrides } from './check-rust-module-paths.mjs';

test('detects ordinary and conditional Rust module path attributes', () => {
  assert.deepEqual(modulePathOverrides([
    '#[path = "../other/src/lib.rs"]',
    'mod a;',
    '# [cfg_attr(unix,',
    '    path /* configured */ = "unix.rs")]',
    'mod b;',
  ].join('\n')), [1, 3]);
});

test('ignores source examples and legal module declarations', () => {
  assert.deepEqual(modulePathOverrides([
    '/// #[path = "docs.rs"]',
    '/* #[path = "comment.rs"] */',
    'const EXAMPLE: &str = r#"#[path = "example.rs"]"#;',
    '#[cfg_attr(unix, allow(dead_code))]',
    'mod ordinary;',
  ].join('\n')), []);
});
