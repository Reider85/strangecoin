import { A } from '@solidjs/router';
import { createSignal, For, onCleanup, onMount, Show } from 'solid-js';
import { useApi } from '../api/context';
import { ApiFailure } from '../api/client';
import { decodeAcp } from '../acp_decode';
import { Empty, ErrorBox, Loading, Mono, Section, Unavailable } from '../components/ui';
import { t } from '../i18n';
import type { ActivityRow } from '../types';

const LIVE_QUERY =
  'subscription { agentActivity { id height seq kind agentId counterparty txid escrowTxid details } }';

const KINDS = ['', 'acp_negotiate', 'acp_task', 'acp_settle', 'acp_revoke', 'batch', 'faucet'];
const USEROP_STATES = ['', 'submitted', 'pooled', 'bundled', 'included', 'rejected'];

function rowUserOpState(row: ActivityRow): string | null {
  const value = row.details?.userop_state ?? row.details?.userOpState;
  return typeof value === 'string' && USEROP_STATES.includes(value) ? value : null;
}

function rowSponsor(row: ActivityRow): string | null {
  const details = row.details ?? {};
  const sponsor = details.sponsor_paymaster ?? details.sponsorPaymaster ?? details.sponsor;
  if (typeof sponsor === 'string' && sponsor.length > 0) return sponsor;
  const verdict = decodeAcp(details).feeQuote?.sponsorVerdict;
  return typeof verdict === 'string' && verdict.length > 0 ? verdict : null;
}

function rowFee(row: ActivityRow): number | null {
  const details = row.details ?? {};
  const fromFeeQuote = decodeAcp(details).feeQuote;
  if (fromFeeQuote) return fromFeeQuote.baseFeePerGas + fromFeeQuote.suggestedTipPerGas;
  const fee = details.fee_sc ?? details.feeSc;
  return typeof fee === 'number' && Number.isFinite(fee) ? fee : null;
}

function merge(previous: ActivityRow[], fresh: ActivityRow[]): ActivityRow[] {
  const byId = new Map(previous.map((row) => [row.id, row]));
  for (const row of fresh) byId.set(row.id, row);
  return [...byId.values()].sort((a, b) => b.height - a.height || a.id.localeCompare(b.id));
}

export function Activity() {
  const api = useApi();
  const [rows, setRows] = createSignal<ActivityRow[]>([]);
  const [loading, setLoading] = createSignal(true);
  const [error, setError] = createSignal<string | null>(null);
  const [live, setLive] = createSignal(false);
  const [agentId, setAgentId] = createSignal('');
  const [counterparty, setCounterparty] = createSignal('');
  const [kind, setKind] = createSignal('');
  const [useropState, setUseropState] = createSignal('');
  const [fromHeight, setFromHeight] = createSignal('');
  const [toHeight, setToHeight] = createSignal('');
  let disposed = false;

  async function refresh() {
    setLoading(true);
    setError(null);
    try {
      const number = (value: string) => (value.trim() === '' ? undefined : Number(value));
      const fresh = await api.activities({
        agentId: agentId() || undefined,
        counterparty: counterparty() || undefined,
        kind: kind() || undefined,
        fromHeight: number(fromHeight()),
        toHeight: number(toHeight()),
      });
      if (!disposed) setRows(fresh);
    } catch (err) {
      if (!disposed) setError(err instanceof ApiFailure ? `${err.code}: ${err.message}` : String(err));
    } finally {
      if (!disposed) setLoading(false);
    }
  }

  onMount(() => {
    void refresh();
    const stop = api.subscribe(
      LIVE_QUERY,
      (data) => {
        const fresh = (data.agentActivity ?? []) as ActivityRow[];
        if (fresh.length > 0) setRows((previous) => merge(previous, fresh));
      },
      () => setLive(false),
    );
    setLive(true);
    onCleanup(() => {
      disposed = true;
      stop();
    });
  });

  return (
    <div data-testid="activity-page">
      <Section
        title={t('activity.title')}
        aside={
          <span class="feed-status" data-live={live() ? 'true' : 'false'} role="status">
            {live() ? t('activity.live') : t('activity.stale')}
          </span>
        }
      >
        <p>{t('activity.subtitle')}</p>
        <div class="filters" role="group" aria-label={t('a11y.filtersLabel')}>
          <label>
            {t('label.agentId')}
            <input type="text" value={agentId()} onInput={(e) => setAgentId(e.currentTarget.value)} />
          </label>
          <label>
            {t('label.counterparty')}
            <input type="text" value={counterparty()} onInput={(e) => setCounterparty(e.currentTarget.value)} />
          </label>
          <label>
            {t('label.kind')}
            <select value={kind()} onChange={(e) => setKind(e.currentTarget.value)}>
              <For each={KINDS}>{(item) => <option value={item}>{item === '' ? '—' : item}</option>}</For>
            </select>
          </label>
          <label>
            {t('activity.filterUserop')}
            <select value={useropState()} onChange={(e) => setUseropState(e.currentTarget.value)}>
              <For each={USEROP_STATES}>{(item) => <option value={item}>{item === '' ? '—' : item}</option>}</For>
            </select>
          </label>
          <label>
            {t('label.fromHeight')}
            <input type="number" min="0" value={fromHeight()} onInput={(e) => setFromHeight(e.currentTarget.value)} />
          </label>
          <label>
            {t('label.toHeight')}
            <input type="number" min="0" value={toHeight()} onInput={(e) => setToHeight(e.currentTarget.value)} />
          </label>
          <button type="button" onClick={() => void refresh()}>{t('action.refresh')}</button>
        </div>

        <Show when={error()}>{(message) => <ErrorBox message={message()} />}</Show>
        <Show when={loading()} fallback={
          <Show when={(useropState() ? rows().filter((row) => rowUserOpState(row) === useropState()) : rows()).length > 0} fallback={<Empty text={t('activity.empty')} />}>
            <table aria-label={t('a11y.feedLabel')}>
              <thead>
                <tr>
                  <th scope="col">{t('label.fromHeight')}</th>
                  <th scope="col">{t('label.kind')}</th>
                  <th scope="col">{t('label.agentId')}</th>
                  <th scope="col">{t('label.counterparty')}</th>
                  <th scope="col">{t('label.escrowTxid')}</th>
                  <th scope="col">{t('activity.fee')}</th>
                  <th scope="col">{t('activity.userops')}</th>
                  <th scope="col">{t('activity.sponsor')}</th>
                </tr>
              </thead>
              <tbody>
                <For each={useropState() ? rows().filter((row) => rowUserOpState(row) === useropState()) : rows()}>
                  {(row) => (
                    <tr>
                      <td>{row.height}</td>
                      <td>
                        <A href={`/acp/${encodeURIComponent(row.id)}`}>{row.kind}</A>
                      </td>
                      <td><Mono value={row.agentId} /></td>
                      <td><Mono value={row.counterparty} /></td>
                        <td>
                          <Show when={row.escrowTxid} fallback={<Unavailable hint={t('acp.noDetails')} />}>
                            {(txid) => <Mono value={txid()} />}
                          </Show>
                        </td>
                        <td>
                          <Show
                            when={rowFee(row) !== null}
                            fallback={<Unavailable hint={t('activity.feeUnavailable')} />}
                          >
                            {rowFee(row)}
                          </Show>
                        </td>
                        <td>
                          <Show
                            when={rowUserOpState(row) !== null}
                            fallback={<Unavailable hint={t('activity.userops')} />}
                          >
                            {rowUserOpState(row)}
                          </Show>
                        </td>
                        <td>
                          <Show
                            when={rowSponsor(row) !== null}
                            fallback={<Unavailable hint={t('activity.sponsor')} />}
                          >
                            {rowSponsor(row)}
                          </Show>
                        </td>
                      </tr>
                  )}
                </For>
              </tbody>
            </table>
          </Show>
        }>
          <Loading />
        </Show>
      </Section>
    </div>
  );
}
