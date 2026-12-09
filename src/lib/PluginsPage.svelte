<script lang="ts">
  // The stick's plugins: every line of its plugin lists with a switch, and the plugin files no
  // list names yet. The lists are the custom firmware's own text files; this page edits them.
  import { count, formatSize, showIn } from './format.ts'
  import { addPlugin, app, pickAndAdd, remove, removePluginLine, reveal, setPluginEnabled, setPluginStyle } from './store.svelte.ts'
  import type { Place, PluginEntry, Style } from './types.ts'
  import { confirm } from './ui.svelte.ts'
  import Icon from './Icon.svelte'

  const plugins = $derived(app.library!.plugins)
  const on = $derived(plugins.entries.filter((e) => e.enabled).length)

  const PLACES: { value: Place; name: string }[] = [
    { value: 'game', name: 'In games' },
    { value: 'everywhere', name: 'Everywhere' },
    { value: 'home', name: 'On the home screen' },
    { value: 'ps1', name: 'In PS1 games' },
  ]
  const STYLES: { value: Style; name: string; detail: string }[] = [
    { value: 'ark', name: 'ARK-4', detail: 'One list: SEPLUGINS/PLUGINS.TXT' },
    { value: 'classic', name: 'PRO, ME or LME', detail: 'Three lists: game.txt, vsh.txt, pops.txt' },
  ]

  /** Where each plugin that is not in a list yet should run, by its path; the guess until changed. */
  let chosen = $state<Record<string, Place>>({})

  // The lists in the order they are read, each with its lines.
  const lists = $derived.by(() => {
    const found: { list: string; entries: PluginEntry[] }[] = []
    for (const entry of plugins.entries) {
      const last = found.find((l) => l.list === entry.list)
      if (last) last.entries.push(entry)
      else found.push({ list: entry.list, entries: [entry] })
    }
    return found
  })

  async function takeOut(entry: PluginEntry) {
    const ok = await confirm({
      title: `Take ${entry.name} out of the list?`,
      body: `Its line is removed from ${entry.list}. The plugin file itself stays on the PSP, and you can put it back in the list from this page.`,
      confirm: 'Take out',
    })
    if (ok) await removePluginLine(entry.list, entry.line)
  }
</script>

<div class="page">
  <header class="page-head">
    <div>
      <h1 class="page-title">Plugins</h1>
      <p class="page-sub">
        {#if plugins.entries.length > 0}
          {count(plugins.entries.length, 'plugin')} in the list{lists.length > 1 ? 's' : ''} · {on} switched on
        {:else}
          No plugin is in a list yet
        {/if}
      </p>
    </div>
    <button class="btn btn-ghost" disabled={app.planning} onclick={() => pickAndAdd(false)}><Icon name="plus" size={16} />Add</button>
  </header>

  {#if plugins.unsure}
    <section class="ask surface">
      <div class="words">
        <h2>Which custom firmware is on this PSP?</h2>
        <p>
          This memory stick does not show it, and each kind keeps its plugin list differently. New plugins are written to the list of
          the one you choose.
        </p>
      </div>
      <div class="styles" role="radiogroup" aria-label="Custom firmware">
        {#each STYLES as style (style.value)}
          <button class="style" role="radio" aria-checked={plugins.style === style.value} onclick={() => setPluginStyle(style.value)}>
            <span class="radio"></span>
            <span><strong>{style.name}</strong><small>{style.detail}</small></span>
          </button>
        {/each}
      </div>
    </section>
  {/if}

  {#if plugins.entries.length === 0 && plugins.unlisted.length === 0}
    <div class="empty">
      <Icon name="cable" size={30} stroke={1.5} />
      <strong>No plugins on this PSP</strong>
      <span>Drop a .prx file, a plugin's folder, or its zip or 7z. It is copied to SEPLUGINS and added to the plugin list for you.</span>
    </div>
  {/if}

  {#each lists as group (group.list)}
    <h2 class="section-title selectable">{group.list}</h2>
    <div class="rows surface">
      {#each group.entries as entry (entry.line)}
        <div class="row" class:off={!entry.enabled}>
          <button
            class="switch"
            role="switch"
            aria-checked={entry.enabled}
            aria-label="{entry.name} is {entry.enabled ? 'on' : 'off'}"
            onclick={() => setPluginEnabled(entry.list, entry.line, !entry.enabled)}
          ></button>
          <span class="about">
            <span class="name clip selectable" title={entry.path}>{entry.name}</span>
            <span class="sub clip">{entry.place}{entry.missing ? '' : ` · ${formatSize(entry.size)}`}</span>
          </span>
          {#if entry.missing}
            <span class="pill missing" title="The list names {entry.path}, but that file is not on the PSP"><Icon name="warn" size={13} />File missing</span>
          {/if}
          <div class="actions">
            {#if entry.rel && !entry.missing}
              <button
                class="btn btn-quiet btn-s btn-icon"
                title={showIn(app.fileManager)}
                aria-label={showIn(app.fileManager).replace('Show', `Show ${entry.name}`)}
                onclick={() => reveal(entry.rel!)}
              >
                <Icon name="external" size={15} />
              </button>
            {/if}
            <button class="btn btn-quiet btn-s btn-icon" title="Take out of the list" aria-label="Take {entry.name} out of the list" onclick={() => takeOut(entry)}>
              <Icon name="x" size={15} />
            </button>
          </div>
        </div>
      {/each}
    </div>
  {/each}

  {#if plugins.unlisted.length > 0}
    <h2 class="section-title">Not in a list</h2>
    <div class="rows surface">
      {#each plugins.unlisted as file (file.rel)}
        <div class="row">
          <span class="glyph"><Icon name="cable" size={16} /></span>
          <span class="about">
            <span class="name clip selectable" title={file.rel}>{file.name}</span>
            <span class="sub clip">{file.rel} · {formatSize(file.size)}</span>
          </span>
          <select class="choice" aria-label="Where {file.name} runs" value={chosen[file.rel] ?? file.guess} onchange={(e) => (chosen[file.rel] = e.currentTarget.value as Place)}>
            {#each PLACES as place (place.value)}
              <option value={place.value}>{place.name}</option>
            {/each}
          </select>
          <button class="btn btn-ghost btn-s" onclick={() => addPlugin(file.rel, chosen[file.rel] ?? file.guess)}>Add to the list</button>
          <button class="btn btn-quiet btn-s btn-icon danger" title="Delete from the PSP" aria-label="Delete {file.name}" onclick={() => remove([{ rel: file.rel, title: file.name }])}>
            <Icon name="trash" size={15} />
          </button>
        </div>
      {/each}
    </div>
  {/if}

  {#if plugins.entries.length > 0 || plugins.unlisted.length > 0}
    <p class="foot">
      <Icon name="info" size={14} />
      A change takes effect the next time the PSP starts a game or restarts its home screen. The first time a list is changed, the list
      as it was is kept beside it with “.psp-manager-backup” at the end of its name.
    </p>
  {/if}
</div>

<style>
  .ask {
    display: flex;
    align-items: center;
    gap: 20px;
    margin-bottom: 4px;
    padding: 18px 20px;
    border-color: color-mix(in oklab, var(--warn), transparent 70%);
  }
  .ask .words {
    flex: 1;
    min-width: 0;
  }
  .ask h2 {
    font-size: 15.5px;
  }
  .ask p {
    margin-top: 4px;
    color: var(--text-2);
  }
  .styles {
    display: grid;
    flex: none;
    gap: 6px;
  }
  .style {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 12px;
    border: 1px solid var(--line-2);
    border-radius: 10px;
    background: rgb(255 255 255 / 0.03);
    color: var(--text);
    text-align: left;
    cursor: pointer;
  }
  .style[aria-checked='true'] {
    border-color: var(--accent);
    background: color-mix(in oklab, var(--accent), transparent 92%);
  }
  .style strong {
    display: block;
    font-weight: 650;
  }
  .style small {
    color: var(--text-3);
    font-size: 12px;
  }
  .radio {
    flex: none;
    width: 14px;
    height: 14px;
    border: 2px solid var(--text-3);
    border-radius: 50%;
  }
  .style[aria-checked='true'] .radio {
    border: 4px solid var(--accent);
  }
  @container (max-width: 700px) {
    .ask {
      flex-direction: column;
      align-items: stretch;
    }
  }

  .about {
    display: grid;
    flex: 1;
    min-width: 0;
    line-height: 1.35;
  }
  .name {
    font-weight: 600;
  }
  .sub {
    color: var(--text-3);
    font-size: 12.5px;
  }
  .row.off .name {
    color: var(--text-2);
  }
  .glyph {
    display: grid;
    place-items: center;
    flex: none;
    width: 38px;
    height: 30px;
    color: var(--text-3);
  }
  .missing {
    border-color: color-mix(in oklab, var(--warn), transparent 60%);
    color: var(--warn);
  }
  .actions {
    display: flex;
    flex: none;
    gap: 2px;
  }
  .danger:hover {
    background: color-mix(in oklab, var(--danger), transparent 86%);
    color: var(--danger);
  }
  .foot {
    display: flex;
    gap: 8px;
    margin-top: 18px;
    color: var(--text-3);
    font-size: 12.5px;
  }
  .foot :global(svg) {
    margin-top: 2px;
  }
</style>
