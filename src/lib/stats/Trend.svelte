<script lang="ts">
  /**
   * One series over time (plus an optional dashed second one), with a crosshair tooltip.
   * Points are evenly spaced (one per game).
   */
  interface Props {
    points: { value: number; second?: number; label: string }[];
    height?: number;
    ariaLabel: string;
    /** Legend entries for the two series; the second is shown only when points carry `second`. */
    legend?: [string, string];
    format?: (v: number) => string;
  }
  let { points, height = 180, ariaLabel, legend, format = (v) => String(v) }: Props = $props();

  let width = $state(600);
  let hover = $state<number | null>(null);

  const M = { top: 10, right: 12, bottom: 10, left: 38 };
  const hasSecond = $derived(points.some((p) => p.second !== undefined));

  /** Round axis steps: 1, 2, 2.5 or 5 times a power of ten. */
  function niceStep(span: number) {
    const raw = span / 4;
    const p = 10 ** Math.floor(Math.log10(raw));
    return ([1, 2, 2.5, 5, 10].find((m) => m * p >= raw) ?? 10) * p;
  }
  const scale = $derived.by(() => {
    const vs = points.flatMap((p) => (p.second === undefined ? [p.value] : [p.value, p.second]));
    let min = Math.min(...vs);
    let max = Math.max(...vs);
    if (max - min < 1e-9) {
      min -= Math.max(1, Math.abs(min) * 0.1);
      max += Math.max(1, Math.abs(max) * 0.1);
    }
    const step = niceStep(max - min);
    const lo = Math.max(min >= 0 ? 0 : -Infinity, Math.floor(min / step) * step);
    const hi = Math.ceil(max / step) * step;
    const ticks: number[] = [];
    for (let v = lo; v <= hi + step / 1000; v += step) ticks.push(Math.round(v * 1000) / 1000);
    return { lo, hi, ticks };
  });
  const x = (i: number) => M.left + (points.length < 2 ? (width - M.left - M.right) / 2 : (i / (points.length - 1)) * (width - M.left - M.right));
  const y = (v: number) => M.top + (1 - (v - scale.lo) / (scale.hi - scale.lo)) * (height - M.top - M.bottom);
  const line = (vs: (number | undefined)[]) =>
    vs.map((v, i) => (v === undefined ? '' : `${i && vs[i - 1] !== undefined ? 'L' : 'M'}${x(i)} ${y(v)}`)).join('');
  const path = $derived(line(points.map((p) => p.value)));
  const path2 = $derived(hasSecond ? line(points.map((p) => p.second)) : '');
  const area = $derived(points.length > 1 ? `${path}L${x(points.length - 1)} ${height - M.bottom}L${x(0)} ${height - M.bottom}Z` : '');

  function move(e: PointerEvent) {
    const rect = (e.currentTarget as SVGElement).getBoundingClientRect();
    const px = e.clientX - rect.left;
    if (points.length < 2) return void (hover = 0);
    const i = Math.round(((px - M.left) / (width - M.left - M.right)) * (points.length - 1));
    hover = Math.max(0, Math.min(points.length - 1, i));
  }
</script>

<div class="trend" bind:clientWidth={width}>
  {#if legend}
    <div class="legend">
      <span><i class="sw"></i>{legend[0]}</span>
      {#if hasSecond}<span><i class="sw dash"></i>{legend[1]}</span>{/if}
    </div>
  {/if}
  <div class="plot">
    <svg {width} {height} role="img" aria-label={ariaLabel} onpointermove={move} onpointerleave={() => (hover = null)}>
      {#each scale.ticks as v (v)}
        <line class="grid" x1={M.left} x2={width - M.right} y1={y(v)} y2={y(v)} />
        <text class="tick" x={M.left - 8} y={y(v)}>{format(v)}</text>
      {/each}
      {#if area}<path class="area" d={area} />{/if}
      {#if hover !== null}
        <line class="cross" x1={x(hover)} x2={x(hover)} y1={M.top} y2={height - M.bottom} />
      {/if}
      {#if path2}<path class="line second" d={path2} />{/if}
      <path class="line" d={path} />
      {#if points.length <= 60}
        {#each points as p, i (i)}
          <circle class="dot" cx={x(i)} cy={y(p.value)} r="3" />
        {/each}
      {/if}
      {#if hover !== null}
        <circle class="dot on" cx={x(hover)} cy={y(points[hover].value)} r="5" />
      {/if}
      <rect class="hit" x={M.left} y="0" width={Math.max(0, width - M.left - M.right)} {height} />
    </svg>
    {#if hover !== null}
      <div class="tip" style:left="{Math.min(Math.max(x(hover), 110), width - 110)}px">{points[hover].label}</div>
    {/if}
  </div>
</div>

<style>
  .trend { width: 100%; min-width: 0; display: grid; gap: 6px; }
  .plot { position: relative; }
  svg { display: block; overflow: visible; }
  .legend { display: flex; gap: 14px; font-size: 11px; color: var(--muted); }
  .legend span { display: inline-flex; align-items: center; gap: 6px; }
  .sw { width: 16px; height: 0; border-top: 2px solid var(--accent); }
  .sw.dash { border-top: 2px dashed color-mix(in oklab, var(--fg) 55%, transparent); }
  .grid { stroke: var(--line); stroke-width: 1; }
  .tick { fill: var(--muted); font: 10px var(--font-ui); text-anchor: end; dominant-baseline: central; font-variant-numeric: tabular-nums; }
  .area { fill: var(--accent); opacity: 0.08; }
  .line { fill: none; stroke: var(--accent); stroke-width: 2; stroke-linejoin: round; stroke-linecap: round; }
  .line.second { stroke: color-mix(in oklab, var(--fg) 55%, transparent); stroke-width: 1.5; stroke-dasharray: 4 4; }
  .dot { fill: var(--accent); stroke: var(--bg); stroke-width: 2; pointer-events: none; }
  .cross { stroke: var(--muted); stroke-width: 1; stroke-dasharray: 2 3; }
  .hit { fill: transparent; }
  .tip {
    position: absolute; top: -6px; transform: translate(-50%, -100%); pointer-events: none; white-space: nowrap;
    background: var(--bg-light); border: 1px solid var(--line); border-radius: var(--r); padding: 3px 8px; font-size: 11px; color: var(--fg);
  }
</style>
