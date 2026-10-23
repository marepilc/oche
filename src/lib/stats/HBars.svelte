<script lang="ts">
  /** Labelled horizontal bars, e.g. a distribution of visits. */
  interface Props {
    rows: { label: string; value: number; text: string; strong?: boolean }[];
    ariaLabel: string;
  }
  let { rows, ariaLabel }: Props = $props();
  const top = $derived(Math.max(1, ...rows.map((r) => r.value)));
</script>

<div class="hbars" role="list" aria-label={ariaLabel}>
  {#each rows as r, i (i)}
    <div class="row" role="listitem">
      <span class="lab">{r.label}</span>
      <span class="track"><span class="bar" class:strong={r.strong} style:width="{(r.value / top) * 100}%"></span></span>
      <span class="val">{r.text}</span>
    </div>
  {/each}
</div>

<style>
  .hbars { display: grid; grid-template-columns: max-content 1fr max-content; gap: 6px 10px; align-items: center; }
  .row { display: contents; }
  .row > * { font-size: 12px; font-variant-numeric: tabular-nums; }
  .lab { color: var(--muted); text-align: right; white-space: nowrap; }
  .track { height: 10px; border-radius: 3px; background: var(--bg-dark); overflow: hidden; }
  .bar { display: block; height: 100%; border-radius: 3px; background: color-mix(in oklab, var(--accent) 65%, transparent); }
  .bar.strong { background: var(--accent); }
  .val { white-space: nowrap; text-align: right; }
</style>
