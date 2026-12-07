//! Shared runtime-configuration loader for Strangecoin web products.
//!
//! Both SPAs ship a static artifact, so no backend URL is hardcoded: a
//! small JSON sidecar overrides build-time `VITE_*` defaults at runtime.
//! Empty override strings are accepted only for keys whose default is already
//! an empty string (same-origin), which preserves the explorer contract.

export type ConfigValue = string | null;

export async function loadConfig<T extends object>(sidecar: string, defaults: T): Promise<T> {
  const config = { ...defaults } as Record<string, ConfigValue>;
  try {
    const response = await fetch(sidecar, { cache: 'no-store' });
    if (response.ok) {
      const override = (await response.json()) as Record<string, unknown>;
      for (const key of Object.keys(defaults) as (keyof T & string)[]) {
        const value = override[key];
        if (value === null) {
          config[key] = null;
        } else if (
          typeof value === 'string' &&
          (value.length > 0 || (defaults as Record<string, ConfigValue>)[key] === '')
        ) {
          config[key] = value;
        }
      }
    }
  } catch {
    // Static builds work without the sidecar; built-in values remain in force.
  }
  return config as T;
}
