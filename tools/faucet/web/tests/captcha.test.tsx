import { cleanup, fireEvent, render, screen } from '@solidjs/testing-library';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CaptchaWidget } from '../src/components/CaptchaWidget';

afterEach(() => {
  cleanup();
  document.body.innerHTML = '';
});

describe('captcha seam', () => {
  it('hides the widget when captcha is disabled', () => {
    render(() => (
      <CaptchaWidget required={false} provider={null} siteKey={null} token={null} onToken={() => {}} />
    ));
    expect(screen.queryByTestId('captcha')).toBeNull();
  });

  it('shows an honest unavailable notice when required but unconfigured', () => {
    render(() => (
      <CaptchaWidget required={true} provider={null} siteKey={null} token={null} onToken={() => {}} />
    ));
    expect(screen.getByTestId('captcha-unavailable')).toBeTruthy();
  });

  it('injects a token through the deterministic acquire seam', async () => {
    const onToken = vi.fn();
    render(() => (
      <CaptchaWidget
        required={true}
        provider="turnstile"
        siteKey="site-key"
        token={null}
        onToken={onToken}
        acquire={async () => 'fake-token'}
      />
    ));
    fireEvent.click(screen.getByRole('button'));
    await vi.waitFor(() => expect(onToken).toHaveBeenCalledWith('fake-token'));
  });

  it('never fabricates a token when the provider global is absent', async () => {
    const onToken = vi.fn();
    render(() => (
      <CaptchaWidget required={true} provider="turnstile" siteKey="site-key" token={null} onToken={onToken} />
    ));
    fireEvent.click(screen.getByRole('button'));
    await vi.waitFor(() => expect(onToken).toHaveBeenCalledWith(null));
  });
});
