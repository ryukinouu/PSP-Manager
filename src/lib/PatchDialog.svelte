<script lang="ts">
  // The patch chosen for a game that is on the PSP: whether it fits the game, what the patched
  // game will be called and how large it is, shown before anything is written. The patched
  // game is a new file; the game it is made from stays unless the user asks otherwise.
  import { baseName, formatSize } from './format.ts'
  import { app, startPatch } from './store.svelte.ts'
  import type { PatchOffer, PatchPlan } from './types.ts'
  import Icon from './Icon.svelte'

  // What the user chose in the plans shown so far, by plan.
  let chosen = $state<Record<number, number>>({})
  let replace = $state<Record<number, boolean>>({})
  let go: HTMLButtonElement | undefined = $state()

  const plan = $derived(app.patching)

  /** The patch shown first: one that fits, before one that may, before one that does not. */
  function first(plan: PatchPlan): PatchOffer {
    return plan.patches.find((p) => p.problem === null && p.fit === 'fits') ?? plan.patches.find((p) => p.problem === null) ?? plan.patches[0]
  }

  const patch = $derived(plan ? (plan.patches.find((p) => p.id === chosen[plan.id]) ?? first(plan)) : null)
  // Only a patch that was seen to fit may take the game's place: with any other, a wrong
  // patch could leave no game at all.
  const fits = $derived(patch?.fit === 'fits')
  const replacing = $derived(Boolean(plan && fits && replace[plan.id]))
  const game = $derived(plan ? baseName(plan.rel) : '')
  const result = $derived(plan ? (replacing ? plan.instead : plan.beside) : '')
  const short = $derived(plan && patch && patch.size > plan.free ? patch.size - plan.free : 0)
  const ready = $derived(Boolean(patch && patch.problem === null && short === 0))

  $effect(() => {
    if (plan) go?.focus()
  })

  function close() {
    app.patching = null
  }
</script>

<svelte:window onkeydown={(e) => plan && e.key === 'Escape' && close()} />

{#if plan && patch}
  <div class="backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && close()}>
    <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="patch-title">
      <header>
        <div>
          <h2 id="patch-title">Patch {plan.title}</h2>
          <p>The patched game is written to the PSP as a new file. Nothing is changed until you say so.</p>
        </div>
        <button class="btn btn-quiet btn-icon" aria-label="Close" onclick={close}><Icon name="x" size={16} /></button>
      </header>

      <div class="steps">
        <div class="step">
          <span class="glyph" class:off={patch.problem !== null}><Icon name="patch" size={18} stroke={1.8} /></span>
          <div class="about">
            {#if plan.patches.length > 1}
              <select class="choice" aria-label="Which patch" value={String(patch.id)} onchange={(e) => (chosen[plan.id] = Number(e.currentTarget.value))}>
                {#each plan.patches as offered (offered.id)}
                  <option value={String(offered.id)}>{offered.name}</option>
                {/each}
              </select>
            {:else}
              <p class="name clip selectable" title={patch.name}>{patch.name}</p>
            {/if}
            {#if patch.problem !== null}
              <p class="line problem"><Icon name="warn" size={13} />{patch.problem}</p>
            {:else if fits}
              <p class="line fits"><Icon name="check" size={13} />It fits this game.</p>
            {:else if patch.fit === 'untried'}
              <p class="line">
                <Icon name="info" size={13} />It can only be tried on the game once it is unpacked from its archive. If it is seen not to fit then, nothing is
                written.
              </p>
            {:else}
              <p class="line unsure">
                <Icon name="warn" size={13} />Nothing in this patch says which game it is for. Use it only if it was made for this version of the game.
              </p>
            {/if}
          </div>
        </div>

        {#if patch.problem === null}
          <div class="step">
            <span class="glyph"><Icon name="gamepad" size={18} stroke={1.8} /></span>
            <div class="about">
              <p class="name clip selectable" title={result}>{result}</p>
              <p class="line">The patched game · {formatSize(patch.size)}</p>
            </div>
          </div>

          <div class="step keep">
            <button
              class="switch"
              role="switch"
              aria-checked={replacing}
              aria-label="Delete the unpatched game afterwards"
              disabled={!fits}
              onclick={() => (replace[plan.id] = !replacing)}
            ></button>
            <div class="about">
              <p class="name">Delete the unpatched game afterwards</p>
              <p class="line">
                {#if !fits}
                  Not offered for this patch: {game} stays, in case the patch is not the right one.
                {:else if replacing}
                  {game} is deleted once the patched game is complete. Until then both need room on the PSP.
                {:else}
                  {game} stays as it is, so you can go back to it.
                {/if}
              </p>
            </div>
          </div>
        {/if}
      </div>

      <footer>
        <p class="sum" class:short={short > 0}>
          {#if patch.problem !== null}
            This patch cannot be applied to this game
          {:else if short > 0}
            Not enough room: {formatSize(short)} too much
          {:else}
            {formatSize(patch.size)} of {formatSize(plan.free)} free
          {/if}
        </p>
        <button class="btn btn-ghost" onclick={close}>Cancel</button>
        <button class="btn btn-primary" bind:this={go} disabled={!ready} onclick={() => startPatch(patch.id, replacing)}>Patch</button>
      </footer>
    </div>
  </div>
{:else if app.patchPlanning}
  <div class="backdrop">
    <p class="looking" role="status"><Icon name="refresh" size={16} spin />Trying the patch on the game…</p>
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
    overflow-wrap: anywhere;
  }
  header p {
    margin-top: 4px;
    color: var(--text-2);
  }

  .steps {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    border-block: 1px solid var(--line);
    background: var(--ink-2);
  }
  .step {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 12px 22px;
    color: var(--text-3);
  }
  .step + .step {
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
  .glyph.off {
    background: rgb(255 255 255 / 0.05);
    color: var(--text-3);
  }
  /* The switch takes the glyph's column, so the three rows line up. */
  .keep .switch {
    margin-right: -2px;
  }
  .about {
    flex: 1;
    min-width: 0;
    line-height: 1.4;
  }
  .about select {
    width: 100%;
  }
  .name {
    color: var(--text);
    font-weight: 650;
  }
  .line {
    display: flex;
    align-items: flex-start;
    gap: 6px;
    margin-top: 2px;
    font-size: 12.5px;
    overflow-wrap: anywhere;
  }
  .line :global(svg) {
    margin-top: 2px;
  }
  .problem {
    color: var(--danger);
  }
  .unsure {
    color: var(--warn);
  }
  .fits {
    color: var(--ok);
  }

  footer {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 14px 22px;
  }
  .sum {
    flex: 1;
    color: var(--text-3);
    font-size: 12.5px;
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
