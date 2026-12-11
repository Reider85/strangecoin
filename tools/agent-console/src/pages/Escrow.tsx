import { createSignal, For, onCleanup, onMount, Show } from 'solid-js';
import { useApi } from '../api/context';
import { ApiFailure } from '../api/client';
import { Empty, ErrorBox, Loading, Mono, Notice, Section, StatusBadge, Unavailable } from '../components/ui';
import { escrowSummary } from '../escrow_volume';
import { t } from '../i18n';
import type { ActivityRow, LifecycleRow } from '../types';

const LIVE_QUERY = 'subscription { escrowLifecycleUpdates { taskHash state updatedHeight escrowTxid deadlineBlock } }';

function merge(previous: LifecycleRow[], fresh: LifecycleRow[]): LifecycleRow[] {
  const byTask = new Map(previous.map((row) => [row.taskHash, row]));
  for (const row of fresh) byTask.set(row.taskHash, row);
  return [...byTask.values()].sort((a, b) => b.updatedHeight - a.updatedHeight || a.taskHash.localeCompare(b.taskHash));
}

function stateLabel(state: string): string {
  const key = `escrow.state${state}`;
  const translated = t(key);
  return translated === key ? state : translated;
}

export function Escrow() {
  const api = useApi();
  const [rows, setRows] = createSignal<LifecycleRow[]>([]);
  const [activities, setActivities] = createSignal<ActivityRow[]>([]);
  const [stateFilter, setStateFilter] = createSignal('');
  const [txFilter, setTxFilter] = createSignal('');
  const [loading, setLoading] = createSignal(true);
  const [error, setError] = createSignal<string | null>(null);

  async function refresh() {
    setLoading(true);
    setError(null);
    try {
      const [fresh, quotes] = await Promise.all([
        api.lifecycles({
          state: stateFilter() || undefined,
          escrowTxid: txFilter() || undefined,
        }),
        api.activities({ kind: 'acp_negotiate', limit: 100 }),
      ]);
      setRows(fresh);
      setActivities(quotes);
    } catch (err) {
      setError(err instanceof ApiFailure ? `${err.code}: ${err.message}` : String(err));
    } finally {
      setLoading(false);
    }
  }

  onMount(() => {
    void refresh();
    const stop = api.subscribe(
      LIVE_QUERY,
      (data) => {
        const fresh = (data.escrowLifecycleUpdates ?? []) as LifecycleRow[];
        if (fresh.length > 0) setRows((previous) => merge(previous, fresh));
      },
      () => {},
    );
    onCleanup(stop);
  });

  const summary = () => escrowSummary(rows(), activities());

  return (
    <div data-testid="escrow-page">
      <Section title={t('escrow.title')}>
        <Notice text={t('escrow.reorgNotice')} kind="warn" />
        <div class="filters" role="group" aria-label={t('a11y.filtersLabel')}>
          <label>
            {t('label.state')}
            <select value={stateFilter()} onChange={(e) => setStateFilter(e.currentTarget.value)}>
              <option value="">—</option>
              <For each={['Negotiated', 'Tasked', 'Settled', 'Revoked', 'Timeout']}>
                {(state) => <option value={state}>{stateLabel(state)}</option>}
              </For>
            </select>
          </label>
          <label>
            {t('label.escrowTxid')}
            <input type="text" value={txFilter()} onInput={(e) => setTxFilter(e.currentTarget.value)} />
          </label>
          <button type="button" onClick={() => void refresh()}>{t('action.refresh')}</button>
        </div>
        <p data-testid="escrow-summary">
          {t('escrow.taskCount')}: {summary().taskCount} · {t('escrow.totalVolume')}:{' '}
          <Show
            when={summary().taskCount > 0 && summary().quotedTasks === 0}
            fallback={
              <span
                data-testid="escrow-volume"
                data-partial={summary().quotedTasks < summary().taskCount ? 'true' : 'false'}
              >
                {summary().totalVolume}
              </span>
            }
          >
            <Unavailable hint={t('state.unavailableHint')} />
          </Show>
        </p>
        <Show when={error()}>{(message) => <ErrorBox message={message()} />}</Show>
        <Show when={loading()} fallback={
          <Show when={rows().length > 0} fallback={<Empty text={t('escrow.empty')} />}>
            <table aria-label={t('a11y.tableLabel')}>
              <thead>
                <tr>
                  <th scope="col">{t('escrow.title')}</th>
                  <th scope="col">{t('label.state')}</th>
                  <th scope="col">{t('label.escrowTxid')}</th>
                  <th scope="col">{t('escrow.deadline')}</th>
                  <th scope="col">{t('escrow.updated')}</th>
                </tr>
              </thead>
              <tbody>
                <For each={rows()}>
                  {(row) => (
                    <tr data-state={row.state}>
                      <td><Mono value={row.taskHash} /></td>
                      <td><StatusBadge status={row.state} /></td>
                      <td>
                        <Show when={row.escrowTxid} fallback={<Mono value="—" />}>
                          {(txid) => <Mono value={txid()} />}
                        </Show>
                      </td>
                      <td>{row.deadlineBlock}</td>
                      <td>{row.updatedHeight}</td>
                    </tr>
                  )}
                </For>
              </tbody>
            </table>
            <ul class="timeline" data-testid="escrow-by-state">
              <For each={summary().byState}>
                {(entry) => <li data-state-count={entry.state}>{stateLabel(entry.state)}: {entry.count}</li>}
              </For>
            </ul>
          </Show>
        }>
          <Loading />
        </Show>
      </Section>
    </div>
  );
}
