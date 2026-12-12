<script lang="ts">
  // The first page: how full the stick is and with what, where to drop things, a way into each
  // kind of content, and the stick itself: ARK-4's list of games when it needs a repair, and a
  // check of the stick.
  import { checkTime, count, formatSize, listNames, percent, verdict } from './format.ts'
  import { app, checkStick, go, pickAndAdd, refresh, repairIsoCache } from './store.svelte.ts'
  import type { Item, Page } from './types.ts'
  import Icon from './Icon.svelte'

  const stick = $derived(app.stick!)
  const lib = $derived(app.library!)

  const sum = (items: Item[]) => items.reduce((total, item) => total + item.size, 0)

  // What takes the room, largest kinds first; "Other" is what the stick holds besides.
  const parts = $derived.by(() => {
    const plugins = lib.plugins.entries.reduce((t, e) => t + e.size, 0) + lib.plugins.unlisted.reduce((t, u) => t + u.size, 0)
    const known = [
      { name: 'Games', size: sum(lib.games), colour: 'var(--accent)' },
      { name: 'Homebrew', size: sum(lib.homebrew), colour: 'var(--teal)' },
      { name: 'Saves', size: sum(lib.saves), colour: 'var(--violet-light)' },
      { name: 'Media', size: sum(lib.music) + sum(lib.pictures) + sum(lib.videos) + sum(lib.themes), colour: 'var(--blue)' },
      { name: 'Plugins', size: plugins, colour: 'var(--warn)' },
    ]
    const used = Math.max(0, stick.total - stick.free)
    const other = Math.max(0, used - known.reduce((t, p) => t + p.size, 0))
    const rest = stick.folder ? 'The rest of this disk' : 'Other'
    return [...known, { name: rest, size: other, colour: 'var(--text-3)' }].filter((p) => p.size > 0)
  })
  const used = $derived(Math.max(0, stick.total - stick.free))

  const tiles = $derived<{ page: Page; name: string; icon: string; n: number; one: string; many: string; size: number | null }[]>([
    { page: 'games', name: 'Games', icon: 'gamepad', n: lib.games.length, one: 'game', many: 'games', size: sum(lib.games) },
    { page: 'homebrew', name: 'Homebrew', icon: 'box', n: lib.homebrew.length, one: 'app', many: 'apps', size: sum(lib.homebrew) },
    { page: 'saves', name: 'Saves', icon: 'save', n: lib.saves.length, one: 'save', many: 'saves', size: sum(lib.saves) },
    {
      page: 'plugins',
      name: 'Plugins',
      icon: 'cable',
      n: lib.plugins.entries.length + lib.plugins.unlisted.length,
      one: 'plugin',
      many: 'plugins',
      size: null,
    },
    { page: 'music', name: 'Music', icon: 'music', n: lib.music.length, one: 'song', many: 'songs', size: sum(lib.music) },
    { page: 'pictures', name: 'Pictures', icon: 'image', n: lib.pictures.length, one: 'picture', many: 'pictures', size: sum(lib.pictures) },
    { page: 'videos', name: 'Videos', icon: 'film', n: lib.videos.length, one: 'video', many: 'videos', size: sum(lib.videos) },
    { page: 'themes', name: 'Themes', icon: 'palette', n: lib.themes.length, one: 'theme', many: 'themes', size: sum(lib.themes) },
  ])
  const pluginsOn = $derived(lib.plugins.entries.filter((e) => e.enabled).length)

  // A copy or a check is running: the stick is left alone until it ends.
  const busy = $derived(app.checking !== null || app.transfer?.state === 'running')
  const last = $derived(app.lastCheck?.root === stick.root ? app.lastCheck.report : null)
  const found = $derived(last ? verdict(last) : null)
  const QUICK = 512 * 1024 * 1024
</script>

<div class="page">
  <header class="page-head">
    <div>
      <h1 class="page-title clip">{stick.name}</h1>
      <p class="page-sub clip">{stick.folder ? 'A folder used as a memory stick' : 'Memory stick'} · {stick.place}</p>
    </div>
    <button class="btn btn-ghost" disabled={app.loading} onclick={refresh}>
      <Icon name="refresh" size={15} spin={app.loading} />Refresh
    </button>
  </header>

  {#if app.isoCache}
    <section class="notice surface" aria-labelledby="isocache-title">
      <span class="mark"><Icon name="warn" size={21} stroke={1.8} /></span>
      <div class="words">
        <h2 id="isocache-title">ARK-4's list of games needs a repair</h2>
        <p>
          ARK-4 stores wrong values for {app.isoCache.games.length === 1 ? 'one game' : count(app.isoCache.games.length, 'game')} in its list
          of games ({listNames(app.isoCache.games)}); this can stop them from starting. Repair sets those values right and changes nothing
          else. The list as it was is kept beside it.
        </p>
      </div>
      <div class="buttons">
        <button class="btn btn-primary" disabled={app.repairing || busy} onclick={repairIsoCache}>
          <Icon name="check" size={15} />Repair
        </button>
      </div>
    </section>
  {/if}

  {#if stick.total > 0}
    <section class="storage surface" aria-label="Storage">
      <div class="numbers">
        <p><strong>{formatSize(stick.free)}</strong> free</p>
        <p class="muted">{formatSize(used)} used of {formatSize(stick.total)}</p>
      </div>
      <div class="bar">
        {#each parts as part (part.name)}
          <span style:width="{percent(part.size, stick.total)}%" style:background={part.colour} title="{part.name}: {formatSize(part.size)}"></span>
        {/each}
      </div>
      <ul class="legend">
        {#each parts as part (part.name)}
          <li><i style:background={part.colour}></i>{part.name}<span>{formatSize(part.size)}</span></li>
        {/each}
      </ul>
    </section>
  {/if}

  <section class="drop surface">
    <span class="mark"><Icon name="download" size={22} stroke={1.8} /></span>
    <div class="words">
      <h2>Drop files anywhere in this window</h2>
      <p>
        {#if app.recognise}
          Games, saves, plugins, homebrew, music, pictures, videos, or a zip or 7z of them. Each goes where the PSP looks for it, and
          you see the plan before anything is copied. Drop a patch with its game to patch it on the way.
        {:else}
          Recognising files is off: what you drop is copied as it is, into the folder you choose.
        {/if}
      </p>
    </div>
    <div class="buttons">
      <button class="btn btn-primary" disabled={app.planning} onclick={() => pickAndAdd(false)}><Icon name="file" size={15} />Add files</button>
      <button class="btn btn-ghost" disabled={app.planning} onclick={() => pickAndAdd(true)}><Icon name="folder" size={15} />Add folders</button>
    </div>
  </section>

  <h2 class="section-title">On this PSP</h2>
  <div class="tiles">
    {#each tiles as tile (tile.page)}
      <button class="tile surface" class:none={tile.n === 0} onclick={() => go(tile.page)}>
        <span class="glyph"><Icon name={tile.icon} size={19} stroke={1.8} /></span>
        <span class="about">
          <span class="name">{tile.name}</span>
          <span class="sub">
            {#if tile.n === 0}
              None yet
            {:else if tile.page === 'plugins'}
              {count(tile.n, tile.one, tile.many)} · {pluginsOn} on
            {:else}
              {count(tile.n, tile.one, tile.many)} · {formatSize(tile.size ?? 0)}
            {/if}
          </span>
        </span>
        <Icon name="chevron-right" size={16} />
      </button>
    {/each}
  </div>

  <h2 class="section-title">The memory stick itself</h2>
  <section class="health surface" aria-labelledby="health-title">
    <span class="mark"><Icon name="card" size={21} stroke={1.8} /></span>
    <div class="words">
      <h2 id="health-title">Check the memory stick</h2>
      <p>
        A failing memory stick gives back different data when the same file is read twice, and games on it crash or refuse to start. The
        check reads what is on it twice and compares; it writes nothing.
      </p>
      {#if !stick.folder && used > 0 && !app.checking}
        <p class="hint">
          Quick check: {formatSize(Math.min(used, QUICK))}, {checkTime(Math.min(used, QUICK))} through the PSP's cable. Full check: all {formatSize(used)},
          {checkTime(used)}.
        </p>
      {/if}
      {#if app.checking}
        <p class="last">Checking… {Math.floor(percent(app.checking.done, app.checking.total))}%</p>
      {:else if last && found}
        <p class="last {found.tone}">
          Last check: <strong>{found.title}</strong>
          {#if found.tone !== 'none'}in {formatSize(last.compared)}{last.stopped ? ', stopped before the end' : ''}{/if}
          · <button class="link" onclick={() => (app.checkReport = last)}>See what it found</button>
        </p>
      {/if}
    </div>
    <div class="buttons">
      <button class="btn btn-primary" disabled={busy} onclick={() => checkStick(false)}><Icon name="card" size={15} />Quick check</button>
      <button class="btn btn-ghost" disabled={busy} onclick={() => checkStick(true)}>Full check</button>
    </div>
  </section>
</div>

<style>
  .storage {
    padding: 18px 20px;
  }
  .numbers {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 12px;
  }
  .numbers strong {
    font-family: var(--font-display);
    font-size: 24px;
    font-weight: 650;
    letter-spacing: -0.015em;
  }
  .bar {
    display: flex;
    gap: 2px;
    height: 10px;
    margin: 12px 0;
    overflow: hidden;
    border-radius: 999px;
    background: rgb(255 255 255 / 0.07);
  }
  .bar span {
    min-width: 3px;
    height: 100%;
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 20px;
    margin: 0;
    padding: 0;
    color: var(--text-2);
    font-size: 12.5px;
    list-style: none;
  }
  .legend li {
    display: flex;
    align-items: center;
    gap: 7px;
  }
  .legend i {
    width: 8px;
    height: 8px;
    border-radius: 3px;
  }
  .legend span {
    color: var(--text-3);
    font-variant-numeric: tabular-nums;
  }

  /* Where things are dropped: the app's colour, faintly. */
  .drop {
    display: flex;
    align-items: center;
    gap: 16px;
    margin-top: 14px;
    padding: 18px 20px;
    border-style: dashed;
    border-color: color-mix(in oklab, var(--accent), transparent 62%);
    background: linear-gradient(120deg, color-mix(in oklab, var(--accent), transparent 92%), transparent 70%), var(--ink-2);
  }
  .mark {
    display: grid;
    place-items: center;
    flex: none;
    width: 46px;
    height: 46px;
    border-radius: 13px;
    background: color-mix(in oklab, var(--accent), transparent 84%);
    color: var(--accent);
  }
  .words {
    flex: 1;
    min-width: 0;
  }
  .words h2 {
    font-size: 16px;
  }
  .words p {
    margin-top: 3px;
    color: var(--text-2);
    line-height: 1.5;
  }
  .buttons {
    display: flex;
    flex: none;
    gap: 8px;
  }
  @container (max-width: 760px) {
    .drop,
    .notice,
    .health {
      flex-wrap: wrap;
    }
    .words {
      flex-basis: 60%;
    }
  }

  /* ARK-4's list of games needs a repair: shown only then, at the top, in the warning colour. */
  .notice {
    display: flex;
    align-items: center;
    gap: 16px;
    margin-bottom: 14px;
    padding: 16px 20px;
    border-color: color-mix(in oklab, var(--warn), transparent 55%);
    background: linear-gradient(120deg, color-mix(in oklab, var(--warn), transparent 90%), transparent 70%), var(--ink-2);
  }
  .notice .mark {
    background: color-mix(in oklab, var(--warn), transparent 84%);
    color: var(--warn);
  }

  .health {
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 18px 20px;
  }
  .health .mark {
    background: rgb(255 255 255 / 0.06);
    color: var(--text-2);
  }
  .hint,
  .last {
    color: var(--text-2);
    font-size: 12.5px;
  }
  .hint {
    color: var(--text-3);
  }
  .last.bad strong {
    color: var(--danger);
  }
  .last.warn strong {
    color: var(--warn);
  }
  .last.good strong {
    color: var(--ok);
  }
  .link {
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent);
    font: inherit;
    cursor: pointer;
  }
  .link:hover {
    text-decoration: underline;
  }

  .tiles {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(232px, 1fr));
    gap: 12px;
  }
  .tile {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 13px 12px 13px 14px;
    color: var(--text-3);
    text-align: left;
    cursor: pointer;
    transition:
      border-color 0.15s,
      transform 0.15s;
  }
  .tile:hover {
    border-color: var(--line-2);
    transform: translateY(-1px);
  }
  .glyph {
    display: grid;
    place-items: center;
    flex: none;
    width: 38px;
    height: 38px;
    border-radius: 11px;
    background: color-mix(in oklab, var(--accent), transparent 86%);
    color: var(--accent);
  }
  .tile.none .glyph {
    background: rgb(255 255 255 / 0.05);
    color: var(--text-3);
  }
  .about {
    display: grid;
    flex: 1;
    min-width: 0;
    line-height: 1.35;
  }
  .name {
    color: var(--text);
    font-weight: 650;
  }
  .sub {
    font-size: 12.5px;
  }
</style>
