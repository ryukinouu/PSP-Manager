<script lang="ts">
  import { answer, dialog } from './ui.svelte.ts'

  let confirmButton: HTMLButtonElement | undefined = $state()
  $effect(() => {
    if (dialog.current) confirmButton?.focus()
  })
</script>

<svelte:window onkeydown={(e) => dialog.current && e.key === 'Escape' && answer(false)} />

{#if dialog.current}
  {@const d = dialog.current}
  <div class="backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && answer(false)}>
    <div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="dialog-title" aria-describedby="dialog-body">
      <h2 id="dialog-title">{d.title}</h2>
      <p id="dialog-body">{d.body}</p>
      <div class="buttons">
        <button class="btn btn-ghost" onclick={() => answer(false)}>Cancel</button>
        <button class="btn btn-primary" class:btn-danger={d.danger} bind:this={confirmButton} onclick={() => answer(true)}>
          {d.confirm}
        </button>
      </div>
    </div>
  </div>
{/if}

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 60;
    display: grid;
    place-items: center;
    background: rgb(4 5 8 / 0.6);
    backdrop-filter: blur(6px);
    animation: fade 0.15s ease-out;
  }
  .dialog {
    width: min(440px, calc(100vw - 48px));
    padding: 22px;
    border: 1px solid var(--line-2);
    border-radius: var(--radius-l);
    background: var(--ink-3);
    box-shadow: var(--shadow-pop);
    animation: rise 0.16s ease-out;
  }
  h2 {
    margin-bottom: 8px;
    font-size: 17px;
  }
  p {
    color: var(--text-2);
    line-height: 1.55;
    overflow-wrap: anywhere;
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 22px;
  }
  @keyframes fade {
    from {
      opacity: 0;
    }
  }
  @keyframes rise {
    from {
      opacity: 0;
      transform: translateY(8px) scale(0.985);
    }
  }
</style>
