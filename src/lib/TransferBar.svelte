<script lang="ts">
  // The copy that is running: what is being copied (or patched), how far it is, and a way to
  // stop it. The same for a check of the memory stick.
  import { formatSize, percent } from './format.ts'
  import { app, cancelTransfer } from './store.svelte.ts'
  import Icon from './Icon.svelte'

  const t = $derived(app.transfer?.state === 'running' ? app.transfer : null)
  const c = $derived(t ? null : app.checking)
  const part = $derived(t ? percent(t.done, t.total) : c ? percent(c.done, c.total) : 0)
</script>

{#if t}
  <div class="bar" role="status" aria-live="off">
    <span class="mark"><Icon name={t.patch ? 'patch' : t.out ? 'download' : 'arrow-right'} size={16} /></span>
    <div class="about">
      <p class="what clip">{t.patch ? 'Patching' : t.out ? 'Copying to your computer' : 'Copying to the PSP'}: <strong>{t.item}</strong></p>
      <div class="track" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(part)}>
        <span style:width="{part}%"></span>
      </div>
      <p class="numbers">
        <span>{t.count > 1 ? `${Math.min(t.index, t.count)} of ${t.count} · ` : ''}{formatSize(t.done)} of {formatSize(t.total)}</span>
        <span>{Math.round(part)}%</span>
      </p>
    </div>
    <button class="btn btn-ghost btn-s" onclick={cancelTransfer}>Stop</button>
  </div>
{:else if c}
  <div class="bar check" role="status" aria-live="off">
    <span class="mark"><Icon name="card" size={16} /></span>
    <div class="about">
      <p class="what clip">
        {c.full ? 'Full check' : 'Quick check'} of the memory stick{#if c.file}: <strong>{c.file}</strong>{/if}
      </p>
      <div class="track" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(part)}>
        <span style:width="{part}%"></span>
      </div>
      <p class="numbers">
        <span>{formatSize(c.done)} of {formatSize(c.total)} read twice</span>
        <span>{Math.round(part)}%</span>
      </p>
    </div>
    <button class="btn btn-ghost btn-s" onclick={cancelTransfer}>Stop</button>
  </div>
{/if}

<style>
  .bar {
    position: fixed;
    left: calc(224px + 24px);
    bottom: 20px;
    z-index: 40;
    display: flex;
    align-items: center;
    gap: 14px;
    width: min(460px, calc(100vw - 224px - 48px));
    padding: 12px 14px;
    border: 1px solid var(--line-2);
    border-radius: var(--radius-l);
    background: var(--ink-4);
    box-shadow: var(--shadow-pop);
    animation: rise 0.18s ease-out;
  }
  .mark {
    display: grid;
    place-items: center;
    flex: none;
    width: 34px;
    height: 34px;
    border-radius: 10px;
    background: color-mix(in oklab, var(--accent), transparent 84%);
    color: var(--accent);
  }
  .about {
    flex: 1;
    min-width: 0;
  }
  .what {
    color: var(--text-2);
  }
  .what strong {
    color: var(--text);
    font-weight: 600;
  }
  .track {
    height: 5px;
    margin: 7px 0 5px;
    overflow: hidden;
    border-radius: 999px;
    background: rgb(255 255 255 / 0.09);
  }
  .track span {
    display: block;
    height: 100%;
    border-radius: 999px;
    background: var(--accent);
    transition: width 0.2s linear;
  }
  .numbers {
    display: flex;
    justify-content: space-between;
    color: var(--text-3);
    font-size: 12px;
    font-variant-numeric: tabular-nums;
  }
  @keyframes rise {
    from {
      opacity: 0;
      transform: translateY(8px);
    }
  }
</style>
