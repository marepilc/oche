<script lang="ts">
  import Board from '$lib/board/Board.svelte';
  import { dart, dartLabel, type Ring } from '$lib/core/dart';
  import type { Player } from '$lib/core/x01';
  import {
    hasBackend,
    playerStats,
    playerVariants,
    players as loadPlayers,
    type GameSummary,
    type PlayerStats,
    type Variant,
  } from '$lib/db.svelte';
  import { decimal, i18n, t } from '$lib/i18n/index.svelte';
  import type { MessageKey } from '$lib/i18n/types';
  import HBars from '$lib/stats/HBars.svelte';
  import Spark from '$lib/stats/Spark.svelte';
  import Trend from '$lib/stats/Trend.svelte';

  const KEY = 'oche:stats-player';
  const RANGE_KEY = 'oche:stats-range';
  const VARIANT_KEY = 'oche:stats-variant';
  const RANGES = ['30', '90', '365', 'all'] as const;
  type Range = (typeof RANGES)[number];
  const DRILLS = ['checkout', 'scoring', 'bobs27'];

  const stored = (key: string) => {
    try {
      return localStorage.getItem(key);
    } catch {
      return null;
    }
  };
  const store = (key: string, value: string | null) => {
    try {
      if (value === null) localStorage.removeItem(key);
      else localStorage.setItem(key, value);
    } catch {
      /* not critical */
    }
  };

  let players = $state<Player[]>([]);
  let current = $state<string | null>(null);
  let error = $state('');
  let range = $state<Range>((RANGES as readonly string[]).includes(stored(RANGE_KEY) ?? '') ? (stored(RANGE_KEY) as Range) : 'all');
  const since = $derived(range === 'all' ? null : new Date(Date.now() - Number(range) * 86_400_000).toISOString());
  /** The chosen variant key; null is the overview. */
  let variant = $state<string | null>(stored(VARIANT_KEY));
  /** Variants of the current player in the current period, and whom they were loaded for. */
  let variants = $state<{ for: string; list: Variant[] }>({ for: '', list: [] });
  let stats = $state<PlayerStats | null>(null);
  /** Each variant's numbers, for the overview cards. */
  let perVariant = $state<Map<string, PlayerStats>>(new Map());
  /** Every player's numbers in the shown variant, for the comparison table. */
  let all = $state<Map<string, PlayerStats>>(new Map());

  const fail = (e: unknown) => (error = String(e));

  loadPlayers()
    .then((p) => {
      players = p;
      const saved = stored(KEY);
      current = p.find((x) => x.id === saved)?.id ?? p[0]?.id ?? null;
    })
    .catch(fail);

  const loadedFor = $derived(`${current}|${since}`);
  /** Games first, then drills; this is also the order of the digit keys. */
  const ordered = $derived([
    ...variants.list.filter((v) => !DRILLS.includes(v.mode)),
    ...variants.list.filter((v) => DRILLS.includes(v.mode)),
  ]);
  /** The variant shown: the chosen one, unless this player has not played it in the period. */
  const active = $derived(variants.for === loadedFor && !variants.list.some((v) => v.key === variant) ? null : variant);
  const activeMode = $derived(active === null ? null : (variants.list.find((v) => v.key === active)?.mode ?? null));

  $effect(() => store(RANGE_KEY, range));
  $effect(() => store(VARIANT_KEY, variant));

  let variantsGen = 0;
  $effect(() => {
    const id = current;
    const forKey = loadedFor;
    if (!id) return;
    store(KEY, id);
    const gen = ++variantsGen;
    playerVariants(id, since)
      .then((list) => {
        if (gen === variantsGen) variants = { for: forKey, list };
      })
      .catch(fail);
  });

  let statsGen = 0;
  $effect(() => {
    const id = current;
    const v = active;
    const from = since;
    if (!id) return;
    const gen = ++statsGen;
    playerStats(id, from, v)
      .then((s) => {
        if (gen === statsGen) stats = s;
      })
      .catch(fail);
  });

  let overviewGen = 0;
  $effect(() => {
    const id = current;
    const from = since;
    const list = variants.list;
    if (!id || active !== null || variants.for !== loadedFor) return;
    const gen = ++overviewGen;
    Promise.all(list.map((v) => playerStats(id, from, v.key).then((s) => [v.key, s] as const)))
      .then((rows) => {
        if (gen === overviewGen) perVariant = new Map(rows);
      })
      .catch(fail);
  });

  let allGen = 0;
  $effect(() => {
    const from = since;
    const v = active;
    if (players.length < 2) return;
    const gen = ++allGen;
    Promise.all(players.map((p) => playerStats(p.id, from, v).then((s) => [p.id, s] as const)))
      .then((rows) => {
        if (gen === allGen) all = new Map(rows);
      })
      .catch(fail);
  });

  function onkeydown(e: KeyboardEvent) {
    if (e.ctrlKey || e.altKey || e.metaKey) return;
    if ((e.target as HTMLElement | null)?.closest?.('input, select, textarea')) return;
    const i = players.findIndex((p) => p.id === current);
    if (players.length > 1 && (e.key === 'ArrowRight' || e.key === 'l')) current = players[(i + 1) % players.length].id;
    else if (players.length > 1 && (e.key === 'ArrowLeft' || e.key === 'h')) current = players[(i - 1 + players.length) % players.length].id;
    else if (e.key === '0') variant = null;
    else if (/^[1-9]$/.test(e.key) && ordered[Number(e.key) - 1]) variant = ordered[Number(e.key) - 1].key;
    else return;
    e.preventDefault();
  }

  // Numbers and labels.
  const avg = (scored: number, darts: number) => (darts ? (scored / darts) * 3 : 0);
  const pct = (a: number, b: number) =>
    b ? new Intl.NumberFormat(i18n.locale, { style: 'percent', maximumFractionDigits: 0 }).format(a / b) : '—';
  const day = (iso: string) => new Intl.DateTimeFormat(i18n.locale, { dateStyle: 'medium' }).format(new Date(iso));
  const mpr = (s: PlayerStats) => (s.cricket.darts ? (s.cricket.marks / s.cricket.darts) * 3 : 0);
  const atcPerLeg = (s: PlayerStats) => (s.atcTimeline.length ? s.atcTimeline.reduce((a, p) => a + p.value, 0) / s.atcTimeline.length : null);

  /** Name and rules of a variant: `501` + `double out`, `Cricket` + `cut-throat`. */
  function describe(key: string): { name: string; rules: string; short: string } {
    if (key.startsWith('x01-')) {
      const [, start, ...flags] = key.split('-');
      const rules = [flags.includes('di') && t('stats.doubleIn'), t(flags.includes('do') ? 'stats.doubleOut' : 'stats.singleOut')].filter(Boolean);
      const short = [flags.includes('di') && 'DI', flags.includes('do') ? 'DO' : 'SO'].filter(Boolean).join('/');
      return { name: start, rules: rules.join(' · '), short: `${start} ${short}` };
    }
    if (key.startsWith('cricket')) {
      const rules = key === 'cricket-ct' ? t('newGame.cutThroat') : '';
      return { name: t('newGame.cricket'), rules, short: rules ? `${t('newGame.cricket')} CT` : t('newGame.cricket') };
    }
    if (key.startsWith('atc')) {
      const rules = key === 'atc-skips' ? t('stats.skips') : '';
      return { name: t('newGame.atc'), rules, short: rules ? 'ATC+' : 'ATC' };
    }
    const name = t(`training.${key}` as MessageKey);
    return { name, rules: t('nav.training'), short: name };
  }

  /** The number a drill session is judged by. */
  function drillValue(g: GameSummary): number {
    const p = g.players[0];
    if (g.mode === 'checkout') return g.legs ? (p.legsWon / g.legs) * 100 : 0;
    if (g.mode === 'scoring') return avg(p.scored, p.darts);
    return 27 + p.scored;
  }
  const drillText = (kind: string, v: number) =>
    kind === 'checkout' ? `${Math.round(v)}%` : kind === 'scoring' ? decimal(v) : String(Math.round(v));
  const drillSessions = (s: PlayerStats, kind: string) => s.training.filter((g) => g.mode === kind && g.players[0]?.darts).reverse();

  /** The headline of a variant card. */
  function headline(mode: string, s: PlayerStats): { label: string; value: string; sub: string; series: number[] } {
    if (mode === 'x01')
      return {
        label: t('stats.average'),
        value: decimal(avg(s.scored, s.darts)),
        sub: `${t('stats.first9')} ${decimal(avg(s.first9Scored, s.first9Darts))} · ${t('stats.checkout')} ${pct(s.checkouts, s.checkoutChances)}`,
        series: s.timeline.map((p) => p.average),
      };
    if (mode === 'cricket')
      return {
        label: t('stats.mpr'),
        value: decimal(mpr(s)),
        sub: `${t('stats.legs')} ${s.cricket.legsWon}\u00a0/\u00a0${s.cricket.legsPlayed}`,
        series: s.cricketTimeline.map((p) => p.value),
      };
    if (mode === 'atc') {
      const per = atcPerLeg(s);
      return {
        label: t('stats.bestLeg'),
        value: s.atc.bestLeg ? t('stats.darts', { count: s.atc.bestLeg }) : '—',
        sub: `${t('stats.dartsPerLeg')} ${per === null ? '—' : decimal(per)} · ${t('stats.legs')} ${s.atc.legsWon}\u00a0/\u00a0${s.atc.legsPlayed}`,
        // Fewer darts is better, so the line is flipped to rise with improvement.
        series: s.atcTimeline.map((p) => -p.value),
      };
    }
    const values = drillSessions(s, mode).map(drillValue);
    const mean = values.length ? values.reduce((a, v) => a + v, 0) / values.length : 0;
    return {
      label: t('stats.mean'),
      value: values.length ? drillText(mode, mean) : '—',
      sub: values.length ? `${t('stats.best')} ${drillText(mode, Math.max(...values))} · ${t('stats.last')} ${drillText(mode, values[values.length - 1])}` : '',
      series: values,
    };
  }

  const heat = $derived.by(() => {
    const cells = stats?.heat ?? [];
    const total = cells.reduce((a, c) => a + c.count, 0);
    const counts = new Map<string, number>();
    const add = (k: string, n: number) => counts.set(k, (counts.get(k) ?? 0) + n);
    let misses = 0;
    for (const c of cells) {
      if (c.ring === 'miss') misses += c.count;
      // A single without its area is drawn half in each single bed.
      else if (c.ring === 'single') {
        add(`${c.segment}:inner`, c.count / 2);
        add(`${c.segment}:outer`, c.count / 2);
      } else add(`${c.segment}:${c.ring}`, c.count);
    }
    const max = Math.max(1, ...counts.values());
    const map = new Map<string, { value: number; label: string }>();
    for (const [k, n] of counts) {
      const [seg, ring] = k.split(':');
      const shown = Math.round(n * 10) / 10;
      map.set(k, {
        value: n / max,
        label: t('stats.heatLabel', { area: dartLabel(dart(Number(seg), ring as Ring)), n: shown, pct: pct(n, total) }),
      });
    }
    return { map, total, misses };
  });

  const visitRows = $derived.by(() => {
    if (!stats) return [];
    const total = stats.visits.reduce((a, n) => a + n, 0);
    return ['0–59', '60–99', '100–139', '140–179', '180'].map((label, i) => ({
      label,
      value: stats!.visits[i],
      text: `${stats!.visits[i]} · ${pct(stats!.visits[i], total)}`,
      strong: i >= 2,
    }));
  });
  const finishRows = $derived(
    (stats?.finishes ?? []).slice(0, 8).map((f, i) => ({
      label: f.segment === 25 ? 'BULL' : `D${f.segment}`,
      value: f.count,
      text: `${f.count} · ${pct(f.count, stats!.checkouts)}`,
      strong: i === 0,
    })),
  );
  const markRows = $derived.by(() => {
    const marks = new Map<number, number>();
    const mult: Record<string, number> = { double: 2, triple: 3, bull: 2, miss: 0 };
    for (const c of stats?.heat ?? []) {
      if ((c.segment >= 15 && c.segment <= 20) || c.segment === 25) marks.set(c.segment, (marks.get(c.segment) ?? 0) + c.count * (mult[c.ring] ?? 1));
    }
    return [20, 19, 18, 17, 16, 15, 25].map((s) => ({ label: s === 25 ? 'BULL' : String(s), value: marks.get(s) ?? 0, text: String(marks.get(s) ?? 0) }));
  });

  const drill = $derived.by(() => {
    if (!stats || !activeMode || !DRILLS.includes(activeMode)) return null;
    const sessions = drillSessions(stats, activeMode);
    const values = sessions.map(drillValue);
    return {
      kind: activeMode,
      sessions,
      values,
      best: values.length ? Math.max(...values) : 0,
      mean: values.length ? values.reduce((a, v) => a + v, 0) / values.length : 0,
    };
  });

  interface Column {
    label: string;
    value: (s: PlayerStats) => number | null;
    text: (v: number, s: PlayerStats) => string;
    /** Lower is better (darts per leg). */
    low?: boolean;
  }
  const legsCol: (pick: (s: PlayerStats) => { legsWon: number; legsPlayed: number }) => Column = (pick) => ({
    label: t('stats.legs'),
    value: (s) => (pick(s).legsPlayed ? pick(s).legsWon / pick(s).legsPlayed : null),
    text: (_, s) => `${pick(s).legsWon} / ${pick(s).legsPlayed}`,
  });
  const columns: Column[] = $derived.by(() => {
    const x01Avg: Column = { label: t('stats.average'), value: (s) => (s.darts ? avg(s.scored, s.darts) : null), text: decimal };
    const f9: Column = { label: t('stats.first9'), value: (s) => (s.first9Darts ? avg(s.first9Scored, s.first9Darts) : null), text: decimal };
    const co: Column = { label: t('stats.checkout'), value: (s) => (s.checkoutChances ? s.checkouts / s.checkoutChances : null), text: (v) => pct(v, 1) };
    const n180: Column = { label: '180', value: (s) => (s.darts ? s.n180 : null), text: String };
    const bestLeg: Column = { label: t('stats.bestLeg'), value: (s) => s.bestLeg, text: String, low: true };
    const mprCol: Column = { label: t('stats.mpr'), value: (s) => (s.cricket.darts ? mpr(s) : null), text: decimal };
    const atcBest: Column = { label: t('stats.atcBest'), value: (s) => s.atc.bestLeg, text: String, low: true };
    if (activeMode === null) return [{ ...x01Avg, label: t('stats.x01avg') }, f9, co, n180, bestLeg, mprCol, atcBest];
    if (activeMode === 'x01')
      return [x01Avg, f9, co, n180, { label: t('stats.bestCheckout'), value: (s) => s.bestCheckout || null, text: String }, bestLeg, legsCol((s) => s)];
    if (activeMode === 'cricket') return [mprCol, legsCol((s) => s.cricket)];
    if (activeMode === 'atc')
      return [{ ...atcBest, label: t('stats.bestLeg') }, { label: t('stats.dartsPerLeg'), value: atcPerLeg, text: decimal, low: true }, legsCol((s) => s.atc)];
    const kind = activeMode;
    const values = (s: PlayerStats) => drillSessions(s, kind).map(drillValue);
    return [
      { label: t('stats.sessionCount'), value: (s) => values(s).length || null, text: String },
      { label: t('stats.best'), value: (s) => (values(s).length ? Math.max(...values(s)) : null), text: (v) => drillText(kind, v) },
      { label: t('stats.mean'), value: (s) => (values(s).length ? values(s).reduce((a, v) => a + v, 0) / values(s).length : null), text: (v) => drillText(kind, v) },
    ];
  });
  const best = (c: Column) => {
    const vs = [...all.values()].map(c.value).filter((v): v is number => v !== null);
    const top = c.low ? Math.min(...vs) : Math.max(...vs);
    // Nobody stands out when everyone has the same number.
    return vs.length > 1 && vs.some((v) => v !== top) ? top : null;
  };
  /** Players with something to compare in the shown variant. */
  const compared = $derived(players.filter((p) => {
    const s = all.get(p.id);
    return s && columns.some((c) => c.value(s) !== null);
  }));
</script>

<svelte:window {onkeydown} />

{#snippet tile(label: string, value: string | number, sub?: string, hero?: boolean)}
  <div class="tile" class:hero>
    <span class="label">{label}</span>
    <b>{value}</b>
    {#if sub}<small>{sub}</small>{/if}
  </div>
{/snippet}

{#snippet heatmap()}
  <section class="panel">
    <h2 class="label">{t('stats.heat')}</h2>
    {#if heat.total}
      <div class="heat"><Board heat={heat.map} /></div>
      <div class="hint center">{t('stats.misses', { n: heat.misses, pct: pct(heat.misses, heat.total), total: heat.total })}</div>
    {:else}
      <p class="hint">{t('stats.heatEmpty')}</p>
    {/if}
  </section>
{/snippet}

<div class="scroller">
  <div class="wrap">
    <header class="head">
      <h1>{t('stats.title')}</h1>
      {#if hasBackend && players.length}
        <div class="range" role="radiogroup" aria-label={t('stats.range')}>
          {#each RANGES as r (r)}
            <label><input type="radio" name="range" value={r} bind:group={range} /> {t(r === 'all' ? 'stats.rangeAll' : (`stats.range${r}` as MessageKey))}</label>
          {/each}
        </div>
      {/if}
    </header>

    {#if !hasBackend}
      <p class="hint">{t('history.noBackend')}</p>
    {:else if error}
      <p class="err">{error}</p>
    {:else if !players.length}
      <p class="hint">{t('stats.noPlayers')}</p>
    {:else}
      <nav class="bar">
        <div class="who" role="tablist" aria-label={t('stats.player')}>
          {#each players as p (p.id)}
            <button role="tab" aria-selected={p.id === current} class:on={p.id === current} onclick={() => (current = p.id)}>{p.name}</button>
          {/each}
        </div>
        <span class="hint keys">
          {#each t('stats.keys').split(/(\{\w+\})/) as part, k (k)}
            {#if part === '{lr}'}<kbd>←</kbd><kbd>→</kbd>{:else if part === '{digits}'}<kbd>0</kbd>–<kbd>9</kbd>{:else}{part}{/if}
          {/each}
        </span>
      </nav>

      {#if ordered.length}
        <div class="games" role="tablist" aria-label={t('stats.variants')}>
          <button role="tab" aria-selected={active === null} class:on={active === null} onclick={() => (variant = null)}>
            <kbd>0</kbd>{t('stats.overview')}
          </button>
          {#each ordered as v, i (v.key)}
            {@const d = describe(v.key)}
            <button role="tab" aria-selected={active === v.key} class:on={active === v.key} class:drill={DRILLS.includes(v.mode)} title="{d.name} {d.rules}" onclick={() => (variant = v.key)}>
              {#if i < 9}<kbd>{i + 1}</kbd>{/if}{d.short}<span class="count">{v.games}</span>
            </button>
          {/each}
        </div>
      {:else if variants.for === loadedFor}
        <p class="hint">{t('stats.noGames')}</p>
      {/if}
    {/if}

    {#if stats && ordered.length}
      {#if active === null}
        <!-- Overview: one card per variant. -->
        <div class="cards">
          {#each ordered as v (v.key)}
            {@const d = describe(v.key)}
            {@const s = perVariant.get(v.key)}
            <button class="card" onclick={() => (variant = v.key)}>
              <span class="card-head">
                <b>{d.name}</b>
                {#if d.rules}<span class="rules">{d.rules}</span>{/if}
              </span>
              {#if s}
                {@const h = headline(v.mode, s)}
                <span class="label">{h.label}</span>
                <strong>{h.value}</strong>
                <span class="sub">{h.sub}</span>
                <Spark values={h.series.slice(-30)} />
              {/if}
              <span class="foot">{t('stats.games', { count: v.games })} · {t('stats.lastPlayed', { date: day(v.lastPlayed) })}</span>
            </button>
          {/each}
        </div>
        <div class="split">
          {@render heatmap()}
          <section class="panel">
            <h2 class="label">{t('stats.overview')}</h2>
            <div class="tiles">
              {@render tile(t('stats.gamesPlayed'), variants.list.reduce((a, v) => a + v.games, 0))}
              {@render tile(t('stats.dartsThrown'), heat.total)}
              {#if stats.darts}{@render tile(t('stats.x01avg'), decimal(avg(stats.scored, stats.darts)))}{/if}
              {#if stats.n180}{@render tile('180', stats.n180)}{/if}
              {#if stats.bestCheckout}{@render tile(t('stats.bestCheckout'), stats.bestCheckout)}{/if}
              {#if stats.cricket.darts}{@render tile(t('stats.mpr'), decimal(mpr(stats)))}{/if}
            </div>
          </section>
        </div>
      {:else if activeMode === 'x01'}
        <div class="tiles">
          {@render tile(t('stats.average'), decimal(avg(stats.scored, stats.darts)), t('stats.games', { count: stats.games }), true)}
          {@render tile(t('stats.first9'), decimal(avg(stats.first9Scored, stats.first9Darts)))}
          {@render tile(t('stats.checkout'), pct(stats.checkouts, stats.checkoutChances), `${stats.checkouts} / ${stats.checkoutChances}`)}
          {@render tile(t('stats.legs'), `${stats.legsWon} / ${stats.legsPlayed}`, pct(stats.legsWon, stats.legsPlayed))}
          {@render tile(t('stats.bestLeg'), stats.bestLeg ? t('stats.darts', { count: stats.bestLeg }) : '—')}
          {@render tile(t('stats.bestCheckout'), stats.bestCheckout || '—')}
          {@render tile(t('stats.highestVisit'), stats.highestVisit || '—')}
          {@render tile('180', stats.n180, `140+ ${stats.n140} · 100+ ${stats.n100}`)}
        </div>
        {#if stats.timeline.length}
          <section class="panel">
            <h2 class="label">{t('stats.trend')}</h2>
            <Trend
              points={stats.timeline.map((p) => ({
                value: p.average,
                second: p.first9,
                label: t('stats.point', { date: day(p.startedAt), avg: decimal(p.average), f9: decimal(p.first9) }),
              }))}
              legend={[t('stats.average'), t('stats.trendFirst9')]}
              ariaLabel={t('stats.trend')}
            />
          </section>
        {/if}
        <div class="split">
          {@render heatmap()}
          <div class="stack">
            <section class="panel">
              <h2 class="label">{t('stats.visits')}</h2>
              {#if stats.visits.some((n) => n)}
                <HBars rows={visitRows} ariaLabel={t('stats.visits')} />
              {:else}
                <p class="hint">{t('stats.visitsEmpty')}</p>
              {/if}
            </section>
            <section class="panel">
              <h2 class="label">{t('stats.finishes')}</h2>
              {#if finishRows.length}
                <HBars rows={finishRows} ariaLabel={t('stats.finishes')} />
              {:else}
                <p class="hint">{t('stats.finishesEmpty')}</p>
              {/if}
            </section>
          </div>
        </div>
      {:else if activeMode === 'cricket'}
        <div class="tiles">
          {@render tile(t('stats.mpr'), decimal(mpr(stats)), t('stats.games', { count: stats.cricket.games }), true)}
          {@render tile(t('stats.legs'), `${stats.cricket.legsWon} / ${stats.cricket.legsPlayed}`, pct(stats.cricket.legsWon, stats.cricket.legsPlayed))}
          {@render tile(t('stats.dartsThrown'), stats.cricket.darts)}
        </div>
        {#if stats.cricketTimeline.length}
          <section class="panel">
            <h2 class="label">{t('stats.mprTrend')}</h2>
            <Trend
              points={stats.cricketTimeline.map((p) => ({ value: p.value, label: t('stats.mprPoint', { date: day(p.startedAt), v: decimal(p.value) }) }))}
              format={(v) => decimal(v)}
              ariaLabel={t('stats.mprTrend')}
            />
          </section>
        {/if}
        <div class="split">
          <section class="panel">
            <h2 class="label">{t('stats.marksBy')}</h2>
            <HBars rows={markRows} ariaLabel={t('stats.marksBy')} />
          </section>
          {@render heatmap()}
        </div>
      {:else if activeMode === 'atc'}
        {@const per = atcPerLeg(stats)}
        <div class="tiles">
          {@render tile(t('stats.bestLeg'), stats.atc.bestLeg ? t('stats.darts', { count: stats.atc.bestLeg }) : '—', t('stats.games', { count: stats.atc.games }), true)}
          {@render tile(t('stats.dartsPerLeg'), per === null ? '—' : decimal(per))}
          {@render tile(t('stats.legs'), `${stats.atc.legsWon} / ${stats.atc.legsPlayed}`, pct(stats.atc.legsWon, stats.atc.legsPlayed))}
          {@render tile(t('stats.dartsThrown'), stats.atc.darts)}
        </div>
        <div class="split">
          {@render heatmap()}
          {#if stats.atcTimeline.length}
            <section class="panel">
              <h2 class="label">{t('stats.atcTrend')}</h2>
              <Trend
                points={stats.atcTimeline.map((p) => ({ value: p.value, label: t('stats.atcPoint', { date: day(p.startedAt), v: decimal(p.value) }) }))}
                ariaLabel={t('stats.atcTrend')}
              />
            </section>
          {/if}
        </div>
      {:else if drill}
        <div class="tiles">
          {@render tile(
            drill.kind === 'checkout' ? t('stats.successRate') : drill.kind === 'scoring' ? t('stats.average') : t('stats.score'),
            drill.values.length ? drillText(drill.kind, drill.mean) : '—',
            t('stats.sessions', { count: drill.sessions.length }),
            true,
          )}
          {@render tile(t('stats.best'), drill.values.length ? drillText(drill.kind, drill.best) : '—')}
          {@render tile(t('stats.last'), drill.values.length ? drillText(drill.kind, drill.values[drill.values.length - 1]) : '—')}
        </div>
        {#if drill.values.length}
          <section class="panel">
            <h2 class="label">{t('stats.drillTrend')}</h2>
            <Trend
              points={drill.sessions.map((g, i) => ({
                value: drill.values[i],
                label: t('stats.session', { date: day(g.startedAt), v: drillText(drill.kind, drill.values[i]) }),
              }))}
              format={(v) => drillText(drill.kind, v)}
              ariaLabel={t('stats.drillTrend')}
            />
          </section>
        {/if}
        <div class="split">
          {@render heatmap()}
          {#if drill.values.length}
            <section class="panel">
              <h2 class="label">{t('stats.recent')}</h2>
              <HBars
                rows={drill.sessions
                  .map((g, i) => ({ label: day(g.startedAt), value: Math.max(0, drill.values[i]), text: drillText(drill.kind, drill.values[i]), strong: drill.values[i] === drill.best }))
                  .slice(-10)
                  .reverse()}
                ariaLabel={t('stats.recent')}
              />
            </section>
          {/if}
        </div>
      {/if}

      {#if compared.length > 1}
        <section class="panel">
          <h2 class="label">{t('stats.compare')}{active ? ` · ${describe(active).short}` : ''}</h2>
          <div class="scroll">
            <table class="cmp">
              <thead>
                <tr>
                  <th>{t('stats.player')}</th>
                  {#each columns as c (c.label)}<th>{c.label}</th>{/each}
                </tr>
              </thead>
              <tbody>
                {#each compared as p (p.id)}
                  {@const s = all.get(p.id)!}
                  <tr class:on={p.id === current} onclick={() => (current = p.id)}>
                    <th>{p.name}</th>
                    {#each columns as c (c.label)}
                      {@const v = c.value(s)}
                      {@const top = v !== null && v === best(c)}
                      <td class:top title={top ? t('stats.bestCol') : undefined}>{v === null ? '—' : c.text(v, s)}</td>
                    {/each}
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        </section>
      {/if}
    {/if}
  </div>
</div>

<style>
  .scroller { height: 100%; overflow-y: auto; overflow-x: hidden; }
  .wrap { max-width: 1200px; margin-inline: auto; width: 100%; padding-block: 20px 40px; display: grid; gap: 16px; align-content: start; }
  .head { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 8px 16px; }
  h1 { margin: 0; font-family: var(--font-score); font-weight: 800; font-size: clamp(30px, 5vh, 44px); line-height: 1; text-transform: uppercase; letter-spacing: 0.02em; }
  h2 { margin: 0; font-weight: 400; }
  section { display: grid; gap: 10px; align-content: start; min-width: 0; }
  .panel { border: 1px solid var(--line); border-radius: var(--r); padding: 12px 14px; background: color-mix(in oklab, var(--bg-dark) 55%, transparent); }

  .bar { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 8px 16px; }
  .who { display: flex; flex-wrap: wrap; gap: 6px; }
  .who button, .games button {
    background: none; border: 1px solid var(--line); border-radius: var(--r); padding: 4px 12px; cursor: pointer; color: var(--muted); white-space: nowrap;
  }
  .who button.on { border-color: var(--accent); color: var(--fg); background: var(--bg-light); }
  .keys { display: inline-flex; align-items: center; gap: 4px; flex-wrap: wrap; }
  .keys kbd { font-size: 10px; }

  .games { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; padding-bottom: 12px; border-bottom: 1px solid var(--line); }
  .games button { display: inline-flex; align-items: center; gap: 8px; padding: 4px 10px; }
  .games button kbd { font-size: 10px; padding: 0 4px; color: var(--muted); }
  .games button.on { color: var(--bg); background: var(--accent); border-color: var(--accent); }
  .games button.on kbd { background: transparent; color: inherit; border-color: color-mix(in oklab, var(--bg) 40%, transparent); }
  .games .count { font-size: 11px; opacity: 0.7; font-variant-numeric: tabular-nums; }
  .games button.drill:not(.on) { border-style: dashed; }

  .range { display: flex; flex-wrap: wrap; gap: 4px; }
  .range label { border: 1px solid var(--line); border-radius: var(--r); padding: 3px 10px; cursor: pointer; font-size: 12px; color: var(--muted); white-space: nowrap; }
  .range input { position: absolute; opacity: 0; pointer-events: none; }
  .range label:has(input:checked) { border-color: var(--accent); color: var(--fg); background: var(--bg-light); }
  .range label:has(input:focus-visible) { outline: 2px solid var(--accent); outline-offset: 2px; }

  .tiles { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(100%, 150px), 1fr)); gap: 8px; }
  .tile { border: 1px solid var(--line); border-radius: var(--r); padding: 8px 12px; display: grid; gap: 2px; align-content: start; font-variant-numeric: tabular-nums; min-width: 0; }
  .tile b { font-size: 20px; font-weight: 600; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .tile.hero { grid-row: span 2; border-color: color-mix(in oklab, var(--accent) 50%, var(--line)); background: color-mix(in oklab, var(--accent) 7%, transparent); align-content: center; }
  .tile.hero b { font-family: var(--font-score); font-weight: 800; font-size: 48px; line-height: 1; color: var(--accent); }
  .tile small { color: var(--muted); font-size: 11px; }

  .cards { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(100%, 220px), 1fr)); gap: 10px; }
  .card {
    display: grid; gap: 2px; align-content: start; text-align: left; cursor: pointer; padding: 12px 14px;
    border: 1px solid var(--line); border-radius: var(--r); background: color-mix(in oklab, var(--bg-dark) 55%, transparent);
    font-variant-numeric: tabular-nums; min-width: 0; transition: border-color 0.12s;
  }
  .card:hover { border-color: var(--accent); }
  .card-head { display: flex; align-items: baseline; gap: 8px; margin-bottom: 6px; min-width: 0; }
  .card-head b { font-size: 15px; }
  .rules { color: var(--muted); font-size: 11px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .card strong { font-family: var(--font-score); font-weight: 800; font-size: 34px; line-height: 1.05; color: var(--accent); }
  .card .sub { font-size: 11px; color: var(--muted); min-height: 1.5em; }
  .card .foot { font-size: 10px; color: var(--muted); margin-top: 6px; text-transform: uppercase; letter-spacing: 0.06em; }

  .stack { display: grid; gap: 16px; align-content: start; min-width: 0; }
  .split { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 320px), 1fr)); gap: 16px; align-items: start; }
  .heat { width: min(100%, 380px); aspect-ratio: 1; justify-self: center; }
  .center { text-align: center; }

  .scroll { overflow-x: auto; }
  .cmp { border-collapse: collapse; width: 100%; font-variant-numeric: tabular-nums; }
  .cmp th, .cmp td { padding: 6px 10px; text-align: right; border-bottom: 1px solid var(--line); white-space: nowrap; }
  .cmp thead th { font-size: 10px; text-transform: uppercase; letter-spacing: 0.08em; color: var(--muted); font-weight: 400; }
  .cmp th:first-child { text-align: left; }
  .cmp tbody tr { cursor: pointer; }
  .cmp tbody tr:last-child > * { border-bottom: 0; }
  .cmp tbody tr.on { background: var(--bg-light); }
  .cmp td { color: var(--muted); }
  .cmp td.top { color: var(--fg); font-weight: 700; }
  .cmp td.top::before { content: '▲ '; color: var(--accent); font-size: 9px; vertical-align: middle; }
  .hint { color: var(--muted); font-size: 11px; margin: 0; }
  .err { color: var(--red); font-size: 12px; }
</style>
