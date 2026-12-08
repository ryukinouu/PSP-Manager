<script lang="ts">
  // Shown while no PSP is connected: how to connect one, or a folder to use instead.
  import { useFolder } from './store.svelte.ts'
  import AppIcon from './AppIcon.svelte'
  import Icon from './Icon.svelte'
</script>

<div class="welcome">
  <AppIcon name="Manage" accent="#a3e635" glyph="folder" size={64} />
  <h1>Connect your PSP</h1>
  <p class="lead">PSP-Manager shows what is on its memory stick, and puts what you drop here where it belongs.</p>

  <ol class="surface">
    <li><span>1</span>Connect the PSP to this computer with its USB cable.</li>
    <li><span>2</span>On the PSP, open <strong>Settings</strong>, then <strong>USB Connection</strong>.</li>
    <li><span>3</span>It appears here by itself. A memory stick in a card reader does too.</li>
  </ol>

  <p class="wait"><Icon name="refresh" size={14} spin />Looking for a PSP…</p>
  <button class="btn btn-ghost" onclick={useFolder}><Icon name="folder" size={15} />Open a folder instead</button>
</div>

<style>
  .welcome {
    display: grid;
    justify-items: center;
    align-content: center;
    gap: 10px;
    min-height: 100%;
    padding: 32px;
    text-align: center;
    animation: page-in 0.2s ease-out;
  }
  h1 {
    margin-top: 12px;
    font-size: 28px;
  }
  .lead {
    max-width: 460px;
    color: var(--text-2);
  }
  ol {
    display: grid;
    gap: 12px;
    width: min(480px, 100%);
    margin: 16px 0 10px;
    padding: 18px 20px;
    color: var(--text-2);
    list-style: none;
    text-align: left;
  }
  li {
    display: flex;
    align-items: baseline;
    gap: 12px;
  }
  li span {
    display: grid;
    place-items: center;
    flex: none;
    width: 22px;
    height: 22px;
    border-radius: 50%;
    background: color-mix(in oklab, var(--accent), transparent 84%);
    color: var(--accent);
    font-size: 12px;
    font-weight: 700;
  }
  li strong {
    color: var(--text);
    font-weight: 600;
  }
  .wait {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-bottom: 8px;
    color: var(--text-3);
    font-size: 13px;
  }
</style>
