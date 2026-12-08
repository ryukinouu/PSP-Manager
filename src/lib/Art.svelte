<script lang="ts">
  // The picture of something on the stick (a game's icon, a save's, a photo), or a glyph where
  // there is none or it cannot be read.
  import { imageUrl } from './api.ts'
  import { app } from './store.svelte.ts'
  import Icon from './Icon.svelte'

  let {
    rel,
    version,
    has,
    glyph,
    cover = false,
  }: { rel: string; version: number; has: boolean; glyph: string; cover?: boolean } = $props()

  let broken = $state(false)
  const src = $derived(app.stick && has ? imageUrl(app.stick.root, rel, version) : null)
  $effect(() => {
    void src
    broken = false
  })
</script>

<div class="art" class:cover>
  {#if src && !broken}
    <img {src} alt="" loading="lazy" decoding="async" draggable="false" onerror={() => (broken = true)} />
  {:else}
    <Icon name={glyph} size={26} stroke={1.6} />
  {/if}
</div>

<style>
  .art {
    display: grid;
    place-items: center;
    width: 100%;
    height: 100%;
    overflow: hidden;
    background:
      radial-gradient(120% 90% at 20% 0%, color-mix(in oklab, var(--accent), transparent 88%), transparent 60%), var(--ink-3);
    color: var(--text-3);
  }
  img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .cover img {
    object-fit: cover;
  }
</style>
