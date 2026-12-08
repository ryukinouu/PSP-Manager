<script lang="ts">
  // The window's left side: the PSP and how full it is, its pages with how much is in each,
  // the Add button, Settings and the version.
  import { count, formatSize, percent } from './format.ts'
  import { app, go, pickAndAdd, select } from './store.svelte.ts'
  import type { Page } from './types.ts'
  import Icon from './Icon.svelte'

  const lib = $derived(app.library)

  const pages: { page: Page; name: string; icon: string; label?: string }[] = [
    { page: 'overview', name: 'Overview', icon: 'home' },
    { page: 'games', name: 'Games', icon: 'gamepad', label: 'On the PSP' },
    { page: 'homebrew', name: 'Homebrew', icon: 'box' },
    { page: 'saves', name: 'Saves', icon: 'save' },
    { page: 'plugins', name: 'Plugins', icon: 'cable' },
    { page: 'music', name: 'Music', icon: 'music', label: 'Media' },
    { page: 'pictures', name: 'Pictures', icon: 'image' },
    { page: 'videos', name: 'Videos', icon: 'film' },
    { page: 'themes', name: 'Themes', icon: 'palette' },
    { page: 'files', name: 'All files', icon: 'folder', label: 'Memory stick' },
  ]

  function amount(page: Page): number | null {
    if (!lib) return null
    switch (page) {
      case 'overview':
      case 'files':
      case 'settings':
        return null
      case 'plugins':
        return lib.plugins.entries.length + lib.plugins.unlisted.length
      default:
        return lib[page].length
    }
  }

  const used = $derived(app.stick ? app.stick.total - app.stick.free : 0)
</script>

<nav class="side" aria-label="PSP-Manager">
  <div class="device" class:none={!app.stick}>
    {#if app.stick}
      <div class="who">
        <span class="tile"><Icon name="psp" size={19} stroke={1.9} /></span>
        <span class="names">
          <span class="name clip" title={app.stick.name}>{app.stick.name}</span>
          <span class="place clip" title={app.stick.place}>{app.stick.folder ? 'Folder' : 'Connected'} · {app.stick.place}</span>
        </span>
      </div>
      {#if app.stick.total > 0}
        <div class="bar" role="img" aria-label="{formatSize(used)} used of {formatSize(app.stick.total)}">
          <span style:width="{percent(used, app.stick.total)}%" class:full={percent(used, app.stick.total) > 92}></span>
        </div>
        <p class="room"><strong>{formatSize(app.stick.free)}</strong> free of {formatSize(app.stick.total)}</p>
      {/if}
      {#if app.sticks.length > 1}
        <select class="choice other" aria-label="Show another PSP" value={app.stick.root} onchange={(e) => select(e.currentTarget.value)}>
          {#each app.sticks as stick (stick.root)}
            <option value={stick.root}>{stick.name} ({stick.place})</option>
          {/each}
        </select>
      {/if}
    {:else}
      <div class="who">
        <span class="tile off"><Icon name="psp" size={19} stroke={1.9} /></span>
        <span class="names">
          <span class="name">No PSP</span>
          <span class="place">Waiting for USB mode</span>
        </span>
      </div>
    {/if}
  </div>

  {#each pages as p (p.page)}
    {#if p.label}<p class="label">{p.label}</p>{/if}
    {@const n = amount(p.page)}
    <button class="item" class:active={app.page === p.page} disabled={!app.stick} onclick={() => go(p.page)}>
      <span class="glyph"><Icon name={p.icon} size={17} /></span>
      <span class="name clip">{p.name}</span>
      {#if n !== null && n > 0}<span class="count" aria-label={count(n, 'item')}>{n}</span>{/if}
    </button>
  {/each}

  <div class="spacer"></div>

  <button class="btn btn-primary add" disabled={!app.stick || app.planning} onclick={() => pickAndAdd(false)}>
    <Icon name="plus" size={16} />Add to PSP
  </button>

  <button class="item" class:active={app.page === 'settings'} onclick={() => go('settings')}>
    <span class="glyph"><Icon name="settings" size={17} /></span>
    <span class="name">Settings</span>
  </button>
  {#if app.version}<p class="version">Version {app.version}</p>{/if}
</nav>

<style>
  .side {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-height: 0;
    padding: 10px 10px 12px;
    overflow-y: auto;
  }

  /* The PSP: a card in the app's colour. */
  .device {
    margin-bottom: 6px;
    padding: 11px 12px;
    border: 1px solid var(--line);
    border-radius: 13px;
    background: linear-gradient(160deg, color-mix(in oklab, var(--accent), transparent 90%), transparent 62%), var(--ink-2);
  }
  .device.none {
    background: var(--ink-2);
  }
  .who {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .tile {
    display: grid;
    place-items: center;
    flex: none;
    width: 34px;
    height: 34px;
    border-radius: 10px;
    background: linear-gradient(140deg, color-mix(in oklab, var(--accent), white 24%), color-mix(in oklab, var(--accent), black 26%));
    color: var(--ink-0);
    box-shadow: inset 0 1px 0 rgb(255 255 255 / 0.3);
  }
  .tile.off {
    background: var(--ink-4);
    color: var(--text-3);
    box-shadow: none;
  }
  .names {
    display: grid;
    min-width: 0;
    line-height: 1.3;
  }
  .names .name {
    font-weight: 650;
  }
  .place {
    color: var(--text-3);
    font-size: 12px;
  }
  .bar {
    height: 6px;
    margin-top: 12px;
    overflow: hidden;
    border-radius: 999px;
    background: rgb(255 255 255 / 0.08);
  }
  .bar span {
    display: block;
    height: 100%;
    min-width: 3px;
    border-radius: 999px;
    background: var(--accent);
    transition: width 0.3s;
  }
  .bar span.full {
    background: var(--warn);
  }
  .room {
    margin-top: 6px;
    color: var(--text-3);
    font-size: 12px;
  }
  .room strong {
    color: var(--text-2);
    font-weight: 600;
  }
  .other {
    width: 100%;
    margin-top: 10px;
  }

  .item {
    display: flex;
    align-items: center;
    gap: 10px;
    flex: none;
    height: 32px;
    padding: 0 10px 0 8px;
    border: 0;
    border-radius: 9px;
    background: none;
    color: var(--text-2);
    font-weight: 550;
    text-align: left;
    cursor: pointer;
    transition:
      background 0.12s,
      color 0.12s;
  }
  .item:hover:not(:disabled) {
    background: rgb(255 255 255 / 0.05);
    color: var(--text);
  }
  .item.active:not(:disabled) {
    background: rgb(255 255 255 / 0.08);
    color: var(--text);
  }
  .item.active:not(:disabled) .glyph {
    color: var(--accent);
  }
  .item:disabled {
    color: var(--text-3);
    opacity: 0.55;
    cursor: default;
  }
  .glyph {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
  }
  .item .name {
    flex: 1;
  }
  .count {
    min-width: 22px;
    padding: 0 6px;
    border-radius: 999px;
    background: rgb(255 255 255 / 0.06);
    color: var(--text-3);
    font-size: 11.5px;
    font-weight: 600;
    line-height: 18px;
    text-align: center;
  }

  .label {
    margin: 10px 0 3px 10px;
    color: var(--text-3);
    font-size: 11px;
    font-weight: 650;
    letter-spacing: 0.09em;
    text-transform: uppercase;
  }

  .spacer {
    flex: 1;
    min-height: 10px;
  }
  .add {
    flex: none;
    margin-bottom: 8px;
  }
  .version {
    margin: 4px 2px 0 10px;
    color: var(--text-3);
    font-size: 12px;
  }
</style>
