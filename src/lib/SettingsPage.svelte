<script lang="ts">
  // The settings: whether dropped files are recognised, and the folders used as memory sticks.
  import { app, forgetFolder, select, setRecognise, useFolder } from './store.svelte.ts'
  import AppIcon from './AppIcon.svelte'
  import Icon from './Icon.svelte'
</script>

<div class="page">
  <header class="page-head">
    <div>
      <h1 class="page-title">Settings</h1>
    </div>
  </header>

  <h2 class="section-title first">Adding files</h2>
  <div class="rows surface">
    <div class="row tall">
      <div class="about">
        <p class="name">Recognise files and put them where they belong</p>
        <p class="sub">
          PSP-Manager works out what each dropped file is (a game, a save, a plugin, a song) and sends it to the folder the PSP looks
          in. Plugins are added to the plugin list, and a zip or 7z is opened so that only what the PSP can use is copied. When this is off,
          files are copied as they are into the folder you choose.
        </p>
      </div>
      <button class="switch" role="switch" aria-checked={app.recognise} aria-label="Recognise files" onclick={() => setRecognise(!app.recognise)}></button>
    </div>
  </div>

  <h2 class="section-title">Memory sticks</h2>
  <div class="rows surface">
    {#each app.sticks as stick (stick.root)}
      <div class="row">
        <span class="glyph" class:on={stick.root === app.stick?.root}><Icon name={stick.folder ? 'folder' : 'psp'} size={17} /></span>
        <div class="about">
          <p class="name clip">{stick.name}</p>
          <p class="sub clip selectable">{stick.folder ? stick.root : `${stick.place} · found by itself`}</p>
        </div>
        {#if stick.root !== app.stick?.root}
          <button class="btn btn-ghost btn-s" onclick={() => select(stick.root)}>Show</button>
        {:else}
          <span class="pill">Shown now</span>
        {/if}
        {#if stick.folder}
          <button class="btn btn-quiet btn-s" title="Stop using this folder. Nothing in it is deleted." onclick={() => forgetFolder(stick.root)}>Forget</button>
        {/if}
      </div>
    {/each}
    {#if app.sticks.length === 0}
      <div class="row"><p class="sub">No PSP is connected and no folder is in use.</p></div>
    {/if}
    <div class="row tall">
      <div class="about">
        <p class="name">Use a folder as a memory stick</p>
        <p class="sub">For a memory stick's copy on this computer, or an emulator's (PPSSPP's “memstick” folder). It needs a PSP folder in it.</p>
      </div>
      <button class="btn btn-ghost" onclick={useFolder}><Icon name="folder" size={15} />Open a folder</button>
    </div>
  </div>

  <h2 class="section-title">About</h2>
  <div class="rows surface">
    <div class="row tall">
      <AppIcon name="Manage" accent="#a3e635" glyph="folder" size={40} />
      <div class="about">
        <p class="name">PSP-Manager {app.version}</p>
        <p class="sub">A file manager for the PSP. Part of Raven Suite.</p>
      </div>
    </div>
  </div>
</div>

<style>
  .first {
    margin-top: 4px;
  }
  .row.tall {
    padding-block: 14px;
  }
  .about {
    flex: 1;
    min-width: 0;
  }
  .name {
    font-weight: 600;
  }
  .sub {
    color: var(--text-3);
    font-size: 12.5px;
    line-height: 1.5;
  }
  .tall .sub {
    max-width: 640px;
    margin-top: 2px;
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
  .glyph.on {
    background: color-mix(in oklab, var(--accent), transparent 86%);
    color: var(--accent);
  }
</style>
