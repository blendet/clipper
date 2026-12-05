<script>
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { api, fmtSize, errText } from "./api.js";
  import { icons } from "./icons.js";

  let { clip, onclose } = $props();

  const SIZES = [
    { value: 10, label: "10 MB", hint: "Discord free" },
    { value: 50, label: "50 MB", hint: "Nitro Basic" },
    { value: 500, label: "500 MB", hint: "Nitro" },
    { value: 0, label: "Full quality", hint: "No size limit" },
  ];

  let tracks = $state(null);
  let game = $state(true);
  let voice = $state(true);
  let mic = $state(true);
  let size = $state(10);
  let busy = $state(false);
  let percent = $state(0);
  let result = $state(null);
  let error = $state("");
  let copied = $state(false);

  const has = (prefix) => tracks?.some((t) => t.title.startsWith(prefix));
  let named = $derived(tracks && (has("Game") || has("Voice") || has("Microphone")));
  let nothingPicked = $derived(named && !((has("Game") && game) || (has("Voice") && voice) || (has("Microphone") && mic)));
  let estimate = $derived(size === 0 ? clip.size : Math.min(clip.size, size * 1e6));

  onMount(() => {
    api.clipTracks(clip.path).then((t) => (tracks = t)).catch(() => (tracks = []));
    const un = listen("export-progress", (e) => {
      if (e.payload.path === clip.path) percent = e.payload.percent;
    });
    return () => un.then((f) => f());
  });

  async function run() {
    busy = true;
    error = "";
    percent = 0;
    result = null;
    try {
      result = await api.exportClip(clip.path, { game, voice, mic, target_mb: size === 0 ? null : size });
      await api.copyFile(result.path);
      copied = true;
    } catch (e) {
      error = errText(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && !busy && onclose()}>
  <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="export-title">
    <header>
      <h2 id="export-title">Share clip</h2>
      <button class="icon-btn" onclick={onclose} disabled={busy} aria-label="Close">{@html icons.x}</button>
    </header>

    {#if result}
      <div class="done">
        <div class="done-icon">{@html icons.check}</div>
        <div>
          <div class="done-title">{copied ? "Copied. Paste it in Discord with Ctrl+V" : "Exported"}</div>
          <div class="muted">{fmtSize(result.size)}{result.note ? ` · ${result.note}` : ""}</div>
        </div>
      </div>
      <footer>
        <button class="btn ghost" onclick={() => api.reveal(result.path)}>{@html icons.folder} Show in folder</button>
        <span class="spacer"></span>
        <button class="btn" onclick={() => api.copyFile(result.path).then(() => (copied = true))}>{@html icons.copy} Copy again</button>
        <button class="btn primary" onclick={onclose}>Done</button>
      </footer>
    {:else}
      <section>
        <h3>Audio</h3>
        {#if tracks === null}
          <p class="muted">Reading tracks…</p>
        {:else if named}
          <div class="toggles">
            {#if has("Game")}
              <label class="toggle"><input type="checkbox" bind:checked={game} disabled={busy} /><span>Game & PC audio</span></label>
            {/if}
            {#if has("Voice")}
              <label class="toggle"><input type="checkbox" bind:checked={voice} disabled={busy} /><span>Voice chat</span></label>
            {/if}
            {#if has("Microphone")}
              <label class="toggle"><input type="checkbox" bind:checked={mic} disabled={busy} /><span>My microphone</span></label>
            {/if}
          </div>
          {#if nothingPicked}<p class="hint">No audio will be included.</p>{/if}
        {:else}
          <p class="muted">This clip has a single audio track. It will be kept as it is.</p>
        {/if}
      </section>

      <section>
        <h3>File size</h3>
        <div class="sizes">
          {#each SIZES as s (s.value)}
            <button class="size" class:on={size === s.value} onclick={() => (size = s.value)} disabled={busy}>
              <span class="size-label">{s.label}</span>
              <span class="size-hint">{s.hint}</span>
            </button>
          {/each}
        </div>
        <p class="hint">
          {#if size === 0}
            Video is copied without re-encoding, so quality stays the same. About {fmtSize(estimate)}.
          {:else}
            Re-encoded on your GPU to stay under {size} MB. Long clips are scaled down to fit.
          {/if}
        </p>
      </section>

      {#if error}<p class="error">{error}</p>{/if}

      <footer>
        {#if busy}
          <div class="progress"><div class="bar" style:width={`${percent}%`}></div></div>
          <span class="muted pct">{Math.round(percent)}%</span>
        {:else}
          <span class="spacer"></span>
          <button class="btn ghost" onclick={onclose}>Cancel</button>
          <button class="btn discord" onclick={run} disabled={tracks === null}>{@html icons.share} Export & copy</button>
        {/if}
      </footer>
    {/if}
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.55);
    display: grid;
    place-items: center;
    z-index: 30;
    transition: opacity 180ms ease;
  }
  .dialog {
    width: min(480px, calc(100vw - 40px));
    background: var(--panel-2);
    border: 1px solid var(--line-2);
    border-radius: 14px;
    padding: 18px 20px 18px;
    box-shadow: 0 24px 60px rgba(0, 0, 0, 0.55);
    transition:
      opacity 200ms var(--ease-out),
      transform 220ms var(--ease-out);
  }
  @starting-style {
    .backdrop {
      opacity: 0;
    }
    .dialog {
      opacity: 0;
      transform: scale(0.96);
    }
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 8px;
  }
  h2 {
    margin: 0;
    font-size: 15px;
    font-weight: 600;
    letter-spacing: -0.01em;
  }
  h3 {
    margin: 14px 0 8px;
    font-size: 11px;
    font-weight: 500;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--muted);
  }
  .toggles {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .toggle {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 7px 4px;
    border-radius: 6px;
    cursor: pointer;
  }
  .toggle input {
    width: 16px;
    height: 16px;
    accent-color: var(--text);
  }
  .sizes {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 8px;
  }
  .size {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 1px;
    padding: 9px 10px;
    border-radius: 8px;
    border: 1px solid var(--line-2);
    background: var(--raised);
    text-align: left;
    transition:
      border-color 120ms ease,
      background-color 120ms ease,
      transform 160ms var(--ease-out);
  }
  .size:active:not(:disabled) {
    transform: scale(0.97);
  }
  @media (hover: hover) and (pointer: fine) {
    .size:hover:not(.on) {
      border-color: rgba(255, 255, 255, 0.18);
    }
  }
  .size.on {
    border-color: var(--text);
    background: rgba(255, 255, 255, 0.07);
  }
  .size-label {
    font-weight: 600;
  }
  .size-hint {
    font-size: 11.5px;
    color: var(--muted);
  }
  .hint {
    margin: 8px 0 0;
    font-size: 12.5px;
    color: var(--muted);
  }
  .error {
    margin: 14px 0 0;
    padding: 9px 11px;
    border-radius: 8px;
    background: var(--rec-soft);
    color: #ff9ea1;
    font-size: 13px;
  }
  footer {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 20px;
    min-height: 34px;
  }
  .spacer {
    flex: 1;
  }
  .progress {
    flex: 1;
    height: 6px;
    border-radius: 6px;
    background: var(--raised);
    overflow: hidden;
  }
  .bar {
    height: 100%;
    background: var(--text);
    transition: width 200ms linear;
  }
  .pct {
    width: 38px;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .done {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 14px 2px 4px;
  }
  .done-icon {
    display: grid;
    place-items: center;
    width: 40px;
    height: 40px;
    border-radius: 50%;
    background: rgba(34, 197, 94, 0.14);
    color: var(--green);
    flex: none;
  }
  .done-icon :global(svg) {
    width: 20px;
    height: 20px;
    stroke-width: 2.4;
  }
  .done-title {
    font-weight: 600;
  }
</style>
