<script lang="ts" module>
  // Own line icons on a 24px grid, 1.8px stroke.
  const PATHS = {
    folder: 'M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z',
    plus: 'M12 5v14M5 12h14',
    minus: 'M5 12h14',
    map: 'M9 4 3 6v14l6-2 6 2 6-2V4l-6 2-6-2zM9 4v14M15 6v14',
    refresh: 'M20 11a8 8 0 1 0-2.3 5.7M20 5v6h-6',
    settings:
      'M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM19 12l2-1-1-3-2.2.2-1.3-1.3L16.7 5 14 4l-1 2h-2l-1-2-2.7 1 .2 2.2L6.2 8.5 4 8.3 3 11l2 1v0l-2 1 1 3 2.2-.2 1.3 1.3-.2 2.2 2.7 1 1-2h2l1 2 2.7-1-.2-2.2 1.3-1.3 2.2.2 1-3z',
    panel: 'M4 5h16v14H4zM15 5v14',
    menu: 'M4 7h16M4 12h16M4 17h16',
    logout: 'M15 4h3a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2h-3M10 8l-4 4 4 4M6 12h10',
    close: 'M6 6l12 12M18 6L6 18',
    image: 'M4 5h16v14H4zM4 16l5-5 4 4 2.5-2.5L20 17M15.5 8.5h.01',
    video: 'M4 6h11v12H4zM15 10l5-3v10l-5-3',
    warning: 'M12 4l9 16H3zM12 10v4M12 17h.01',
    cloud: 'M7 18a4 4 0 0 1-.6-7.96A6 6 0 0 1 18 9.5a4.25 4.25 0 0 1-.5 8.5z',
    offline: 'M3 3l18 18M8.5 16.5a5 5 0 0 1 7 0M5 13a10 10 0 0 1 4.5-2.7M19 13a10 10 0 0 0-3-2.1M12 20h.01',
    lock: 'M6 11h12v9H6zM9 11V8a3 3 0 0 1 6 0v3',
    heart: 'M12 20s-7-4.4-7-10a4 4 0 0 1 7-2.6A4 4 0 0 1 19 10c0 5.6-7 10-7 10z',
    tag: 'M3 12V4h8l9 9-8 8zM7.5 7.5h.01',
    star: 'M12 3l2.8 5.7 6.2.9-4.5 4.4 1.1 6.2L12 17.3 6.4 20.2l1.1-6.2L3 9.6l6.2-.9z',
    'folder-plus': 'M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zM12 10v6M9 13h6',
    album: 'M6 4h12v16H6zM9 4v16M12 9h3',
    grid: 'M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z',
    list: 'M4 6h2M9 6h11M4 12h2M9 12h11M4 18h2M9 18h11',
    trash: 'M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3',
    import: 'M12 4v11M7 10l5 5 5-5M4 19h16',
    export: 'M12 15V4M7 9l5-5 5 5M4 19h16',
    duplicate: 'M8 8h12v12H8zM16 8V4H4v12h4',
    similar: 'M3 7h12v12H3zM3 15l4-4 3 3 2-2 3 3M9 3h12v12',
    restore: 'M4 12a8 8 0 1 0 2.3-5.7M4 4v4h4',
    smart: 'M6 4h12v16H6zM9 4v16M14.5 8.5l.8 1.9 1.9.8-1.9.8-.8 1.9-.8-1.9-1.9-.8 1.9-.8z',
    more: 'M5 11.2a.8.8 0 1 0 0 1.6a.8.8 0 1 0 0-1.6M12 11.2a.8.8 0 1 0 0 1.6a.8.8 0 1 0 0-1.6M19 11.2a.8.8 0 1 0 0 1.6a.8.8 0 1 0 0-1.6',
    history: 'M4 12a8 8 0 1 0 2.3-5.7M4 4v4h4M12 8v4l3 2',
    filter: 'M4 5h16l-6 7v6l-4 2v-8z',
    'chevron-left': 'M15 5l-7 7 7 7',
    'chevron-right': 'M9 5l7 7-7 7',
    play: 'M7 5l12 7-12 7z',
    pause: 'M7 5h3v14H7zM14 5h3v14h-3z',
    fullscreen: 'M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5',
    'zoom-in': 'M10.5 17a6.5 6.5 0 1 0 0-13 6.5 6.5 0 0 0 0 13zM15.5 15.5L20 20M10.5 8v5M8 10.5h5',
    'zoom-out': 'M10.5 17a6.5 6.5 0 1 0 0-13 6.5 6.5 0 0 0 0 13zM15.5 15.5L20 20M8 10.5h5',
    compare: 'M4 5h7v14H4zM13 5h7v14h-7z',
    edit: 'M4 20h4L19 9l-4-4L4 16zM13.5 6.5l4 4',
    undo: 'M9 14L4 9l5-5M4 9h10a6 6 0 0 1 0 12h-3',
    redo: 'M15 14l5-5-5-5M20 9H10a6 6 0 0 0 0 12h3',
    'rotate-left': 'M5 9a8 8 0 1 1 1.5 7.5M5 4v5h5',
    'rotate-right': 'M19 9a8 8 0 1 0-1.5 7.5M19 4v5h-5',
    'flip-h': 'M12 3v18M9 7L4 17h5zM15 7l5 10h-5z',
    'flip-v': 'M3 12h18M7 9L17 4v5zM7 15l10 5v-5z',
    crop: 'M7 3v14h14M3 7h14v14',
    auto: 'M5 19l4-12h2l4 12M6.5 14h7M17 4l.7 1.6 1.6.7-1.6.7L17 8.6l-.7-1.6-1.6-.7 1.6-.7z',
  } as const;
  export type IconName = keyof typeof PATHS;
</script>

<script lang="ts">
  let { name, size = 18 }: { name: IconName; size?: number } = $props();
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width="1.8"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
  focusable="false"
>
  <path d={PATHS[name]} />
</svg>
