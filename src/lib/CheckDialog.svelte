<script lang="ts">
  // What a check of the memory stick found: whether it is failing, how much was read, the
  // files the faults are in, and what to do next.
  import { count, formatSize, verdict } from './format.ts'
  import { app, checkStick, copyOut } from './store.svelte.ts'
  import Icon from './Icon.svelte'

  let closeButton: HTMLButtonElement | undefined = $state()

  const report = $derived(app.checkReport)
  const found = $derived(report ? verdict(report) : null)
  // The saves are in one folder; it is copied whole, so it can be put back as it was.
  const saves = $derived.by(() => {
    const first = app.library?.saves[0]?.rel
    return first ? first.split('/').slice(0, -1).join('/') : null
  })

  $effect(() => {
    if (report) closeButton?.focus()
  })

  function close() {
    app.checkReport = null
  }

  function copySaves() {
    close()
    if (saves) void copyOut([saves])
  }

  function checkAll() {
    close()
    void checkStick(true)
  }
</script>

<svelte:window onkeydown={(e) => report && e.key === 'Escape' && close()} />

{#if report && found}
  <div class="backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && close()}>
    <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="check-title">
      <header>
        <span class="glyph {found.tone}"><Icon name={found.tone === 'good' ? 'check' : found.tone === 'none' ? 'info' : 'warn'} size={20} stroke={1.9} /></span>
        <div>
          <h2 id="check-title">{found.title}</h2>
          <p class="kind">{report.full ? 'Full check' : 'Quick check'} of the memory stick</p>
        </div>
        <button class="btn btn-quiet btn-icon" aria-label="Close" onclick={close}><Icon name="x" size={16} /></button>
      </header>

      <div class="body">
        {#each found.lines as line, i (i)}
          <p class:lead={i === 0}>{line}</p>
        {/each}

        <dl class="numbers">
          <div><dt>Read twice</dt><dd>{formatSize(report.compared)}</dd></div>
          <div><dt>On the stick</dt><dd>{formatSize(report.bytes)} in {count(report.files, 'file')}</dd></div>
          <div class:bad={report.different > 0}><dt>Read differently</dt><dd>{report.different > 0 ? formatSize(report.differentBytes) : 'Nothing'}</dd></div>
          {#if report.unreadable > 0}
            <div class="warn"><dt>Could not be read</dt><dd>{count(report.unreadable, 'part')}</dd></div>
          {/if}
        </dl>

        {#if report.faulty.length > 0}
          <h3>Where the faults are</h3>
          <ul class="faulty">
            {#each report.faulty as fault (fault.rel)}
              <li>
                <span class="rel clip selectable" title={fault.rel}>{fault.rel}</span>
                <span class="what">
                  {#if fault.different > 0}{formatSize(fault.differentBytes)} read differently{/if}{#if fault.different > 0 && fault.unreadable > 0}, {/if}{#if fault.unreadable > 0}{count(fault.unreadable, 'part')} unreadable{/if}
                </span>
              </li>
            {/each}
            {#if report.more > 0}
              <li class="more">and {count(report.more, 'file')} more</li>
            {/if}
          </ul>
        {/if}
      </div>

      <footer>
        {#if (found.tone === 'bad' || found.tone === 'warn') && saves}
          <button class="btn btn-ghost" onclick={copySaves}><Icon name="download" size={15} />Copy saves to the computer</button>
        {:else if found.tone === 'good' && !report.whole && !report.full}
          <button class="btn btn-ghost" onclick={checkAll}>Full check</button>
        {/if}
        <button class="btn btn-primary" bind:this={closeButton} onclick={close}>Close</button>
      </footer>
    </div>
  </div>
{/if}

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 50;
    display: grid;
    place-items: center;
    background: rgb(4 5 8 / 0.6);
    backdrop-filter: blur(6px);
    animation: fade 0.15s ease-out;
  }
  .dialog {
    display: flex;
    flex-direction: column;
    width: min(560px, calc(100vw - 48px));
    max-height: calc(100vh - 64px);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-l);
    background: var(--ink-3);
    box-shadow: var(--shadow-pop);
    animation: rise 0.16s ease-out;
  }
  header {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 18px 14px 14px 22px;
  }
  header > div {
    flex: 1;
    min-width: 0;
  }
  header h2 {
    font-size: 18px;
  }
  .kind {
    margin-top: 2px;
    color: var(--text-3);
    font-size: 12.5px;
  }
  .glyph {
    display: grid;
    place-items: center;
    flex: none;
    width: 40px;
    height: 40px;
    border-radius: 11px;
    background: rgb(255 255 255 / 0.06);
    color: var(--text-2);
  }
  .glyph.bad {
    background: color-mix(in oklab, var(--danger), transparent 84%);
    color: var(--danger);
  }
  .glyph.warn {
    background: color-mix(in oklab, var(--warn), transparent 84%);
    color: var(--warn);
  }
  .glyph.good {
    background: color-mix(in oklab, var(--ok), transparent 84%);
    color: var(--ok);
  }

  .body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 16px 22px;
    border-block: 1px solid var(--line);
    background: var(--ink-2);
  }
  .body p {
    color: var(--text-2);
    line-height: 1.55;
  }
  .body p + p {
    margin-top: 8px;
  }
  .body p.lead {
    color: var(--text);
  }
  .numbers {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(120px, 1fr));
    gap: 10px;
    margin: 16px 0 0;
  }
  .numbers div {
    padding: 9px 12px;
    border: 1px solid var(--line);
    border-radius: var(--radius-m);
  }
  .numbers dt {
    color: var(--text-3);
    font-size: 11.5px;
  }
  .numbers dd {
    margin: 2px 0 0;
    font-weight: 650;
    font-variant-numeric: tabular-nums;
  }
  .numbers .bad dd {
    color: var(--danger);
  }
  .numbers .warn dd {
    color: var(--warn);
  }
  h3 {
    margin: 18px 0 8px;
    color: var(--text-3);
    font-size: 11.5px;
    font-weight: 650;
    letter-spacing: 0.09em;
    text-transform: uppercase;
  }
  .faulty {
    margin: 0;
    padding: 0;
    list-style: none;
    font-size: 12.5px;
  }
  .faulty li {
    display: flex;
    gap: 12px;
    padding: 5px 0;
  }
  .faulty li + li {
    border-top: 1px solid var(--line);
  }
  .rel {
    flex: 1;
    color: var(--text);
  }
  .what {
    flex: none;
    color: var(--danger);
  }
  .more {
    color: var(--text-3);
  }

  footer {
    display: flex;
    justify-content: flex-end;
    gap: 10px;
    padding: 14px 22px;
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
