import { createSignal } from 'solid-js';

export type Theme = 'light' | 'dark' | 'system';

function detectTheme(): Theme {
  try {
    const saved = localStorage.getItem('sc.faucet.theme');
    if (saved === 'light' || saved === 'dark' || saved === 'system') return saved;
  } catch {
    // Non-browser contexts use the deterministic default.
  }
  return 'system';
}

export const [theme, setTheme] = createSignal<Theme>(detectTheme());

export function applyTheme(value: Theme = theme()): void {
  if (typeof document === 'undefined') return;
  if (value === 'system') {
    delete document.documentElement.dataset.theme;
  } else {
    document.documentElement.dataset.theme = value;
  }
}

const order: Theme[] = ['light', 'dark', 'system'];

export function cycleTheme(): void {
  const next = order[(order.indexOf(theme()) + 1) % order.length];
  setTheme(next);
  applyTheme(next);
  try {
    localStorage.setItem('sc.faucet.theme', next);
  } catch {
    // Persistence is best-effort; the in-memory theme still applies.
  }
}
