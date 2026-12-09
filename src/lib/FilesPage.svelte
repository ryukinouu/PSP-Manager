<script lang="ts">
  // The memory stick as plain folders and files, for what the other pages do not show. What is
  // dropped while this page is open and is not recognised goes into the folder shown here.
  import { count, crumbs, formatDate, formatSize, openIn, showIn } from './format.ts'
  import { app, openFolder, pickAndAdd, refresh, reveal } from './store.svelte.ts'
  import Icon from './Icon.svelte'
  import ItemActions from './ItemActions.svelte'

  const entries = $derived(app.entries ?? [])
  const path = $derived(crumbs(app.folder))
  const folders = $derived(entries.filter((e) => e.folder).length)
  const up = $derived(path.length > 1 ? path[path.length - 2].rel : '')
</script>

<div class="page">
  <header class="page-head">
    <div>
      <h1 class="page-title">All files</h1>
      <p class="page-sub">
        {#if app.entries}
          {count(folders, 'folder')}, {count(entries.length - folders, 'file')}
        {:else}
          Reading…
        {/if}
      </p>
    </div>
    <button class="btn btn-quiet" title={showIn(app.fileManager).replace('Show', 'Show this folder')} onclick={() => reveal(app.folder)}>
      <Icon name="external" size={15} />{openIn(app.fileManager)}
    </button>
    <button class="btn btn-ghost" disabled={app.planning} onclick={() => pickAndAdd(false)}><Icon name="plus" size={16} />Add here</button>
  </header>

  <nav class="path surface" aria-label="Folder">
    <button class="btn btn-quiet btn-s btn-icon" title="Up one folder" aria-label="Up one folder" disabled={path.length === 0} onclick={() => openFolder(up)}>
      <Icon name="arrow-up" size={15} />
    </button>
    <button class="crumb" class:here={path.length === 0} onclick={() => openFolder('')}>
      <Icon name="psp" size={15} />{app.stick?.name}
    </button>
    {#each path as part (part.rel)}
      <Icon name="chevron-right" size={13} />
      <button class="crumb clip" class:here={part.rel === app.folder} onclick={() => openFolder(part.rel)}>{part.name}</button>
    {/each}
    <span class="gap"></span>
    <button class="btn btn-quiet btn-s btn-icon" title="Read the folder again" aria-label="Read the folder again" onclick={refresh}>
      <Icon name="refresh" size={14} spin={app.loading} />
    </button>
  </nav>

  {#if app.entries && entries.length === 0}
    <div class="empty">
      <Icon name="folder" size={30} stroke={1.5} />
      <strong>This folder is empty</strong>
      <span>Drop files here to copy them into it.</span>
    </div>
  {:else if entries.length > 0}
    <div class="rows surface">
      {#each entries as entry (entry.rel)}
        <div class="row">
          {#if entry.folder}
            <button class="open" onclick={() => openFolder(entry.rel)}>
              <span class="glyph folder"><Icon name="folder" size={17} /></span>
              <span class="clip name">{entry.name}</span>
            </button>
          {:else}
            <span class="open">
              <span class="glyph"><Icon name="file" size={17} /></span>
              <span class="clip name selectable">{entry.name}</span>
            </span>
          {/if}
          <span class="when">{formatDate(entry.modified)}</span>
          <span class="size">{entry.folder ? '' : formatSize(entry.size)}</span>
          <ItemActions rel={entry.rel} title={entry.name} locked={entry.locked} />
        </div>
      {/each}
    </div>
  {/if}
</div>

<style>
  .path {
    display: flex;
    align-items: center;
    gap: 4px;
    margin-bottom: 12px;
    padding: 6px 8px;
    border-radius: var(--radius-m);
    color: var(--text-3);
  }
  .crumb {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    height: 28px;
    padding: 0 8px;
    border: 0;
    border-radius: 7px;
    background: none;
    color: var(--text-2);
    font-weight: 550;
    cursor: pointer;
  }
  .crumb:hover {
    background: rgb(255 255 255 / 0.07);
    color: var(--text);
  }
  .crumb.here {
    color: var(--text);
  }
  .gap {
    flex: 1;
  }

  .open {
    display: flex;
    align-items: center;
    gap: 12px;
    flex: 1;
    min-width: 0;
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    text-align: left;
  }
  button.open {
    cursor: pointer;
  }
  button.open:hover .name {
    color: var(--accent);
  }
  .glyph {
    display: grid;
    place-items: center;
    flex: none;
    width: 30px;
    height: 30px;
    border-radius: 8px;
    background: rgb(255 255 255 / 0.05);
    color: var(--text-3);
  }
  .glyph.folder {
    background: color-mix(in oklab, var(--accent), transparent 86%);
    color: var(--accent);
  }
  .name {
    font-weight: 550;
  }
  .when,
  .size {
    flex: none;
    color: var(--text-3);
    font-size: 12.5px;
    font-variant-numeric: tabular-nums;
    text-align: right;
  }
  .when {
    width: 96px;
  }
  .size {
    width: 68px;
  }
  @container (max-width: 620px) {
    .when {
      display: none;
    }
  }
</style>
