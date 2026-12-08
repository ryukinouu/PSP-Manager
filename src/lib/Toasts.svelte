<script lang="ts">
  import { dismiss, toasts } from './ui.svelte.ts'
  import Icon from './Icon.svelte'
</script>

<div class="toasts" aria-live="polite">
  {#each toasts as t (t.id)}
    <div class="toast {t.tone}" role={t.tone === 'error' ? 'alert' : 'status'}>
      <span class="mark"><Icon name={t.tone === 'error' ? 'info' : 'check'} size={15} /></span>
      <span class="text">{t.text}</span>
      <button class="btn btn-quiet btn-s btn-icon" aria-label="Dismiss" onclick={() => dismiss(t.id)}>
        <Icon name="x" size={14} />
      </button>
    </div>
  {/each}
</div>

<style>
  .toasts {
    position: fixed;
    right: 20px;
    bottom: 20px;
    z-index: 70;
    display: flex;
    flex-direction: column;
    gap: 8px;
    max-width: min(420px, calc(100vw - 40px));
  }
  .toast {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 10px 8px 10px 12px;
    border: 1px solid var(--line-2);
    border-radius: var(--radius-m);
    background: var(--ink-4);
    box-shadow: var(--shadow-pop);
    line-height: 1.45;
    animation: rise 0.18s ease-out;
  }
  .mark {
    display: grid;
    place-items: center;
    flex: none;
    width: 22px;
    height: 22px;
    margin-top: 4px;
    border-radius: 50%;
    background: color-mix(in oklab, var(--ok), transparent 82%);
    color: var(--ok);
  }
  .toast.error .mark {
    background: color-mix(in oklab, var(--danger), transparent 82%);
    color: var(--danger);
  }
  .text {
    flex: 1;
    padding: 5px 0;
  }
  @keyframes rise {
    from {
      opacity: 0;
      transform: translateY(6px);
    }
  }
</style>
