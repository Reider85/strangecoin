//! BF-S4-P06: production web-console paths carry no loopback literals.
//! Operator URLs live in the runtime sidecar / VITE_* build fallbacks; the
//! dev-only Vite proxy and tests/docs are intentionally out of scope.

import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';

const root = process.cwd();
const scanned = ['src', 'public'];
const loopback = /127\.0\.0\.1|localhost/;

function files(dir: string): string[] {
  const found: string[] = [];
  for (const entry of readdirSync(join(root, dir))) {
    const path = join(dir, entry);
    if (statSync(join(root, path)).isDirectory()) {
      found.push(...files(path));
    } else if (/\.(ts|tsx|css|json|html)$/.test(entry)) {
      found.push(path);
    }
  }
  return found;
}

describe('no loopback literals in the console production path', () => {
  it('has zero 127.0.0.1/localhost occurrences in src/ and public/', () => {
    const violations: string[] = [];
    for (const file of scanned.flatMap(files)) {
      readFileSync(join(root, file), 'utf8').split(/\r?\n/).forEach((line, index) => {
        if (loopback.test(line)) violations.push(`${relative(root, file)}:${index + 1}: ${line.trim()}`);
      });
    }
    expect(violations).toEqual([]);
  });
});
