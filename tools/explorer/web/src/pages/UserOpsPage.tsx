import { A } from '@solidjs/router';
import { createResource, For, Show } from 'solid-js';
import { useApi } from '../api/context';
import { ErrorBox, Loading, Mono, Notice, Section } from '../components/ui';
import { t } from '../i18n';

const STATE_KEYS: Record<string, string> = {
  submitted: 'userops.stateSubmitted',
  pooled: 'userops.statePooled',
  bundled: 'userops.stateBundled',
  included: 'userops.stateIncluded',
  rejected: 'userops.stateRejected',
};

export function stateLabel(state: string): string {
  return t(STATE_KEYS[state] ?? 'state.unavailable');
}

export function UserOpsPage() {
  const api = useApi();
  const [data] = createResource(() => api.userops());

  return (
    <div class="page">
      <h1>{t('userops.title')}</h1>
      <Show keyed when={data.error}>
        {(error) => <ErrorBox message={`${t('state.error')}: ${(error as Error).message}`} />}
      </Show>
      <Show keyed when={data.loading} fallback={
        <Show keyed when={data()}>
          {(view) => (
            <Section title={t('userops.title')}>
              <Notice
                text={view.historical_available ? t('userops.sourceLive') : t('userops.sourcePool')}
                kind="info"
              />
              <Show keyed when={view.items.length} fallback={<p>{t('userops.empty')}</p>}>
                <div class="table-wrap">
                  <table aria-label={t('userops.title')}>
                    <thead>
                      <tr>
                        <th scope="col">{t('userops.colHash')}</th>
                        <th scope="col">{t('userops.colState')}</th>
                        <th scope="col">{t('userops.colHeight')}</th>
                        <th scope="col">{t('userops.colSponsor')}</th>
                      </tr>
                    </thead>
                    <tbody>
                      <For each={view.items}>
                        {(row) => (
                          <tr>
                            <td><A href={`/userop/${encodeURIComponent(row.hash)}`}><Mono value={row.hash} /></A></td>
                            <td><span class="status-badge" data-state={row.state}>{stateLabel(row.state)}</span></td>
                            <td class="numeric">{row.height}</td>
                            <td>
                              <Show when={row.sponsor} fallback={<span class="muted">—</span>}>
                                {(sponsor) => <A href={`/paymaster/${encodeURIComponent(sponsor())}`}>{sponsor()}</A>}
                              </Show>
                            </td>
                          </tr>
                        )}
                      </For>
                    </tbody>
                  </table>
                </div>
              </Show>
            </Section>
          )}
        </Show>
      }>
        <Loading />
      </Show>
    </div>
  );
}
