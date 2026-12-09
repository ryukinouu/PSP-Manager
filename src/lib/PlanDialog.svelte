<script lang="ts">
  // The plan for what was dropped: what each thing is and where it will go, shown before
  // anything is copied. Each row can be sent somewhere else or left out, and a game that was
  // dropped with a patch for it can be patched on the way.
  import { count, formatSize } from './format.ts'
  import { app, setRecognise, startAdd } from './store.svelte.ts'
  import type { Decision, Fit, Kind, PatchChoice, Place, PlanItem, Style } from './types.ts'
  import Icon from './Icon.svelte'

  const ICONS: Record<Kind, string> = {
    game: 'gamepad',
    ps1: 'gamepad',
    psn: 'gamepad',
    'umd-video': 'film',
    homebrew: 'box',
    save: 'save',
    plugin: 'cable',
    music: 'music',
    picture: 'image',
    video: 'film',
    theme: 'palette',
    patch: 'patch',
    unknown: 'file',
  }
  const PLACES: { value: Place; name: string }[] = [
    { value: 'game', name: 'In games' },
    { value: 'everywhere', name: 'Everywhere' },
    { value: 'home', name: 'On the home screen' },
    { value: 'ps1', name: 'In PS1 games' },
  ]
  // Folders something can be copied into as it is.
  const FOLDERS: [string, string][] = [
    ['', 'The top of the memory stick'],
    ['ISO', 'ISO'],
    ['PSP/GAME', 'PSP/GAME'],
    ['PSP/SAVEDATA', 'PSP/SAVEDATA'],
    ['SEPLUGINS', 'SEPLUGINS'],
    ['MUSIC', 'MUSIC'],
    ['PICTURE', 'PICTURE'],
    ['VIDEO', 'VIDEO'],
    ['PSP/THEME', 'PSP/THEME'],
  ]
  const STYLES: { value: Style; name: string }[] = [
    { value: 'ark', name: 'ARK-4' },
    { value: 'classic', name: 'PRO, ME or LME' },
  ]
  const SKIP = 'skip'
  const AUTO = 'auto'
  const INTO = 'into:'
  const UNPATCHED = 'none'
  // What is said of a patch that is applied on the way, by how sure it is that it fits.
  const FITS: Record<Fit, string> = {
    fits: 'It fits this game.',
    untried: 'It is tried on the game once that is unpacked; if it does not fit, the game is not copied.',
    unchecked: 'Nothing in it says which game it is for, so make sure it is for this version.',
  }

  // What the user chose for the rows of the plans shown so far, by plan and row.
  let chosen = $state<Record<string, string>>({})
  let places = $state<Record<string, Place>>({})
  let patches = $state<Record<string, number | null>>({})
  let go: HTMLButtonElement | undefined = $state()

  const plan = $derived(app.plan)
  const key = (item: PlanItem) => `${plan?.id}/${item.id}`
  // A patch that fits no game here is not something the PSP uses: like what is not recognised,
  // it is copied only if the user chooses a folder for it.
  const recognised = (item: PlanItem) => item.kind !== 'unknown' && item.kind !== 'patch'

  /** Where a row goes: `auto` (where it belongs), `into:<folder>` (as it is) or `skip`. */
  function choice(item: PlanItem): string {
    if (item.problem) return SKIP
    return chosen[key(item)] ?? (item.skip ? SKIP : recognised(item) ? AUTO : INTO + item.folder)
  }

  /** The folders a row can be copied into as it is. */
  function folders(item: PlanItem): [string, string][] {
    if (!item.movable) return []
    const extra = [app.page === 'files' ? app.folder : '', recognised(item) ? '' : item.folder].filter(
      (folder, i, all) => folder !== '' && all.indexOf(folder) === i && !FOLDERS.some(([known]) => known === folder),
    )
    return [...FOLDERS, ...extra.map((folder): [string, string] => [folder, folder])]
  }

  /** The patch a game is patched with on its way, if any: only where it goes to its own place. */
  function patchOf(item: PlanItem): PatchChoice | null {
    if (choice(item) !== AUTO) return null
    const id = key(item) in patches ? patches[key(item)] : item.patch
    return item.patches.find((patch) => patch.id === id) ?? null
  }
  // A patched game has the size the patch gives it, and is a plain ISO whatever it was before:
  // it replaces the file of that name.
  const sizeOf = (item: PlanItem) => patchOf(item)?.size ?? item.size
  const replacesOf = (item: PlanItem) => {
    const patch = patchOf(item)
    return patch ? Number(patch.replaces) : item.replaces
  }

  const copied = $derived(plan?.items.filter((item) => choice(item) !== SKIP) ?? [])
  const size = $derived(copied.reduce((sum, item) => sum + sizeOf(item), 0))
  const short = $derived(plan && size > plan.free ? size - plan.free : 0)
  const replaced = $derived(copied.reduce((sum, item) => sum + replacesOf(item), 0))

  // A plugin is written into the plugin list of the PSP's custom firmware. Where the stick does
  // not show which one that is, the user says.
  let picked = $state<Style | null>(null)
  const style = $derived(picked ?? plan?.style ?? 'ark')
  const asks = $derived(Boolean(plan?.styleUnsure) && copied.some((item) => item.place !== null && choice(item) === AUTO))

  $effect(() => {
    if (plan) go?.focus()
  })

  function close() {
    app.plan = null
  }

  function start() {
    if (!plan) return
    const decisions: Decision[] = plan.items.map((item) => {
      const c = choice(item)
      return {
        id: item.id,
        skip: c === SKIP,
        folder: c.startsWith(INTO) ? c.slice(INTO.length) : null,
        place: item.place ? (places[key(item)] ?? item.place) : null,
        patch: patchOf(item)?.id ?? null,
      }
    })
    void startAdd(decisions, asks ? style : null)
  }
</script>

<svelte:window onkeydown={(e) => plan && e.key === 'Escape' && close()} />

{#if plan}
  <div class="backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && close()}>
    <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="plan-title">
      <header>
        <div>
          <h2 id="plan-title">Add to {app.stick?.name ?? 'the PSP'}</h2>
          <p>
            {#if plan.recognise}
              Here is what was found and where each thing goes. Nothing is copied until you say so.
            {:else}
              Recognising files is off, so these are copied as they are. Choose a folder for each.
            {/if}
          </p>
        </div>
        <button class="btn btn-quiet btn-icon" aria-label="Close" onclick={close}><Icon name="x" size={16} /></button>
      </header>

      <div class="items">
        {#each plan.items as item (item.id)}
          {@const c = choice(item)}
          {@const into = folders(item)}
          {@const patch = patchOf(item)}
          {@const replaces = replacesOf(item)}
          <div class="item" class:left={c === SKIP}>
            <span class="glyph" class:unknown={!recognised(item)}><Icon name={ICONS[item.kind]} size={18} stroke={1.8} /></span>
            <div class="about">
              <p class="name clip selectable" title={item.source}>{item.name}</p>
              <p class="sub clip">
                {item.what}{item.files > 0 ? ` · ${formatSize(sizeOf(item))}` : ''}{item.files > 1 ? ` · ${count(item.files, 'file')}` : ''}
              </p>
              {#if item.problem}
                <p class="line problem"><Icon name="warn" size={13} />{item.problem}</p>
              {:else if item.note}
                <p class="line" title={item.note}>{item.note}</p>
              {/if}
              {#if patch}
                <p class="line" class:patched={patch.fit === 'fits'} class:replace={patch.fit === 'unchecked'}>
                  <Icon name={patch.fit === 'unchecked' ? 'warn' : 'patch'} size={13} />Patched with {patch.name}. {FITS[patch.fit]}
                </p>
              {/if}
              {#if replaces > 0 && c !== SKIP}
                <p class="line replace">
                  <Icon name="warn" size={13} />Replaces {replaces === 1 && item.files <= 1 ? 'the one already on the PSP' : `${count(replaces, 'file')} already on the PSP`}
                </p>
              {/if}
            </div>
            {#if !recognised(item) && into.length === 0}
              <span class="out">Not copied</span>
            {:else}
            <Icon name="arrow-right" size={15} />
            <div class="where">
              <select
                class="choice"
                aria-label="Where {item.name} goes"
                disabled={item.problem !== null}
                value={c}
                onchange={(e) => (chosen[key(item)] = e.currentTarget.value)}
              >
                {#if recognised(item)}
                  <option value={AUTO}>{item.folder}</option>
                {/if}
                {#if into.length > 0}
                  <optgroup label={recognised(item) ? 'Or as it is, into' : 'Copy as it is, into'}>
                    {#each into as [folder, name] (folder)}
                      <option value={INTO + folder}>{name}</option>
                    {/each}
                  </optgroup>
                {/if}
                <option value={SKIP}>Do not copy</option>
              </select>
              {#if item.patches.length > 0 && c === AUTO}
                <select
                  class="choice"
                  aria-label="Patch for {item.name}"
                  title={patch?.name}
                  value={patch ? String(patch.id) : UNPATCHED}
                  onchange={(e) => (patches[key(item)] = e.currentTarget.value === UNPATCHED ? null : Number(e.currentTarget.value))}
                >
                  <option value={UNPATCHED}>No patch</option>
                  {#each item.patches as offered (offered.id)}
                    <option value={String(offered.id)}>Patch: {offered.name}</option>
                  {/each}
                </select>
              {/if}
              {#if item.place && c === AUTO}
                <select
                  class="choice"
                  aria-label="Where {item.name} runs"
                  value={places[key(item)] ?? item.place}
                  onchange={(e) => (places[key(item)] = e.currentTarget.value as Place)}
                >
                  {#each PLACES as place (place.value)}
                    <option value={place.value}>Runs: {place.name.toLowerCase()}</option>
                  {/each}
                </select>
              {/if}
            </div>
            {/if}
          </div>
        {/each}
      </div>

      {#if asks}
        <div class="firmware">
          <p><Icon name="info" size={15} />Which custom firmware is on this PSP? The plugin is added to its plugin list.</p>
          <div class="styles" role="radiogroup" aria-label="Custom firmware">
            {#each STYLES as s (s.value)}
              <button class="style" role="radio" aria-checked={style === s.value} onclick={() => (picked = s.value)}>{s.name}</button>
            {/each}
          </div>
        </div>
      {/if}

      <footer>
        <label class="recognise">
          <button class="switch" role="switch" aria-checked={app.recognise} aria-label="Recognise files" disabled={app.planning} onclick={() => setRecognise(!app.recognise)}></button>
          <span>Recognise files</span>
        </label>
        <p class="sum" class:short={short > 0}>
          {#if short > 0}
            Not enough room: {formatSize(short)} too much
          {:else if copied.length > 0}
            {formatSize(size)} of {formatSize(plan.free)} free{replaced > 0 ? ` · replaces ${count(replaced, 'file')}` : ''}
          {/if}
        </p>
        <button class="btn btn-ghost" onclick={close}>Cancel</button>
        <button class="btn btn-primary" bind:this={go} disabled={copied.length === 0 || short > 0 || app.planning} onclick={start}>
          {copied.length === 0 ? 'Nothing to copy' : `Copy ${count(copied.length, 'thing')}`}
        </button>
      </footer>
    </div>
  </div>
{:else if app.planning}
  <div class="backdrop">
    <p class="looking" role="status"><Icon name="refresh" size={16} spin />Looking at what you dropped…</p>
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
    width: min(780px, calc(100vw - 48px));
    max-height: calc(100vh - 64px);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-l);
    background: var(--ink-3);
    box-shadow: var(--shadow-pop);
    animation: rise 0.16s ease-out;
  }
  header {
    display: flex;
    align-items: flex-start;
    gap: 16px;
    padding: 20px 14px 14px 22px;
  }
  header > div {
    flex: 1;
    min-width: 0;
  }
  header h2 {
    font-size: 18px;
  }
  header p {
    margin-top: 4px;
    color: var(--text-2);
  }

  .items {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    border-block: 1px solid var(--line);
    background: var(--ink-2);
  }
  .item {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 12px 22px;
    color: var(--text-3);
  }
  .item + .item {
    border-top: 1px solid var(--line);
  }
  .glyph {
    display: grid;
    place-items: center;
    flex: none;
    width: 36px;
    height: 36px;
    border-radius: 10px;
    background: color-mix(in oklab, var(--accent), transparent 86%);
    color: var(--accent);
  }
  .glyph.unknown,
  .left .glyph {
    background: rgb(255 255 255 / 0.05);
    color: var(--text-3);
  }
  .about {
    flex: 1;
    min-width: 0;
    line-height: 1.4;
  }
  .name {
    color: var(--text);
    font-weight: 650;
  }
  .left .name {
    color: var(--text-3);
  }
  .sub {
    font-size: 12.5px;
  }
  .line {
    display: flex;
    align-items: baseline;
    gap: 6px;
    margin-top: 2px;
    font-size: 12.5px;
    overflow-wrap: anywhere;
  }
  .problem {
    color: var(--danger);
  }
  .replace {
    color: var(--warn);
  }
  .patched {
    color: var(--accent);
  }
  .where {
    display: grid;
    flex: none;
    gap: 6px;
    width: 216px;
  }
  .where select {
    width: 100%;
  }
  .out {
    flex: none;
    width: 216px;
    padding-left: 9px;
    font-size: 13px;
  }

  .firmware {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 10px 22px;
    border-bottom: 1px solid var(--line);
    color: var(--text-2);
    font-size: 13px;
  }
  .firmware p {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: 1;
  }
  .styles {
    display: flex;
    flex: none;
    gap: 6px;
  }
  .style {
    height: 30px;
    padding: 0 12px;
    border: 1px solid var(--line-2);
    border-radius: 8px;
    background: rgb(255 255 255 / 0.03);
    color: var(--text-2);
    font-size: 13px;
    font-weight: 600;
    cursor: pointer;
  }
  .style[aria-checked='true'] {
    border-color: var(--accent);
    background: color-mix(in oklab, var(--accent), transparent 90%);
    color: var(--text);
  }

  footer {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 14px 22px;
  }
  .recognise {
    display: flex;
    align-items: center;
    gap: 9px;
    color: var(--text-2);
    font-size: 13px;
  }
  .sum {
    flex: 1;
    color: var(--text-3);
    font-size: 12.5px;
    text-align: right;
  }
  .sum.short {
    color: var(--danger);
  }

  .looking {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 14px 20px;
    border: 1px solid var(--line-2);
    border-radius: var(--radius-m);
    background: var(--ink-3);
    box-shadow: var(--shadow-pop);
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
