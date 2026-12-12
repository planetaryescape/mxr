import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { rustComments } from './comment-ratchet.mjs';

function hasPathAttribute(code, offset) {
  const attribute = /\s*(?:(?:r#)?path\s*=|(?:r#)?cfg_attr\s*\()/y;
  attribute.lastIndex = offset;
  const match = attribute.exec(code);
  if (!match) return false;
  if (match[0].endsWith('=')) return true;

  const delimiters = /[()[\]{},]/g;
  delimiters.lastIndex = attribute.lastIndex;
  let depth = 0;
  for (let token; (token = delimiters.exec(code)); ) {
    if ('([{'.includes(token[0])) {
      depth++;
    } else if (')]}'.includes(token[0])) {
      if (depth-- === 0) break;
    } else if (depth === 0 && hasPathAttribute(code, delimiters.lastIndex)) {
      return true;
    }
  }
  return false;
}

function maskRust(source) {
  const literals = [];
  const comments = rustComments(source, (start, end) => literals.push({ start, end }));
  const code = source.split('');
  for (const { start, end } of [...comments, ...literals]) {
    for (let i = start; i < end; i++) {
      if (code[i] !== '\n') code[i] = ' ';
    }
  }
  return code.join('');
}

export function modulePathOverrides(source) {
  const masked = maskRust(source);
  return [...masked.matchAll(/#\s*!?\s*\[\s*(?=(?:r#)?(?:path|cfg_attr)\b)/g)]
    .filter(({ 0: prefix, index }) => hasPathAttribute(masked, index + prefix.length))
    .map(({ index }) => source.slice(0, index).split('\n').length);
}

export function handlerDependencies(files) {
  const moduleOpen = /(?:(#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]\s*)?(?:pub(?:\s*\([^)]*\))?\s+)?\bmod\s+\w+\s*)?\{/;
  const paths = /\b(crate\s*::\s*handler\s*::|(?:super\s*::\s*)+)(\w+|\{[^;]+\})/;
  const tokens = new RegExp([moduleOpen.source, '}', paths.source].join('|'), 'g');
  const graph = new Map();
  const sources = [];
  for (const [path, source] of files) {
    const parts = path.split('/');
    const name = parts[0].replace(/\.rs$/, '');
    if (name === 'mod' || parts.some(part => /^(?:tests|test_support|\w+_tests)(?:\.rs)?$/.test(part))) continue;
    if (!graph.has(name)) graph.set(name, new Set());
    const depth = parts.length - Number(parts.at(-1) === 'mod.rs');
    sources.push({ name, depth, source });
  }
  for (const { name, depth, source } of sources) {
    const code = maskRust(source);
    const scopes = [{ depth, test: false }];
    for (const [token, test, prefix, members] of code.matchAll(tokens)) {
      const scope = scopes.at(-1);
      if (token === '}') {
        scopes.pop();
        continue;
      }
      if (!prefix) {
        scopes.push({ depth: scope.depth + Number(token !== '{'), test: scope.test || Boolean(test) });
        continue;
      }
      if (scope.test) continue;
      if (prefix.startsWith('super') && prefix.split('::').length - 1 !== scope.depth) continue;
      const top = members.replace(/(\w+)\s*::\s*\{[^{}]*\}/g, '$1');
      for (const [, target] of top.matchAll(/(?:^|[,{])\s*(\w+)/g)) {
        if (name !== target && graph.has(target)) graph.get(name).add(target);
      }
    }
  }
  return graph;
}

export function dependencyCycles(graph) {
  const visited = new Set();
  const stack = [];
  const cycles = [];
  function visit(name) {
    if (stack.includes(name)) {
      cycles.push([...stack.slice(stack.indexOf(name)), name]);
      return;
    }
    if (visited.has(name)) return;
    visited.add(name);
    stack.push(name);
    for (const next of graph.get(name)) visit(next);
    stack.pop();
  }
  for (const name of graph.keys()) visit(name);
  return cycles;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const repo = fileURLToPath(new URL('../', import.meta.url));
  const tracked = execFileSync('git', ['ls-files', '-z', '--', '*.rs'], { cwd: repo });
  const handlers = new Map();
  const root = 'crates/daemon/src/handler/';
  for (const path of tracked.toString().split('\0').filter(Boolean)) {
    if (path.startsWith('vendor/')) continue;
    const source = readFileSync(join(repo, path), 'utf8');
    if (path.startsWith(root)) handlers.set(path.slice(root.length), source);
    for (const line of modulePathOverrides(source)) {
      console.error(`${path}:${line}: use a conventional module or a Cargo dependency for this module`);
      process.exitCode = 1;
    }
  }
  const graph = handlerDependencies(handlers);
  const cycles = dependencyCycles(graph);
  console.log(`Handler imports: ${graph.size} modules, ${cycles.length} cycles found`);
  for (const cycle of cycles) {
    console.error(`Handler dependency cycle: ${cycle.join(' -> ')}`);
    process.exitCode = 1;
  }
}
