# Tag resolution: `v3.0.0-stage3` (BF-S3-P06)

**Document**: `docs/stage3/TAG_RESOLUTION.md`
**Status**: Decision B — pragmatic amnesty, принято 2026-11-30
**Prompt**: `analytics/BUGFIXES-stage3.md` BF-S3-P06
**Related**: `docs/release-retag-v3.0.0-stage3.md`,
`docs/stage3/STAGE3_SUMMARY.md` §1/§7/§7.1, `AGENTS.md` §Stage 4 Dependency Map,
§Common Gotchas

---

## 1. Фактическое состояние тега

| Источник | Tag object | Peeled commit |
|----------|------------|---------------|
| `git ls-remote --tags origin refs/tags/v3.0.0-stage3` (авторитетный) | `a653a0d39ba6a9fed46fb0d2f31f5de741bccc0a` | `23f4641f80b37bccf35b299ad513d3638c2cf67a` (2026-11-19) |
| Локальный клон (устарел) | `72015bc071e7c250250add89a602da8d01662373` | `89dd75605189a186a661b69fc3938afba0eeb3e2` (2026-11-16) |

Локальный тег-объект не совпадает с origin: `git fetch --tags` отказался его
перезаписать (`would clobber existing tag`). Для локальной сверки (только
локально, без изменений на origin):

```bash
git tag -d v3.0.0-stage3
git fetch --force --tags origin refs/tags/v3.0.0-stage3:refs/tags/v3.0.0-stage3
git rev-parse 'v3.0.0-stage3^{}'   # → 23f4641…
```

До синхронизации `git rev-parse v3.0.0-stage3^{}` показывает `89dd756`;
авторитетный target — запись на origin (`23f4641`).

## 2. Выбранное решение: вариант B (оставить тег на `23f4641`)

Тег остаётся там, куда он был перемещён 2026-11-19 (`GITHUB-P23`,
`docs/release-retag-v3.0.0-stage3.md`); утечка Stage 4-кодов в target тега
амнистируется задним числом. Обоснование:

- GitHub Release `451675464` опубликован 2026-11-19 как **stable**; relocation
  тега ломает внешние ссылки и имена ассетов (пусть набор ассетов и неполный —
  `docs/stage3/STAGE3_SUMMARY.md` §7.1).
- Dev-теги (`v3.0.0-dev.5` и др.) и последующие коммиты master строятся на
  `23f4641`; откат сделал бы историю тегов невоспроизводимой.
- BF-S3-P05 только что зафиксировал иммутабельность stage-тегов: `preflight`
  в `.github/workflows/release.yml` + запись в `AGENTS.md` §Common Gotchas.
  Возврат потребовал бы `workflow_dispatch → allow_retag=true` и нового
  release-прогона, который **не верифицируем локально** (нет `gh`/`cosign`,
  REST unauthenticated, логи jobs — HTTP 403).
- Stage 4-код внутри тега — design-обоснованный (ADR-0028..0031) и не ломает
  Stage 3: регрессия S3-P15 101 suite / 912 passed / 0 failed, инварианты
  26/26, consensus-правила не изменялись.

**Вариант A отклонён**: перемещение тега на исходный `89dd756` с починкой
сборки на нём (objc2/eframe hotfix) и перезапуском release противоречит
только что принятому правилу иммутабельности и не имеет локально
верифицируемого успешного прогона.

## 3. Состав коммитов между исходным target'ом и фактическим

`git log --no-merges 89dd756..23f4641` — **37 коммитов**:

| Категория | Коммиты (все — префикс 7 hex) |
|-----------|-------------------------------|
| Stage 4 extension (код/ADR) | `71a89c9` (S4-UI-P01, ADR-0031 + spec), `2caa74e` (UI-P02-A, eframe 0.22→0.30), `e5191f6` (UI-P02-B, GUI API), `67901a9` (UI-P02-C, toolchain unpin), `51b8eb5` (S4-AI-P02, MCP), `23f4641` (S4-AI-P03, ACP — сам target тега) |
| S3-P15 follow-up (не утечка) | `ba39472` (pin release toolchain 1.98.1 + cross g++), `4c2101f` (revert blind-merge secp256k1 0.33) |
| CI / infra / docs | `a47187b` (GITHUB-P16), `a3b26d5` (P17), `4af127a` (P18), `a6212b8` (P19), `1887620` (P20 audit), `e28888d` (P20 docs), `6dfbe80` (P22), `3f2a74e` (P21), `c40741e` (disk guard), `128f151` (analytics) |
| Dependabot | `a861767` (toml), `4da092a`/`a6b6360`/`b6e243b`/`8531a00` (actions), `0e314ed` (deploy-pages), `efbe658` (ctrlc), `e464ba7` (secp256k1 0.33 — откатан `4c2101f`), `1d40b89` (serde_json), `d293e32` (uuid) |
| `chore(stars)`: hourly snapshot | `ad5ec4a`, `99b6c7e`, `47178dc`, `b13882f`, `8da74b0`, `891f408`, `1c46441`, `3035032`, `7f0b643` |

**Расхождение с ожидаемым списком промпта**: в BF-S3-P06 ожидался
«dependabot-bump wasmtime 50.0.1» внутри тега. Фактически bump-коммиты
`ed6af88`/`531c811` датированы 2026-11-09 — **до** `89dd756`, т.е. в диапазон
не попадают; в S3-P15 verification была лишь первая локальная сборка
dev-dep `wasmtime 50.0.1`. Список выше — фактический результат `git log`,
а не ожидаемый перечень из промпта.

## 4. Амнистия гейта `prompt-stage3.md` §8.3 #1

Гейт «код AI/UI — только после тега `v3.0.0-stage3`» формально нарушен:
UI-P01/UI-P02-A/B/C и AI-P02/AI-P03 попали **в target тега** в результате
ретага 2026-11-19. Амнистия принята в варианте B: нарушение задним числом
признано исключением, вызванным release-инцидентом, а не нарушением порядка
разработки. Гейты 2–6 §8.3 закрыты в обычном порядке (после ADR-0031),
регрессия 912 passed / 0 failed и инварианты 26/26 подтверждают, что
Stage 3-гарантии не ослаблены. Правило на будущее: Stage-тег иммутабелен,
hotfix — только новым тегом (`v3.0.1`/`v3.0.4`), повторной амнистии не будет.

---

**Verification evidence**: `git ls-remote --tags origin 'refs/tags/v3.0.0-stage3*'`;
`git log --no-merges 89dd756..23f4641` (37); `git show -s --format='%H %ad %s' --date=short 23f4641`;
`docs/stage3/STAGE3_SUMMARY.md` §3 (912 passed / 0 failed) и
`docs/stage3/INVARIANTS_ENFORCED.md` (26/26).
