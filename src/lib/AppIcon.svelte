<script lang="ts">
  // An app's tile: its glyph (the catalog's `glyph`) on its accent colour, or its initial if this
  // hub does not know the glyph. So it works for any app the catalog adds.
  import Icon, { PATHS } from './Icon.svelte'

  let {
    name,
    accent = null,
    glyph = null,
    size = 48,
  }: { name: string; accent?: string | null; glyph?: string | null; size?: number } = $props()

  const letter = $derived(name.trim().charAt(0).toUpperCase())
  const known = $derived(glyph !== null && glyph in PATHS)
</script>

<div
  class="tile"
  style:--accent={accent ?? 'var(--violet)'}
  style:width="{size}px"
  style:height="{size}px"
  style:font-size="{Math.round(size * 0.44)}px"
  style:border-radius="{Math.round(size * 0.28)}px"
  aria-hidden="true"
>
  {#if known && glyph}
    <Icon name={glyph} size={Math.round(size * 0.52)} stroke={size >= 40 ? 1.9 : 2.1} />
  {:else}
    {letter}
  {/if}
</div>

<style>
  .tile {
    display: grid;
    place-items: center;
    flex: none;
    font-family: var(--font-display);
    font-weight: 650;
    color: var(--ink-0);
    background: linear-gradient(
      140deg,
      color-mix(in oklab, var(--accent), white 24%),
      color-mix(in oklab, var(--accent), black 26%)
    );
    box-shadow:
      inset 0 1px 0 rgb(255 255 255 / 0.3),
      0 10px 24px -12px var(--accent);
  }
</style>
