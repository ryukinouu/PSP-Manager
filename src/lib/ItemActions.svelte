<script lang="ts">
  // What can be done with one thing on the stick: show it in File Explorer, copy it to the
  // computer, delete it.
  import { app, copyOut, remove, reveal } from './store.svelte.ts'
  import Icon from './Icon.svelte'

  let { rel, title, locked = false }: { rel: string; title: string; locked?: boolean } = $props()

  const busy = $derived(app.transfer?.state === 'running')
</script>

<div class="actions">
  <button class="btn btn-quiet btn-s btn-icon" title="Show in File Explorer" aria-label="Show {title} in File Explorer" onclick={() => reveal(rel)}>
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
