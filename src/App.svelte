<script lang="ts">
  // The window: the sidebar, the page it shows, and what floats above them (the plan for a
  // drop, the patch for a game, the copy or check in progress, what a check found, messages,
  // the confirmation dialog).
  import { onMount } from 'svelte'
  import { app, start } from './lib/store.svelte.ts'
  import Sidebar from './lib/Sidebar.svelte'
  import Welcome from './lib/Welcome.svelte'
  import Overview from './lib/Overview.svelte'
  import ItemsPage from './lib/ItemsPage.svelte'
  import PluginsPage from './lib/PluginsPage.svelte'
  import FilesPage from './lib/FilesPage.svelte'
  import SettingsPage from './lib/SettingsPage.svelte'
  import PlanDialog from './lib/PlanDialog.svelte'
  import PatchDialog from './lib/PatchDialog.svelte'
  import TransferBar from './lib/TransferBar.svelte'
  import CheckDialog from './lib/CheckDialog.svelte'
  import DropOverlay from './lib/DropOverlay.svelte'
  import Toasts from './lib/Toasts.svelte'
  import ConfirmDialog from './lib/ConfirmDialog.svelte'
  import Icon from './lib/Icon.svelte'

  let main: HTMLElement | undefined = $state()

  onMount(start)

  // A new page, another stick or another folder starts at its top.
  $effect(() => {
    void [app.page, app.stick?.root, app.folder]
    main?.scrollTo(0, 0)
  })

  // The browser's own answer to a dropped file is to open it in place of the app.
  const refuse = (e: DragEvent) => e.preventDefault()
</script>

<svelte:window ondragover={refuse} ondrop={refuse} />

<div class="shell">
  <Sidebar />
  <main bind:this={main}>
    {#if !app.ready}
      <p class="loading">Loading…</p>
    {:else if app.page === 'settings'}
      <SettingsPage />
    {:else if !app.stick}
      <Welcome />
    {:else if !app.library}
      <p class="loading"><Icon name="refresh" size={15} spin />Reading {app.stick.name}…</p>
    {:else}
      {#key app.page}
        {#if app.page === 'overview'}
          <Overview />
        {:else if app.page === 'plugins'}
          <PluginsPage />
        {:else if app.page === 'files'}
          <FilesPage />
        {:else}
          <ItemsPage section={app.page} />
        {/if}
      {/key}
    {/if}
  </main>
</div>

<TransferBar />
<PlanDialog />
<PatchDialog />
<CheckDialog />
<DropOverlay />
<Toasts />
<ConfirmDialog />

<style>
  /* The sidebar is the window's own colour, the same as its title bar; the page is a sheet
     laid on it. */
  .shell {
    display: grid;
    grid-template-columns: 224px minmax(0, 1fr);
    height: 100vh;
    background: var(--ink-0);
  }
  /* A container, so pages can lay themselves out by the room they have, not the window's. */
  main {
    container-type: inline-size;
    overflow-y: auto;
    border-top: 1px solid var(--line);
    border-left: 1px solid var(--line);
    border-top-left-radius: 14px;
    background: var(--ink-1);
  }
  .loading {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 34px 32px;
    color: var(--text-3);
  }
</style>
