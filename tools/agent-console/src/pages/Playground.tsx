import { createSignal, For, Show } from 'solid-js';
import { catalog } from '../catalog';
import { useApi } from '../api/context';
import { ApiFailure } from '../api/client';
import { ErrorBox, Notice, Section } from '../components/ui';
import { t } from '../i18n';
import { bearerToken, publicKeyFromSecret, signChallenge } from '../session';

const READ_METHODS = [
  'agent_getSession',
  'agent_getSessionInfo',
  'agent_getBalance',
  'agent_getNonce',
  'agent_getActivity',
  'agent_getBatchStatus',
  'agent_getBatchReceipts',
  'agent_estimateTaskCost',
];
const WRITE_METHODS = [
  'agent_signAndSubmitBatch',
  'agent_acpSend',
  'agent_sponsorTx',
  'agent_sponsorTransaction',
  'agent_getSponsorships',
  'agent_revokeSponsorship',
];
const SUBMIT_USEROP = catalog.tools.find((tool) => tool.name === 'submit_userop')?.name ?? 'submit_userop';
const METHODS = [...READ_METHODS, ...WRITE_METHODS, SUBMIT_USEROP];

function describe(err: unknown): string {
  return err instanceof ApiFailure ? `${err.code}: ${err.message}` : String(err);
}

type Challenge = { challenge_id?: string; challenge?: string };

export function Playground() {
  const api = useApi();
  const [secret, setSecret] = createSignal('');
  const [sessionId, setSessionId] = createSignal<string | null>(null);
  const [bearer, setBearer] = createSignal<string | null>(null);
  const [manualBearer, setManualBearer] = createSignal('');
  const [method, setMethod] = createSignal(READ_METHODS[0]);
  const [params, setParams] = createSignal('{}');
  const [result, setResult] = createSignal<string | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);

  async function openSession() {
    setError(null);
    setBusy(true);
    try {
      const pubkey = publicKeyFromSecret(secret().trim());
      const challenge = (await api.agentCall('agent_getSession', { agent_pubkey: pubkey })) as Challenge;
      if (!challenge.challenge_id || !challenge.challenge) throw new Error('bad-challenge');
      const signature = signChallenge(secret().trim(), challenge.challenge);
      const opened = (await api.agentCall('agent_getSession', {
        agent_pubkey: pubkey,
        challenge_id: challenge.challenge_id,
        challenge_signature: signature,
      })) as { session_id?: string };
      if (!opened.session_id) throw new Error('missing-session-id');
      setSessionId(opened.session_id);
      setBearer(bearerToken(opened.session_id, pubkey));
      setResult(null);
    } catch (err) {
      setError(describe(err));
    } finally {
      setBusy(false);
    }
  }

  async function closeSession() {
    setError(null);
    try {
      await api.agentCall('agent_closeSession', {}, bearer());
      setSessionId(null);
      setBearer(null);
    } catch (err) {
      setError(describe(err));
    }
  }

  async function call() {
    setError(null);
    setResult(null);
    const selected = method();
    const isWrite = WRITE_METHODS.includes(selected) || selected === SUBMIT_USEROP;
    if (isWrite && manualBearer().trim().length === 0) {
      setError(selected === SUBMIT_USEROP ? t('playground.useropHint') : t('playground.warning'));
      return;
    }
    let parsed: Record<string, unknown>;
    try {
      parsed = JSON.parse(params()) as Record<string, unknown>;
      if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) throw new Error('object-required');
    } catch {
      setError('invalid-json');
      return;
    }
    setBusy(true);
    try {
      const token = isWrite ? manualBearer().trim() : bearer();
      const response = selected === SUBMIT_USEROP
        ? await api.mcpToolCall(selected, parsed, token)
        : await api.agentCall(selected, parsed, token);
      setResult(JSON.stringify(response, null, 2));
    } catch (err) {
      setError(describe(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div data-testid="playground-page">
      <Section title={t('playground.title')}>
        <Notice text={t('playground.readOnly')} />
        <div class="form-grid">
          <label>
            {t('label.secret')}
            <input type="password" autocomplete="off" value={secret()} onInput={(e) => setSecret(e.currentTarget.value)} />
            <small>{t('playground.secretHint')}</small>
          </label>
          <div class="form-actions">
            <button type="button" disabled={busy()} onClick={() => void openSession()}>{t('action.openSession')}</button>
            <button type="button" disabled={!sessionId()} onClick={() => void closeSession()}>{t('action.closeSession')}</button>
            <span role="status" data-testid="session-status">
              <Show when={sessionId()} fallback={<span>{t('state.unavailable')}</span>}>
                {(id) => <span>{t('playground.sessionInfo')}: <code>{id().slice(0, 18)}…</code></span>}
              </Show>
            </span>
          </div>
          <label>
            {t('label.method')}
            <select value={method()} onChange={(e) => setMethod(e.currentTarget.value)}>
              <For each={METHODS}>{(item) => <option value={item}>{item}</option>}</For>
            </select>
          </label>
          <label>
            {t('label.params')}
            <textarea value={params()} onInput={(e) => setParams(e.currentTarget.value)} />
          </label>
          <label>
            {t('label.bearer')}
            <textarea value={manualBearer()} onInput={(e) => setManualBearer(e.currentTarget.value)} />
          </label>
          <div class="form-actions">
            <button type="button" disabled={busy()} onClick={() => void call()}>{t('action.call')}</button>
            <small>{t('playground.methods')}</small>
          </div>
          <Show when={error()}>{(message) => <ErrorBox message={message()} />}</Show>
          <Show when={result()}>
            {(value) => (
              <div>
                <h3>{t('playground.result')}</h3>
                <pre data-testid="playground-result">{value()}</pre>
              </div>
            )}
          </Show>
        </div>
      </Section>
    </div>
  );
}
