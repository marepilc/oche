<script lang="ts">
  /** A tiny line of recent values, oldest left; stretches to the width it is given. */
  interface Props {
    values: number[];
    height?: number;
  }
  let { values, height = 28 }: Props = $props();
  const W = 100;
  const d = $derived.by(() => {
    if (values.length < 2) return '';
    const lo = Math.min(...values);
    const span = Math.max(...values) - lo || 1;
    return values.map((v, i) => `${i ? 'L' : 'M'}${(i / (values.length - 1)) * W} ${height - 2 - ((v - lo) / span) * (height - 4)}`).join('');
  });
</script>

<svg class="spark" viewBox="0 0 {W} {height}" preserveAspectRatio="none" style:height="{height}px" aria-hidden="true">
  {#if d}<path d={d} />{/if}
</svg>

<style>
  .spark { display: block; width: 100%; }
  path { fill: none; stroke: var(--accent); stroke-width: 1.5; vector-effect: non-scaling-stroke; stroke-linejoin: round; }
</style>
