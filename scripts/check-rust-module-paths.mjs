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

export function modulePathOverrides(source) {
  const literals = [];
  const comments = rustComments(source, (start, end) => literals.push({ start, end }));
  const code = source.split('');
  for (const { start, end } of [...comments, ...literals]) {
    for (let i = start; i < end; i++) {
      if (code[i] !== '\n') code[i] = ' ';
    }
  }
  const masked = code.join('');
  return [...masked.matchAll(/#\s*!?\s*\[\s*(?=(?:r#)?(?:path|cfg_attr)\b)/g)]
    .filter(({ 0: prefix, index }) => hasPathAttribute(masked, index + prefix.length))
    .map(({ index }) => source.slice(0, index).split('\n').length);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const repo = fileURLToPath(new URL('../', import.meta.url));
  const tracked = execFileSync('git', ['ls-files', '-z', '--', '*.rs'], { cwd: repo });
  for (const path of tracked.toString().split('\0').filter(Boolean)) {
    if (path.startsWith('vendor/')) continue;
    for (const line of modulePathOverrides(readFileSync(join(repo, path), 'utf8'))) {
      console.error(`${path}:${line}: use a conventional module or a Cargo dependency for this module`);
      process.exitCode = 1;
    }
  }
}
