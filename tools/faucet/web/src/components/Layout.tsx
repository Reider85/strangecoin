import { A } from '@solidjs/router';
import { For, type JSX } from 'solid-js';
import { allLocales, locale, setLocale, t } from '../i18n';
import { applyTheme, cycleTheme, theme } from '../theme';

export function Layout(props: { children?: JSX.Element }) {
  applyTheme();

  return (
    <div class="app-shell">
      <a
        class="skip-link"
        href="#/"
        onClick={(event) => {
          event.preventDefault();
          document.getElementById('main')?.focus();
        }}
      >
        {t('a11y.skipToContent')}
      </a>
      <header class="app-header">
        <div class="header-inner">
          <A href="/" class="brand">
            <span class="brand-mark" aria-hidden="true">SC</span>
            <span>
              <strong>{t('app.title')}</strong>
              <small>{t('app.subtitle')}</small>
            </span>
          </A>
          <nav aria-label={t('a11y.navLabel')}>
            <A href="/" end>{t('nav.faucet')}</A>
            <a href="/">{t('nav.docs')}</a>
          </nav>
          <div class="header-controls">
            <button
              type="button"
              class="icon-button"
              onClick={cycleTheme}
              aria-label={t('a11y.themeToggle')}
              title={theme()}
            >
              {theme() === 'dark' ? t('action.themeDark') : t('action.themeLight')}
            </button>
            <label class="sr-only" for="locale-select">{t('a11y.langLabel')}</label>
            <select
              id="locale-select"
              value={locale()}
              onChange={(event) => {
                const next = event.currentTarget.value;
                if (next === 'en' || next === 'ru' || next === 'zh') {
                  setLocale(next);
                }
              }}
            >
              <For each={allLocales()}>{(item) => <option value={item}>{item.toUpperCase()}</option>}</For>
            </select>
          </div>
        </div>
      </header>
      <main id="main" tabindex="-1">{props.children}</main>
      <footer>{t('footer.text')}</footer>
    </div>
  );
}
