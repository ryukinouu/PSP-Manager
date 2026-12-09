<script lang="ts">
  // Shown while files from the file manager are held over the window: where they will go.
  import { app } from './store.svelte.ts'
  import Icon from './Icon.svelte'

  const here = $derived(app.page === 'files' && app.folder !== '' ? app.folder : null)
</script>

{#if app.dragging}
  <div class="overlay" aria-hidden="true">
    <div class="frame" class:no={!app.stick}>
      <span class="mark"><Icon name={app.stick ? 'download' : 'psp'} size={34} stroke={1.6} /></span>
      {#if !app.stick}
        <h2>Connect your PSP first</h2>
        <p>Then drop these again.</p>
      {:else if app.recognise}
        <h2>Drop to add to {app.stick.name}</h2>
        <p>Each thing goes where the PSP looks for it{here ? `; what is not recognised goes into ${here}` : ''}. You see the plan first.</p>
      {:else}
        <h2>Drop to copy to {app.stick.name}</h2>
        <p>Copied as it is into {here ?? 'the folder you choose'}. You see the plan first.</p>
      {/if}
    </div>
  </div>
{/if}

<style>
  .overlay {
    position: fixed;
    inset: 0;
    z-index: 80;
    display: grid;
    padding: 14px;
    background: rgb(4 5 8 / 0.72);
    backdrop-filter: blur(5px);
    pointer-events: none;
    animation: fade 0.12s ease-out;
  }
  .frame {
    display: grid;
    place-content: center;
    justify-items: center;
    gap: 8px;
    padding: 24px;
    border: 2px dashed color-mix(in oklab, var(--accent), transparent 35%);
    border-radius: var(--radius-xl);
    background: radial-gradient(60% 50% at 50% 50%, color-mix(in oklab, var(--accent), transparent 90%), transparent);
    text-align: center;
  }
  .frame.no {
    border-color: var(--line-2);
    background: none;
  }
  .mark {
    display: grid;
    place-items: center;
    width: 72px;
    height: 72px;
    margin-bottom: 8px;
    border-radius: 22px;
    background: color-mix(in oklab, var(--accent), transparent 82%);
    color: var(--accent);
  }
  .no .mark {
    background: rgb(255 255 255 / 0.06);
    color: var(--text-2);
  }
  h2 {
    font-size: 22px;
  }
  p {
    max-width: 440px;
    color: var(--text-2);
  }
  @keyframes fade {
    from {
      opacity: 0;
    }
  }
</style>
