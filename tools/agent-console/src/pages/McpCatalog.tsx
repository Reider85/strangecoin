import { For, Show } from 'solid-js';
import { useApi } from '../api/context';
import { catalog } from '../catalog';
import { Mono, Section, Unavailable } from '../components/ui';
import { t } from '../i18n';

const STDIO_SNIPPET = `{
  "mcpServers": {
    "strangecoin": {
      "command": "strangecoin",
      "args": ["--mcp-stdio", "--mcp-data-dir", "<path>"]
    }
  }
}`;

/** SSE snippet comes from runtime config; never a hardcoded loopback origin. */
export function sseSnippet(url: string | null): string {
  if (!url) return '';
  return `{
  "mcpServers": {
    "strangecoin": {
      "url": ${JSON.stringify(url)},
      "transport": "sse"
    }
  }
}`;
}

export function McpCatalog() {
  const api = useApi();
  const snippet = () => sseSnippet(api.mcpHttpUrl());
  return (
    <div data-testid="mcp-page">
      <Section title={t('mcp.title')}>
        <p>{t('mcp.stdio')}</p>
        <p>
          {t('mcp.sse')}:{' '}
          <Show when={catalog.version} fallback={<Unavailable hint={t('mcp.catalogUnavailable')} />}>
            <Mono value="sdk/catalog/catalog.json" />
          </Show>
        </p>
        <pre data-testid="mcp-stdio-snippet">{STDIO_SNIPPET}</pre>
        <Show when={snippet()} fallback={<Unavailable hint={t('state.unavailableHint')} />}>
          {(value) => <pre data-testid="mcp-sse-snippet">{value()}</pre>}
        </Show>
        <p>{t('mcp.writeWarning')}</p>

        <h3>{t('mcp.tools')}</h3>
        <table aria-label={t('mcp.tools')}>
          <thead>
            <tr>
              <th scope="col">{t('label.method')}</th>
              <th scope="col">{t('mcp.inputSchema')}</th>
            </tr>
          </thead>
          <tbody>
            <For each={catalog.tools}>
              {(tool) => (
                <tr>
                  <td><strong>{tool.name}</strong><br /><small>{tool.description}</small></td>
                  <td><pre>{JSON.stringify(tool.inputSchema ?? {}, null, 2)}</pre></td>
                </tr>
              )}
            </For>
          </tbody>
        </table>

        <h3>{t('mcp.resources')}</h3>
        <ul>
          <For each={catalog.resources}>
            {(resource) => (
              <li>
                <Mono value={resource.uri ?? ''} /> — {resource.description}
              </li>
            )}
          </For>
        </ul>
      </Section>
    </div>
  );
}
