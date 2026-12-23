import { useParams } from '@solidjs/router';
import { createSignal, For, onMount, Show } from 'solid-js';
import { useApi } from '../api/context';
import { ApiFailure } from '../api/client';
import { decodeAcp, timelineIndex, type AcpDecoded } from '../acp_decode';
import { ErrorBox, Loading, Mono, Notice, Section, Unavailable } from '../components/ui';
import { t } from '../i18n';
import type { ActivityRow } from '../types';

function kindLabel(kind: string): string {
  const key = `acp.${kind.replace('acp_', '')}`;
  const translated = t(key);
  return translated === key ? kind : translated;
}

function Payload(props: { decoded: AcpDecoded }) {
  const decoded = () => props.decoded;
  return (
    <dl>
      <dt>{t('label.method')}</dt>
      <dd>{decoded().type}</dd>
      <dt>{t('label.agentId')}</dt>
      <dd><Mono value={decoded().agentA ?? ''} /></dd>
      <dt>{t('label.counterparty')}</dt>
      <dd><Mono value={decoded().agentB ?? ''} /></dd>
      <dt>{t('label.escrowTxid')}</dt>
      <dd>
        <Show when={decoded().escrowTxid} fallback={<Unavailable />}>
          {(txid) => <Mono value={txid()} />}
        </Show>
      </dd>
      <dt>{t('acp.quote')}</dt>
      <dd>
        <Show when={decoded().quote} fallback={<Unavailable />}>
          {(quote) => <span>{quote().amountSc} SC / {quote().deadlineBlocks} blocks</span>}
        </Show>
      </dd>
      <dt>{t('escrow.feeQuote')}</dt>
      <dd>
        <Show when={decoded().feeQuote} fallback={<Unavailable />}>
          {(fee) => (
            <span>
              {t('escrow.feeBase')}: {fee().baseFeePerGas} · {t('escrow.feeTip')}: {fee().suggestedTipPerGas} · {t('escrow.feeDeadline')}: {fee().deadlineHeight}
            </span>
          )}
        </Show>
      </dd>
      <dt>{t('escrow.deadline')}</dt>
      <dd>{decoded().deadlineBlock ?? <Unavailable />}</dd>
      <dt>{t('acp.localDecode')}</dt>
      <dd>
        <Mono value={decoded().senderAgentId ?? ''} />
        <pre data-testid="acp-payload">{JSON.stringify({
          task_spec: decoded().taskSpec,
          signature_a: decoded().signatureA,
          signature_b: decoded().signatureB,
          deadline_passed: decoded().deadlinePassed,
          envelope_signature: decoded().envelopeSignature,
        }, null, 2)}</pre>
      </dd>
    </dl>
  );
}

export function AcpInspector() {
  const params = useParams();
  const api = useApi();
  const [rows, setRows] = createSignal<ActivityRow[]>([]);
  const [loading, setLoading] = createSignal(true);
  const [error, setError] = createSignal<string | null>(null);

  onMount(() => {
    void api
      .activities({ kind: undefined, limit: 100 })
      .then(setRows)
      .catch((err: unknown) =>
        setError(err instanceof ApiFailure ? `${err.code}: ${err.message}` : String(err)),
      )
      .finally(() => setLoading(false));
  });

  const acpRows = () => rows()
    .filter((row) => row.kind.startsWith('acp_'))
    .sort((a, b) => timelineIndex(a.kind) - timelineIndex(b.kind) || b.height - a.height || a.id.localeCompare(b.id));
  const selected = () => acpRows().find((row) => row.id === params.id) ?? acpRows()[0];
  const decoded = () => (selected() ? decodeAcp(selected().details) : null);

  return (
    <div data-testid="acp-page">
      <Section title={t('acp.title')}>
        <Show when={error()}>{(message) => <ErrorBox message={message()} />}</Show>
        <Show when={loading()} fallback={
          <Show when={selected()} fallback={<Notice text={t('acp.chooseHint')} />}>
            {(row) => (
              <>
                <Show when={row().details.message} fallback={<Notice text={t('acp.noDetails')} />}>
                  <Payload decoded={decodeAcp(row().details)} />
                </Show>
                <h3>{t('acp.timeline')}</h3>
                <ol class="timeline">
                  <For each={acpRows()}>
                    {(item) => (
                      <li data-kind={item.kind}>
                        <strong>{kindLabel(item.kind)}</strong> · <time>{item.height}</time>
                        <div><Mono value={item.agentId} /> → <Mono value={item.counterparty} /></div>
                        <Show when={item.escrowTxid}>
                          {(txid) => (
                            <a href={api.explorerTxUrl(txid()) ?? '#'} rel="noreferrer">
                              {t('acp.escrowLink')}: <Mono value={txid()} />
                            </a>
                          )}
                        </Show>
                      </li>
                    )}
                  </For>
                </ol>
                <pre>{t('acp.payload')}: {JSON.stringify(decoded(), null, 2)}</pre>
              </>
            )}
          </Show>
        }>
          <Loading />
        </Show>
      </Section>
    </div>
  );
}
