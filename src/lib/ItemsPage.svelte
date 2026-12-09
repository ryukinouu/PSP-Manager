<script lang="ts">
  // One kind of thing on the stick: games, homebrew and saves as cards with their pictures,
  // photos as a wall of thumbnails, music, videos and themes as a list.
  import { count, formatDate, formatSize, matches, patchable } from './format.ts'
  import { app, itemsOf, pickAndAdd } from './store.svelte.ts'
  import type { Item, Section } from './types.ts'
  import Art from './Art.svelte'
  import Icon from './Icon.svelte'
  import ItemActions from './ItemActions.svelte'

  let { section }: { section: Section } = $props()

  interface About {
    title: string
    one: string
    many: string
    icon: string
    look: 'cards' | 'wall' | 'list'
    /** What to drop to get some, for the empty page. */
    hint: string
  }
  const ABOUT: Record<Section, About> = {
    games: { title: 'Games', one: 'game', many: 'games', icon: 'gamepad', look: 'cards', hint: 'Drop ISO or CSO files, PS1 games (EBOOT.PBP), or the zip or 7z files that hold them.' },
    homebrew: { title: 'Homebrew', one: 'app', many: 'apps', icon: 'box', look: 'cards', hint: 'Drop a homebrew folder (the one with EBOOT.PBP in it), or its zip or 7z.' },
    saves: { title: 'Saves', one: 'save', many: 'saves', icon: 'save', look: 'cards', hint: 'Drop save folders such as ULUS10041DATA00, or a zip or 7z of them.' },
    music: { title: 'Music', one: 'song', many: 'songs', icon: 'music', look: 'list', hint: 'Drop MP3, AAC or WMA files, or a folder of them for an album.' },
    pictures: { title: 'Pictures', one: 'picture', many: 'pictures', icon: 'image', look: 'wall', hint: 'Drop JPEG, PNG, GIF or BMP files, or a folder of them.' },
    videos: { title: 'Videos', one: 'video', many: 'videos', icon: 'film', look: 'list', hint: 'Drop MP4 or AVI files the PSP can play.' },
    themes: { title: 'Themes', one: 'theme', many: 'themes', icon: 'palette', look: 'list', hint: 'Drop PTF or CTF theme files.' },
  }

  let query = $state('')

  const about = $derived(ABOUT[section])
  const all = $derived(itemsOf(section))
  const shown = $derived(all.filter((item) => matches(query, item.title, item.detail, item.tag)))
  const total = $derived(all.reduce((sum, item) => sum + item.size, 0))

  // Lists are grouped by folder (an album, a film's folder), in the order they come in.
  const groups = $derived.by(() => {
    const found: { name: string; items: Item[] }[] = []
    for (const item of shown) {
      const last = found[found.length - 1]
      if (last && last.name === item.detail) last.items.push(item)
      else found.push({ name: item.detail, items: [item] })
    }
    return found
  })
</script>

<div class="page">
  <header class="page-head">
    <div>
      <h1 class="page-title">{about.title}</h1>
      <p class="page-sub">
        {#if all.length > 0}{count(all.length, about.one, about.many)} · {formatSize(total)}{:else}Nothing here yet{/if}
      </p>
    </div>
    {#if all.length > 0}
      <label class="field">
        <Icon name="search" size={15} />
        <input type="search" placeholder="Filter" aria-label="Filter {about.title}" bind:value={query} />
      </label>
    {/if}
    <button class="btn btn-ghost" disabled={app.planning} onclick={() => pickAndAdd(false)}><Icon name="plus" size={16} />Add</button>
  </header>

  {#if all.length === 0}
    <div class="empty">
      <Icon name={about.icon} size={30} stroke={1.5} />
      <strong>No {about.many} on this PSP</strong>
      <span>{about.hint}</span>
    </div>
  {:else if shown.length === 0}
    <div class="empty">
      <Icon name="search" size={28} stroke={1.5} />
      <strong>Nothing matches “{query}”</strong>
      <button class="btn btn-ghost btn-s" onclick={() => (query = '')}>Clear the filter</button>
    </div>
  {:else if about.look === 'cards'}
    <div class="cards">
      {#each shown as item (item.rel)}
        <article class="card surface" class:locked={item.locked}>
          <div class="picture"><Art rel={item.rel} version={item.modified} has={item.icon} glyph={about.icon} /></div>
          <div class="text">
            <h2 class="clip selectable" title={item.title}>{item.title}</h2>
            <p class="clip detail" title={item.detail}>{item.detail}</p>
          </div>
          <div class="foot">
            {#if item.tag}<span class="tag">{item.tag}</span>{/if}
            <span class="size">{formatSize(item.size)}</span>
            <span class="gap"></span>
            <ItemActions rel={item.rel} title={item.title} locked={item.locked} patchable={section === 'games' && patchable(item.rel, item.tag)} />
          </div>
        </article>
      {/each}
    </div>
  {:else if about.look === 'wall'}
    {#each groups as group (group.name)}
      {#if group.name}<h2 class="section-title">{group.name}</h2>{/if}
      <div class="wall">
        {#each group.items as item (item.rel)}
          <figure class="shot surface">
            <div class="picture"><Art rel={item.rel} version={item.modified} has={item.icon} glyph={about.icon} cover /></div>
            <figcaption>
              <span class="clip" title={item.title}>{item.title}</span>
              <ItemActions rel={item.rel} title={item.title} />
            </figcaption>
          </figure>
        {/each}
      </div>
    {/each}
  {:else}
    {#each groups as group (group.name)}
      {#if group.name}<h2 class="section-title">{group.name}</h2>{/if}
      <div class="rows surface">
        {#each group.items as item (item.rel)}
          <div class="row">
            <span class="glyph"><Icon name={about.icon} size={17} /></span>
            <span class="clip title selectable" title={item.title}>{item.title}</span>
            {#if item.tag}<span class="tag">{item.tag}</span>{/if}
            <span class="when">{formatDate(item.modified)}</span>
            <span class="size">{formatSize(item.size)}</span>
            <ItemActions rel={item.rel} title={item.title} />
          </div>
        {/each}
      </div>
    {/each}
  {/if}
</div>

<style>
  .cards {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(212px, 1fr));
    gap: 14px;
  }
  .card {
    display: flex;
    flex-direction: column;
    overflow: hidden;
    transition:
      border-color 0.15s,
      transform 0.15s;
  }
  .card:hover {
    border-color: var(--line-2);
    transform: translateY(-1px);
  }
  /* A PSP icon is 144 by 80. */
  .card .picture {
    aspect-ratio: 144 / 80;
    border-bottom: 1px solid var(--line);
  }
  .text {
    padding: 11px 14px 0;
  }
  h2 {
    font-family: var(--font);
    font-size: 14px;
    font-weight: 650;
    letter-spacing: 0;
  }
  .detail {
    color: var(--text-3);
    font-size: 12.5px;
  }
  .foot {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 8px 8px 14px;
  }
  .gap {
    flex: 1;
  }
  .tag {
    flex: none;
    padding: 0 6px;
    border: 1px solid var(--line-2);
    border-radius: 5px;
    color: var(--text-2);
    font-size: 10.5px;
    font-weight: 700;
    letter-spacing: 0.05em;
    line-height: 17px;
  }
  /* With four actions on a narrow card, the size gives way first. */
  .foot .size {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
  }
  .size,
  .when {
    flex: none;
    color: var(--text-3);
    font-size: 12.5px;
    font-variant-numeric: tabular-nums;
  }
  .card.locked .tag {
    border-color: color-mix(in oklab, var(--warn), transparent 55%);
    color: var(--warn);
  }

  .wall + .wall,
  .rows + .rows {
    margin-top: 12px;
  }
  .wall {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(168px, 1fr));
    gap: 12px;
  }
  .shot {
    margin: 0;
    overflow: hidden;
  }
  .shot .picture {
    aspect-ratio: 480 / 272;
    border-bottom: 1px solid var(--line);
  }
  figcaption {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 4px 4px 12px;
    color: var(--text-2);
    font-size: 12.5px;
  }
  figcaption .clip {
    flex: 1;
  }

  .row .glyph {
    display: grid;
    place-items: center;
    flex: none;
    width: 30px;
    height: 30px;
    border-radius: 8px;
    background: rgb(255 255 255 / 0.05);
    color: var(--text-2);
  }
  .row .title {
    flex: 1;
    font-weight: 550;
  }
  .row .when {
    width: 96px;
    text-align: right;
  }
  .row .size {
    width: 68px;
    text-align: right;
  }
  @container (max-width: 620px) {
    .row .when {
      display: none;
    }
  }
</style>
