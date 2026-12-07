import { For, Show } from 'solid-js';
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

const SSE_SNIPPET = `{
  "mcpServers": {
    "strangecoin": {
      "url": "http://127.0.0.1:9001/mcp",
      "transport": "sse"
    }
  }
}`;

export function McpCatalog() {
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
        <pre data-testid="mcp-sse-snippet">{SSE_SNIPPET}</pre>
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
