<script lang="ts">
  // What can be done with one thing on the stick: show it in the file manager, copy it to the
  // computer, delete it; and for a game's disc image, apply a patch to it.
  import { showIn } from './format.ts'
  import { app, copyOut, patchGame, remove, reveal } from './store.svelte.ts'
  import Icon from './Icon.svelte'

  let { rel, title, locked = false, patchable = false }: { rel: string; title: string; locked?: boolean; patchable?: boolean } = $props()

  const busy = $derived(app.transfer?.state === 'running')
</script>

<div class="actions">
  {#if patchable}
    <button
      class="btn btn-quiet btn-s btn-icon"
      title="Apply a patch (a translation, a fix)…"
      aria-label="Apply a patch to {title}"
      disabled={busy || app.patchPlanning}
      onclick={() => patchGame(rel)}
    >
      <Icon name="patch" size={15} />
    </button>
  {/if}
  <button
    class="btn btn-quiet btn-s btn-icon"
    title={showIn(app.fileManager)}
    aria-label={showIn(app.fileManager).replace('Show', `Show ${title}`)}
    onclick={() => reveal(rel)}
  >
    <Icon name="external" size={15} />
  </button>
  <button
    class="btn btn-quiet btn-s btn-icon"
    title="Copy to your computer"
    aria-label="Copy {title} to your computer"
    disabled={busy}
    onclick={() => copyOut([rel])}
  >
    <Icon name="download" size={15} />
  </button>
  <button
    class="btn btn-quiet btn-s btn-icon danger"
    title={locked ? 'The PSP needs this, so it is kept' : 'Delete from the PSP'}
    aria-label="Delete {title}"
    disabled={locked || busy}
    onclick={() => remove([{ rel, title }])}
  >
    <Icon name="trash" size={15} />
  </button>
</div>

<style>
  .actions {
    display: flex;
    flex: none;
    gap: 2px;
  }
  button:disabled {
    opacity: 0.35;
  }
  .danger:not(:disabled):hover {
    background: color-mix(in oklab, var(--danger), transparent 86%);
    color: var(--danger);
  }
</style>
