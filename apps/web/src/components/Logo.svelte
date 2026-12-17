<script lang="ts">
  // imgstow mark: an abstract picture card resting on a storage shelf.
  let { size = 26 }: { size?: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 32 32" aria-hidden="true" focusable="false">
  <rect x="5" y="4" width="22" height="17" rx="3" fill="none" stroke="currentColor" stroke-width="2" />
  <path
    d="M8.5 17.5l5-5 4 4 3-3 3.5 3.5"
    fill="none"
    stroke="var(--accent)"
    stroke-width="2"
    stroke-linecap="round"
    stroke-linejoin="round"
  />
  <circle cx="21" cy="9.5" r="1.8" fill="var(--accent)" />
  <path d="M6 25h20M9 28.5h14" stroke="currentColor" stroke-width="2" stroke-linecap="round" />
</svg>
