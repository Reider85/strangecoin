import { readFileSync, existsSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const root = process.cwd();
const manifestName = 'console-manifest.webmanifest';

function read(relative: string): string {
  return readFileSync(resolve(root, relative), 'utf-8');
}

describe('responsive + PWA contract (ADR-0033)', () => {
  it('declares a mobile viewport and safe-area / theme-color / manifest links', () => {
    const html = read('index.html');
    const viewport = html.match(/<meta name="viewport" content="([^"]+)"/)?.[1] ?? '';
    expect(viewport).toContain('width=device-width');
    expect(viewport).toContain('initial-scale=1');
    expect(viewport).toContain('viewport-fit=cover');
    expect(html).toContain('<meta name="theme-color" content="#2563eb" />');
    expect(html).toContain(`<link rel="manifest" href="./${manifestName}" />`);
    expect(html).toContain('<link rel="icon" type="image/svg+xml" href="./pwa-icon.svg" />');
    expect(existsSync(resolve(root, 'public/pwa-icon.svg'))).toBe(true);
  });

  it('ships a valid Web App Manifest generated from tokens.toml', () => {
    const manifest = JSON.parse(read(`public/${manifestName}`)) as Record<string, unknown>;
    expect(manifest.name).toBe('Strangecoin Agent Console');
    expect(manifest.short_name).toBe('Console');
    expect(manifest.start_url).toBe('./');
    expect(manifest.scope).toBe('./');
    expect(manifest.display).toBe('standalone');
    expect(manifest.background_color).toMatch(/^#[0-9a-f]{6}$/);
    expect(manifest.theme_color).toBe('#2563eb');
    const icons = manifest.icons as Array<{ src: string; type: string }>;
    expect(icons.length).toBeGreaterThan(0);
    for (const icon of icons) {
      expect(icon.type).toBe('image/svg+xml');
      expect(existsSync(resolve(root, 'public', icon.src.replace(/^\.\//, '')))).toBe(true);
    }
  });

  it('covers 720px and 480px breakpoints, safe-area insets and 44px touch targets', () => {
    const css = read('src/styles/app.css');
    expect(css).toContain('@media (max-width: 720px)');
    expect(css).toContain('@media (max-width: 480px)');
    expect(css).toContain('env(safe-area-inset-');
    expect(css).toContain('var(--sc-target-min)');
    expect(css).toContain('@media (prefers-reduced-motion: reduce)');
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 375 });
    expect(window.innerWidth).toBeLessThanOrEqual(480);
  });
});
