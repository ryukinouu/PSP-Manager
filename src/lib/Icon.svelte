<script lang="ts" module>
  // 24×24 line icons in Raven Suite's hand (the first group is the hub's own; `folder` is also
  // this app's glyph on its tile).
  export const PATHS: Record<string, string[]> = {
    search: ['M11 4a7 7 0 1 0 0 14a7 7 0 1 0 0-14', 'M20 20l-4-4'],
    refresh: ['M20 12a8 8 0 1 1-2.34-5.66', 'M20 4v5h-5'],
    download: ['M12 4v11', 'M7 10l5 5 5-5', 'M5 20h14'],
    'chevron-right': ['M9 6l6 6-6 6'],
    folder: [
      'M3 7.5A1.5 1.5 0 0 1 4.5 6H9l2 2h8.5A1.5 1.5 0 0 1 21 9.5v8a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5z',
    ],
    file: ['M14 3H7a1 1 0 0 0-1 1v16a1 1 0 0 0 1 1h10a1 1 0 0 0 1-1V7z', 'M14 3v4h4'],
    external: ['M14 4h6v6', 'M20 4l-9 9', 'M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5'],
    trash: ['M4 7h16', 'M10 7V4h4v3', 'M6 7l1 13h10l1-13'],
    x: ['M6 6l12 12', 'M18 6L6 18'],
    settings: ['M4 7h9', 'M17 7h3', 'M15 5v4', 'M4 17h3', 'M11 17h9', 'M9 15v4'],
    home: ['M4 11l8-7 8 7', 'M6 9.5V20h12V9.5', 'M10 20v-5h4v5'],
    check: ['M5 12.5l4.5 4.5L19 7.5'],
    info: ['M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18', 'M12 11v5', 'M12 7.6h.01'],
    cable: ['M9 3v5', 'M15 3v5', 'M6 8h12v4a6 6 0 0 1-12 0z', 'M12 18v3'],
    // This app's own.
    plus: ['M12 5v14', 'M5 12h14'],
    'arrow-right': ['M5 12h14', 'M13 6l6 6-6 6'],
    'arrow-up': ['M12 19V5', 'M6 11l6-6 6 6'],
    warn: ['M12 4l9 15.5H3z', 'M12 10v4', 'M12 17h.01'],
    gamepad: [
      'M7.5 8h9a4.5 4.5 0 0 1 4.4 5.4l-.6 3a2.3 2.3 0 0 1-4 .9L14.5 15h-5l-1.8 2.3a2.3 2.3 0 0 1-4-.9l-.6-3A4.5 4.5 0 0 1 7.5 8z',
      'M8 10.6v2.8',
      'M6.6 12h2.8',
      'M15.4 11h.01',
      'M17.2 12.9h.01',
    ],
    box: ['M12 3l8 4.5v9L12 21l-8-4.5v-9z', 'M4 7.5l8 4.5 8-4.5', 'M12 12v9'],
    save: ['M6 4h9l4 4v11a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1z', 'M8.5 4v5h6V4', 'M8 20v-6h8v6'],
    music: ['M9 18V6l10-2v12', 'M9 18a2.5 2.5 0 1 1-5 0a2.5 2.5 0 0 1 5 0', 'M19 16a2.5 2.5 0 1 1-5 0a2.5 2.5 0 0 1 5 0'],
    image: [
      'M4.5 5h15A1.5 1.5 0 0 1 21 6.5v11a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5v-11A1.5 1.5 0 0 1 4.5 5z',
      'M3 16l5-5 4 4 3-3 6 6',
      'M15.5 9.5h.01',
    ],
    film: [
      'M4.5 5h15A1.5 1.5 0 0 1 21 6.5v11a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5v-11A1.5 1.5 0 0 1 4.5 5z',
      'M10 9.5v5l4.5-2.5z',
    ],
    palette: [
      'M12 3a9 9 0 1 0 0 18c1.1 0 2-.9 2-2 0-.5-.2-.9-.5-1.3-.3-.3-.5-.8-.5-1.2a2 2 0 0 1 2-2H17a4 4 0 0 0 4-4c0-4.2-4-7.5-9-7.5z',
      'M7.5 12h.01',
      'M9.5 8h.01',
      'M14.5 8h.01',
    ],
    psp: ['M5 8h14a3 3 0 0 1 3 3v2a3 3 0 0 1-3 3H5a3 3 0 0 1-3-3v-2a3 3 0 0 1 3-3z', 'M8 10.3h8v3.4H8z', 'M5 12h.01', 'M19 12h.01'],
    archive: ['M4 5h16v4H4z', 'M5.5 9v9.5a1 1 0 0 0 1 1h11a1 1 0 0 0 1-1V9', 'M10 13h4'],
    // A plaster, for a patch.
    patch: ['M3.7 14.7L14.7 3.7a4 4 0 0 1 5.6 5.6L9.3 20.3a4 4 0 0 1-5.6-5.6z', 'M11.3 7.1l5.6 5.6', 'M7.1 11.3l5.6 5.6', 'M12 12h.01'],
    // A memory card with its contacts, for checking the stick.
    card: ['M8 3h7.5L19 6.5V20a1 1 0 0 1-1 1H8a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z', 'M10 6.5v3', 'M13 6.5v3', 'M16 8v1.5', 'M10 15.5l2 2 3.5-4'],
  }
</script>

<script lang="ts">
  let {
    name,
    size = 16,
    spin = false,
    stroke = 2,
  }: { name: string; size?: number; spin?: boolean; stroke?: number } = $props()
</script>

<svg
  class:spin
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width={stroke}
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
>
  {#each PATHS[name] ?? [] as d (d)}
    <path {d} />
  {/each}
</svg>

<style>
  svg {
    flex: none;
  }
  .spin {
    animation: spin 0.9s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
