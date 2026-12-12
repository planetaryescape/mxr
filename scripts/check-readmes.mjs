import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { join, posix } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

function linkDestination(raw) {
  if (raw.startsWith('<')) return raw.slice(1, -1);
  let depth = 0;
  for (let i = 0; i < raw.length; i++) {
    if (raw[i] === '\\') i++;
    else if (raw[i] === '(') depth++;
    else if (raw[i] === ')' && depth-- === 0) return raw.slice(0, i);
  }
  return raw;
}

export function checkReadmes(files, read) {
  const docs = [...files].filter(path => /(^|\/)(README|AGENTS|CONTRIBUTING)\.md$/.test(path));
  const targets = new Set(['.', ...files]);
  const packages = new Set();
  for (const path of files) {
    if (posix.basename(path) === 'Cargo.toml') {
      const pkg = read(path).split(/^\[package\]\s*$/m)[1]?.split(/^\[/m)[0];
      const name = pkg?.match(/^name\s*=\s*["']([^"']+)["']/m)?.[1];
      if (name) packages.add(name);
    }
    for (let dir = posix.dirname(path); dir !== '.'; dir = posix.dirname(dir)) targets.add(dir);
  }
  const errors = [];
  for (const doc of docs) {
    let base = posix.dirname(doc);
    while (base !== '.' && !files.has(posix.join(base, 'package.json'))) base = posix.dirname(base);
    let cwd = base;
    let fence;
    for (const [index, line] of read(doc).split('\n').entries()) {
      const fail = message => errors.push(`${doc}:${index + 1}: ${message}`);
      const marker = line.match(/^\s*(`{3,}|~{3,})/)?.[1];
      if (marker) {
        if (!fence || marker.startsWith(fence)) {
          fence = fence ? undefined : marker;
          cwd = base;
        }
        continue;
      }
      if (!fence) {
        const prose = line.replace(/`[^`]*`/g, '');
        for (const [, raw] of prose.matchAll(/(?:\]\(\s*|^\s*\[[^\]]+\]:\s*|(?:href|src)=["'])(?=(<[^>]+>|[^\s"']+))/gi)) {
          const path = linkDestination(raw).split(/[?#]/)[0].replace(/\\([()])/g, '$1');
          if (!path || /^(?:[a-z][\w+.-]*:|\/\/|__)/i.test(path)) continue;
          try {
            const decoded = decodeURIComponent(path);
            const target = posix.isAbsolute(decoded)
              ? posix.normalize(decoded).slice(1).replace(/\/$/, '') || '.'
              : posix.join(posix.dirname(doc), decoded).replace(/\/$/, '');
            if (!targets.has(target)) fail(`missing link target ${path}`);
          } catch {
            fail(`invalid link encoding ${path}`);
          }
        }
      }
      if (/\/(Users|home)\/[\w.-]+\//.test(line)) {
        fail('replace the personal home directory with a portable path');
      }
      let commandDir = cwd;
      if (fence) {
        const cd = line.match(/^\s*\(?cd\s+([.\w/-]+)/)?.[1];
        if (cd && cd !== 'mxr') {
          commandDir = posix.join(cwd, cd);
          if (!line.trimStart().startsWith('(')) cwd = commandDir;
        }
      }
      for (const [, name] of line.matchAll(/\b(?:cargo\s+[\w-]+|scripts\/cargo-test)\s+(?:[\w.-]+\s+)*?(?:-p\s+|--package[=\s]+)([\w-]+)/g)) {
        if (!packages.has(name)) fail(`missing Cargo package ${name}`);
      }
      for (const [command, prefix, name] of line.matchAll(/\bnpm\s+(?:--prefix[=\s]+([.\w/-]+)\s+)?(?:run\s+([\w:.-]+)|test\b)/g)) {
        const manifest = posix.join(commandDir, prefix ?? '', 'package.json');
        if (!files.has(manifest) || !Object.hasOwn(JSON.parse(read(manifest)).scripts ?? {}, name ?? 'test')) {
          fail(`${command} missing in ${manifest}`);
        }
      }
      for (const [, path] of line.matchAll(/(?:^|[\s`"])((?:[\w.-]+\/)*(?:scripts|infra)\/[\w./-]+)/g)) {
        const target = path.replace(/\.$/, '');
        if (!files.has(posix.join(commandDir, target))) fail(`missing script ${target}`);
      }
    }
  }
  return { count: docs.length, errors };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const repo = fileURLToPath(new URL('../', import.meta.url));
  const tracked = execFileSync('git', ['ls-files', '-z'], { cwd: repo, encoding: 'utf8' });
  const files = new Set(tracked.split('\0').filter(path => path && existsSync(join(repo, path))));
  const { count, errors } = checkReadmes(files, path => readFileSync(join(repo, path), 'utf8'));
  for (const error of errors) console.error(error);
  console.log(`Checked ${count} entry documents, ${errors.length} errors`);
  if (errors.length) process.exitCode = 1;
}
