<script>
  import { onMount } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";

  // The window has no Windows title bar (decorations: false). This strip along the top
  // drags the window (double-click maximises), and the three buttons replace the caption buttons.
  const win = getCurrentWindow();
  let maximized = $state(false);

  onMount(() => {
    const sync = () => win.isMaximized().then((m) => (maximized = m)).catch(() => {});
    sync();
    const un = win.onResized(sync);
    return () => un.then((f) => f());
  });
</script>

<div class="drag" data-tauri-drag-region></div>
<div class="caption">
  <button onclick={() => win.minimize()} aria-label="Minimise" title="Minimise">
    <svg viewBox="0 0 10 10" aria-hidden="true"><path d="M0 5.5h10" /></svg>
  </button>
  <button onclick={() => win.toggleMaximize()} aria-label={maximized ? "Restore" : "Maximise"} title={maximized ? "Restore" : "Maximise"}>
    {#if maximized}
      <svg viewBox="0 0 10 10" aria-hidden="true"><path d="M2.5 2.5V.5h7v7h-2M.5 2.5h7v7h-7z" /></svg>
    {:else}
      <svg viewBox="0 0 10 10" aria-hidden="true"><path d="M.5.5h9v9h-9z" /></svg>
    {/if}
  </button>
  <button class="close" onclick={() => win.close()} aria-label="Close" title="Close">
    <svg viewBox="0 0 10 10" aria-hidden="true"><path d="M.5.5l9 9M9.5.5l-9 9" /></svg>
  </button>
</div>

<style>
  .drag {
    position: fixed;
    top: 0;
    left: 0;
    right: 138px;
    height: 32px;
    /* Above the sticky page header (5), below the player (20). */
    z-index: 10;
  }
  .caption {
    position: fixed;
    top: 0;
    right: 0;
    z-index: 60;
    display: flex;
  }
  .caption button {
    display: grid;
    place-items: center;
    width: 46px;
    height: 32px;
    color: var(--soft);
    transition:
      background-color 100ms ease,
      color 100ms ease;
  }
  .caption svg {
    width: 10px;
    height: 10px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1;
    shape-rendering: crispEdges;
  }
  .caption .close svg {
    shape-rendering: geometricPrecision;
  }
  .caption button:hover {
    background: rgba(255, 255, 255, 0.07);
    color: var(--text);
  }
  .caption button:active {
    background: rgba(255, 255, 255, 0.04);
  }
  .caption .close:hover {
    background: #c42b1c;
    color: #fff;
  }
  .caption .close:active {
    background: #b0281a;
  }
</style>
