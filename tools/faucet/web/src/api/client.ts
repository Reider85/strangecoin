import type { FaucetAppConfig } from '../config';
import type { FaucetErrorBody, FaucetStatus, FundSuccess } from '../types';

export class FaucetFailure extends Error {
  constructor(
    readonly code: string,
    message: string,
    readonly status: number,
    readonly retryAfterSec: number | null = null,
  ) {
    super(message);
    this.name = 'FaucetFailure';
  }

  /** The backend includes the quota scope in its human message only. */
  scope(): 'ip' | 'address' {
    const match = /rate limited \((ip|address)\)/.exec(this.message);
    return match?.[1] === 'address' ? 'address' : 'ip';
  }
}

export interface FaucetApi {
  status(): Promise<FaucetStatus>;
  fund(address: string, captchaToken: string | null): Promise<FundSuccess>;
}

export class FaucetClient implements FaucetApi {
  constructor(
    private readonly config: FaucetAppConfig,
    private readonly fetchImpl: typeof fetch = fetch,
  ) {}

  private url(path: string): string {
    return `${this.config.faucetBaseUrl.replace(/\/$/, '')}${path}`;
  }

  private async parse<T>(response: Response): Promise<T> {
    if (response.ok) return (await response.json()) as T;
    let body: FaucetErrorBody | null = null;
    try {
      body = (await response.json()) as FaucetErrorBody;
    } catch {
      // Fall through to a typed generic error; never expose raw transport text.
    }
    throw new FaucetFailure(
      body?.error ?? 'internal_error',
      body?.message ?? `HTTP ${response.status}`,
      response.status,
      body?.retry_after_sec ?? null,
    );
  }

  status(): Promise<FaucetStatus> {
    return this.fetchImpl(this.url('/status'), {
      headers: { accept: 'application/json' },
    }).then((response) => this.parse<FaucetStatus>(response));
  }

  fund(address: string, captchaToken: string | null): Promise<FundSuccess> {
    return this.fetchImpl(this.url('/fund'), {
      method: 'POST',
      headers: { 'content-type': 'application/json', accept: 'application/json' },
      body: JSON.stringify({ address, captcha_token: captchaToken ?? '' }),
    }).then((response) => this.parse<FundSuccess>(response));
  }
}
