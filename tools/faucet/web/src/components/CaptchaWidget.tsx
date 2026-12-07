import { Show } from 'solid-js';
import { t } from '../i18n';

export interface CaptchaProps {
  required: boolean;
  provider: string | null;
  siteKey: string | null;
  token: string | null;
  onToken: (token: string | null) => void;
  /** Deterministic seam for tests; production uses the provider's global. */
  acquire?: () => Promise<string>;
}

declare global {
  interface Window {
    turnstile?: { execute: (key: string, options?: object) => Promise<string> };
  }
}

export function CaptchaWidget(props: CaptchaProps) {
  const available = () =>
    props.required && props.provider === 'turnstile' && props.siteKey !== null && props.siteKey.length > 0;

  async function verify(): Promise<void> {
    if (!available()) return;
    try {
      const token = props.acquire
        ? await props.acquire()
        : await window.turnstile?.execute(props.siteKey as string);
      props.onToken(token ?? null);
    } catch {
      props.onToken(null);
    }
  }

  return (
    <Show when={props.required}>
      <section class="captcha" data-testid="captcha" data-provider={props.provider ?? 'none'} aria-label={t('captcha.title')}>
        <h3>{t('captcha.noticeTitle')}</h3>
        <Show
          when={available()}
          fallback={<p class="notice notice-warn" role="note" data-testid="captcha-unavailable">{t('captcha.unavailable')}</p>}
        >
          <button type="button" onClick={verify} disabled={props.token !== null}>
            {props.token !== null ? t('action.verified') : t('action.verify')}
          </button>
          <p class="muted" role="status" aria-live="polite">
            {props.token !== null ? t('captcha.verifiedHint') : t('captcha.verifyHint')}
          </p>
        </Show>
      </section>
    </Show>
  );
}
