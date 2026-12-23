import { A, useNavigate } from '@solidjs/router';
import { createSignal, For, type JSX } from 'solid-js';
import { allLocales, locale, setLocale, t } from '../i18n';
import { applyTheme, cycleTheme, theme } from '../theme';

export function SearchBar() {
  const navigate = useNavigate();
  const [query, setQuery] = createSignal('');

  function submit(event: Event) {
    event.preventDefault();
    const value = query().trim();
    if (value.length > 0 && value.length <= 256) navigate(`/search?q=${encodeURIComponent(value)}`);
  }

  return (
    <form class="search-bar" role="search" aria-label={t('a11y.searchLabel')} onSubmit={submit}>
      <label class="sr-only" for="explorer-search">{t('a11y.searchLabel')}</label>
      <input
        id="explorer-search"
        type="search"
        value={query()}
        placeholder={t('search.placeholder')}
        maxlength={256}
        onInput={(event) => setQuery(event.currentTarget.value)}
      />
      <button type="submit" aria-label={t('action.search')}>{t('action.search')}</button>
    </form>
  );
}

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
            <A href="/" end>{t('nav.overview')}</A>
            <A href="/fees">{t('fee.title')}</A>
            <A href="/userops">{t('userops.title')}</A>
            <A href="/search">{t('nav.search')}</A>
          </nav>
          <SearchBar />
          <div class="header-controls">
            <button type="button" class="icon-button" onClick={cycleTheme} aria-label={t('a11y.themeToggle')} title={theme()}>
              {theme() === 'dark' ? t('action.themeDark') : t('action.themeLight')}
            </button>
            <label class="sr-only" for="locale-select">{t('label.language')}</label>
            <select
              id="locale-select"
              value={locale()}
              onChange={(event) => {
                const next = event.currentTarget.value;
                if (next === 'en' || next === 'ru' || next === 'zh') {
                  setLocale(next);
                  try {
                    localStorage.setItem('sc.locale', next);
                  } catch {
                    // Best-effort persistence.
                  }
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
