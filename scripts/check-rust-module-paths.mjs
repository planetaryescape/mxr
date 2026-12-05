import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { rustComments } from './comment-ratchet.mjs';

export function modulePathOverrides(source) {
  const literals = [];
  const comments = rustComments(source, (start, end) => literals.push({ start, end }));
  const code = source.split('');
  for (const { start, end } of [...comments, ...literals]) {
    for (let i = start; i < end; i++) {
      if (code[i] !== '\n') code[i] = ' ';
    }
  }
  return Array.from(
    code.join('').matchAll(/#\s*\[\s*(?:path\s*=|cfg_attr\s*\([^\]]*?\bpath\s*=)/g),
    ({ index }) => source.slice(0, index).split('\n').length,
  );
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
