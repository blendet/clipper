<script>
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { ask } from "@tauri-apps/plugin-dialog";
  import { api, fileUrl, fmtSize, fmtSecs, errText } from "./lib/api.js";
  import { icons } from "./lib/icons.js";
  import ClipCard from "./lib/ClipCard.svelte";
  import Player from "./lib/Player.svelte";
  import Settings from "./lib/Settings.svelte";
  import TitleBar from "./lib/TitleBar.svelte";

  let ov = $state(null);
  let clips = $state([]);
  let loaded = $state(false);
  let view = $state({ kind: "all" });
  let search = $state("");
  let sort = $state("new");
  let selecting = $state(false);
  let selected = $state(new Set());
  let playing = $state(null);
  let toasts = $state([]);
  /** game folder name -> icon URL */
  let gameIcons = $state({});
  let lastClipSeen = null;

  const DAY = 86400000;

  let config = $derived(ov?.config);
  let oldDays = $derived(config?.old_clip_days ?? 0);
  let oldClips = $derived(oldDays > 0 ? clips.filter((c) => !c.favorite && Date.now() - c.created > oldDays * DAY) : []);
  let oldBytes = $derived(oldClips.reduce((s, c) => s + c.size, 0));

  let games = $derived.by(() => {
    const m = new Map();
    for (const c of clips) {
      const g = m.get(c.game) ?? { name: c.game, count: 0, latest: 0 };
      g.count++;
      g.latest = Math.max(g.latest, c.created);
      m.set(c.game, g);
    }
    return [...m.values()].sort((a, b) => b.latest - a.latest);
  });

  let visible = $derived.by(() => {
    let list =
      view.kind === "favorites" ? clips.filter((c) => c.favorite)
      : view.kind === "old" ? oldClips
      : view.kind === "game" ? clips.filter((c) => c.game === view.game)
      : clips;
    const q = search.trim().toLowerCase();
    if (q) list = list.filter((c) => c.name.toLowerCase().includes(q) || c.game.toLowerCase().includes(q));
    const sorted = [...list];
    if (sort === "old") sorted.sort((a, b) => a.created - b.created);
    else if (sort === "big") sorted.sort((a, b) => b.size - a.size);
    else if (sort === "long") sorted.sort((a, b) => b.duration - a.duration);
    return sorted;
  });

  let title = $derived(
    view.kind === "favorites" ? "Favourites"
    : view.kind === "old" ? `Older than ${oldDays} days`
    : view.kind === "game" ? view.game
    : view.kind === "settings" ? "Settings"
    : "All clips",
  );

  let rec = $derived.by(() => {
    if (!ov) return { tone: "idle", text: "…" };
    if (!ov.recorder_running) return { tone: "bad", text: "Recorder not running", action: "start" };
    const s = ov.status;
    if (!s || s.state === "off") return { tone: "idle", text: "Recording is off", action: "on" };
    if (s.state === "recording") return { tone: "rec", text: "Recording" };
    if (s.state === "error") return { tone: "warn", text: "Capture problem", sub: s.message || "Retrying…" };
    return { tone: "warn", text: "Starting…", sub: s.message };
  });

  let firstHotkey = $derived(config?.hotkeys?.[0]);

  let searchInput = $state();

  // Ctrl+K jumps to search. No animation: it's a keyboard action.
  function onKey(e) {
    if (playing || view.kind === "settings") return;
    if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "k") {
      e.preventDefault();
      searchInput?.focus();
      searchInput?.select();
    } else if (e.key === "Escape" && document.activeElement === searchInput) {
      search = "";
      searchInput.blur();
    }
  }

  function toast(text, error = false) {
    const id = Math.random();
    toasts = [...toasts, { id, text, error }];
    setTimeout(() => (toasts = toasts.filter((t) => t.id !== id)), error ? 6000 : 3200);
  }

  async function refreshOverview() {
    try {
      ov = await api.overview();
      const last = ov.status?.last_clip ?? null;
      if (lastClipSeen !== null && last && last !== lastClipSeen) loadClips();
      lastClipSeen = last ?? "";
    } catch (e) {
      console.error(e);
    }
  }

  async function loadClips() {
    try {
      const [list, iconMap] = await Promise.all([api.listClips(), api.gameIcons().catch(() => ({}))]);
      clips = list;
      // Keyed lowercase: Windows folder names are case-insensitive ("vivaldi" vs "Vivaldi").
      gameIcons = Object.fromEntries(Object.entries(iconMap).map(([g, p]) => [g.toLowerCase(), fileUrl(p)]));
    } catch (e) {
      toast(`Could not read clips: ${errText(e)}`, true);
    } finally {
      loaded = true;
    }
  }

  function applyArgs(args) {
    for (const a of args ?? []) {
      if (a === "--settings") view = { kind: "settings" };
      else if (a === "--view=old") view = { kind: "old" };
      else if (a.startsWith("--game=")) view = { kind: "game", game: a.slice(7) };
    }
    if ((args ?? []).length) loadClips();
  }

  onMount(() => {
    refreshOverview();
    loadClips();
    api.launchArgs().then(applyArgs);
    const un = listen("launch-args", (e) => applyArgs(e.payload));
    const t = setInterval(refreshOverview, 2500);
    const onFocus = () => loadClips();
    window.addEventListener("focus", onFocus);
    return () => {
      clearInterval(t);
      window.removeEventListener("focus", onFocus);
      un.then((f) => f());
    };
  });

  function go(v) {
    view = v;
    selecting = false;
    selected = new Set();
    document.querySelector("main")?.scrollTo({ top: 0 });
  }

  async function toggleFav(clip) {
    const fav = !clip.favorite;
    try {
      await api.setFavorite(clip.path, fav);
      clips = clips.map((c) => (c.path === clip.path ? { ...c, favorite: fav } : c));
      if (playing?.path === clip.path) playing = { ...playing, favorite: fav };
    } catch (e) {
      toast(errText(e), true);
    }
  }

  async function remove(paths) {
    if (!paths.length) return;
    const n = paths.length;
    const ok = await ask(
      n === 1 ? "Move this clip to the Recycle Bin? You can restore it from there." : `Move ${n} clips to the Recycle Bin? You can restore them from there.`,
      { title: "Delete clips", kind: "warning", okLabel: "Move to Recycle Bin", cancelLabel: "Cancel" },
    );
    if (!ok) return;
    try {
      await api.deleteClips(paths);
      const gone = new Set(paths);
      if (playing && gone.has(playing.path)) {
        const next = neighbour(1) ?? neighbour(-1);
        playing = next && !gone.has(next.path) ? next : null;
      }
      clips = clips.filter((c) => !gone.has(c.path));
      selected = new Set();
      selecting = false;
      toast(n === 1 ? "Moved to Recycle Bin" : `${n} clips moved to Recycle Bin`);
    } catch (e) {
      toast(errText(e), true);
    }
  }

  function neighbour(dir) {
    const i = visible.findIndex((c) => c.path === playing?.path);
    return i < 0 ? null : visible[i + dir] ?? null;
  }

  function onSelect(clip, e) {
    selecting = true;
    const s = new Set(selected);
    if (e?.shiftKey && s.size) {
      const idx = visible.findIndex((c) => c.path === clip.path);
      const anchor = visible.findIndex((c) => s.has(c.path));
      const [a, b] = idx < anchor ? [idx, anchor] : [anchor, idx];
      visible.slice(a, b + 1).forEach((c) => s.add(c.path));
    } else if (s.has(clip.path)) s.delete(clip.path);
    else s.add(clip.path);
    selected = s;
  }

  async function turnOn() {
    try {
      const saved = await api.saveConfig({ ...$state.snapshot(config), recording_enabled: true });
      ov = { ...ov, config: saved };
      toast("Recording turned on");
    } catch (e) {
      toast(errText(e), true);
    }
  }

  async function startRecorder() {
    try {
      await api.startRecorder();
      toast("Starting recorder…");
      setTimeout(refreshOverview, 1500);
    } catch (e) {
      toast(errText(e), true);
    }
  }

  let selectedBytes = $derived(clips.filter((c) => selected.has(c.path)).reduce((s, c) => s + c.size, 0));
</script>

<svelte:window onkeydown={onKey} />
<TitleBar />

<div class="app">
  <aside>
    <div class="brand" data-tauri-drag-region>
      <span class="logo" data-tauri-drag-region><span data-tauri-drag-region></span></span>
      <span class="word" data-tauri-drag-region>Clipper</span>
    </div>

    <!-- Nothing while recording normally: the box only appears when something needs you. -->
    {#if rec.action || rec.tone === "warn"}
      <div class="status {rec.tone}">
        <span class="pulse"></span>
        <div class="status-text">
          <div>{rec.text}</div>
          {#if rec.sub}<div class="status-sub" title={rec.sub}>{rec.sub}</div>{/if}
        </div>
        {#if rec.action === "start"}
          <button class="mini" onclick={startRecorder}>Start</button>
        {:else if rec.action === "on"}
          <button class="mini" onclick={turnOn}>Turn on</button>
        {/if}
      </div>
    {/if}

    <nav>
      <button class:active={view.kind === "all"} onclick={() => go({ kind: "all" })}>
        {@html icons.grid}<span>All clips</span><em>{clips.length}</em>
      </button>
      <button class:active={view.kind === "favorites"} onclick={() => go({ kind: "favorites" })}>
        {@html icons.star}<span>Favourites</span><em>{clips.filter((c) => c.favorite).length}</em>
      </button>
      {#if oldClips.length}
        <button class:active={view.kind === "old"} onclick={() => go({ kind: "old" })}>
          {@html icons.clock}<span>Old clips</span><em class="warn">{oldClips.length}</em>
        </button>
      {/if}
    </nav>

    <div class="games-head">Games</div>
    <nav class="games">
      {#each games as g (g.name)}
        <button class:active={view.kind === "game" && view.game === g.name} onclick={() => go({ kind: "game", game: g.name })}>
          {#if gameIcons[g.name.toLowerCase()]}
            <img class="game-icon" src={gameIcons[g.name.toLowerCase()]} alt="" draggable="false" />
          {:else}
            <span class="initial">{g.name.slice(0, 1).toUpperCase()}</span>
          {/if}
          <span>{g.name}</span><em>{g.count}</em>
        </button>
      {:else}
        <p class="none">Games show up here after your first clip.</p>
      {/each}
    </nav>

    <div class="aside-foot">
      <button onclick={() => api.openClipsFolder()}>{@html icons.folder}<span>Clips folder</span></button>
      <button class:active={view.kind === "settings"} onclick={() => go({ kind: "settings" })}>{@html icons.gear}<span>Settings</span></button>
    </div>
  </aside>

  <main>
    {#if view.kind === "settings"}
      {#if config}
        <Settings {config} hotkeyErrors={ov?.status?.hotkey_errors ?? []} ontoast={toast} onsaved={(c) => (ov = { ...ov, config: c })} />
      {/if}
    {:else}
      <!-- Empty parts of the header drag the window, like a normal title bar. -->
      <div class="top" data-tauri-drag-region>
        {#if selecting}
          <div class="selbar" data-tauri-drag-region>
            <strong>{selected.size} selected</strong>
            <span class="muted">{fmtSize(selectedBytes)}</span>
            <button class="btn ghost" onclick={() => (selected = new Set(visible.map((c) => c.path)))}>Select all</button>
            <span class="spacer"></span>
            <button class="btn danger" disabled={!selected.size} onclick={() => remove([...selected])}>{@html icons.trash} Move to Recycle Bin</button>
            <button class="btn" onclick={() => { selecting = false; selected = new Set(); }}>Cancel</button>
          </div>
        {:else}
          <div class="titlebar" data-tauri-drag-region>
            {#if view.kind === "game" && gameIcons[view.game.toLowerCase()]}
              <img class="title-icon" src={gameIcons[view.game.toLowerCase()]} alt="" draggable="false" data-tauri-drag-region />
            {/if}
            <div data-tauri-drag-region>
              <h1 data-tauri-drag-region>{title}</h1>
              <div class="muted count" data-tauri-drag-region>{visible.length} clip{visible.length === 1 ? "" : "s"} · {fmtSize(visible.reduce((s, c) => s + c.size, 0))}</div>
            </div>
            <span class="spacer" data-tauri-drag-region></span>
            <label class="search">
              {@html icons.search}
              <input placeholder="Search clips" aria-label="Search clips" bind:value={search} bind:this={searchInput} />
              <kbd class="hint">Ctrl K</kbd>
            </label>
            <select class="field" bind:value={sort} aria-label="Sort">
              <option value="new">Newest first</option>
              <option value="old">Oldest first</option>
              <option value="big">Largest first</option>
              <option value="long">Longest first</option>
            </select>
            <button class="btn" onclick={() => (selecting = true)} disabled={!visible.length}>{@html icons.select} Select</button>
          </div>
        {/if}
      </div>

      {#if view.kind === "all" && oldClips.length > 0}
        <div class="banner">
          {@html icons.clock}
          <span><strong>{oldClips.length} clip{oldClips.length === 1 ? " is" : "s are"} older than {oldDays} days</strong> and use {fmtSize(oldBytes)}. Nothing is deleted unless you choose to.</span>
          <span class="spacer"></span>
          <button class="btn" onclick={() => go({ kind: "old" })}>Review</button>
        </div>
      {/if}
      {#if view.kind === "old" && !selecting && oldClips.length > 0}
        <div class="banner">
          <span>Favourite the ones you want to keep, then select the rest to move them to the Recycle Bin.</span>
          <span class="spacer"></span>
          <button class="btn" onclick={() => { selecting = true; selected = new Set(visible.map((c) => c.path)); }}>Select all</button>
        </div>
      {/if}

      {#if loaded && visible.length === 0}
        <div class="empty">
          <div class="empty-icon">{@html icons.film}</div>
          {#if clips.length === 0}
            <h2>No clips yet</h2>
            <p class="muted">
              {#if firstHotkey}Press <kbd>{firstHotkey.keys}</kbd> in any game to save the last {fmtSecs(firstHotkey.seconds)}.{/if}
              Clips are sorted into a folder per game automatically.
            </p>
          {:else if search}
            <h2>Nothing matches "{search}"</h2>
          {:else}
            <h2>Nothing here</h2>
          {/if}
        </div>
      {:else}
        <div class="grid">
          {#each visible as clip (clip.path)}
            <ClipCard
              {clip}
              showGame={view.kind !== "game"}
              {selecting}
              selected={selected.has(clip.path)}
              onopen={(c) => (playing = c)}
              onselect={onSelect}
              onfavorite={toggleFav}
            />
          {/each}
        </div>
      {/if}
    {/if}
  </main>
</div>

{#if playing}
  <Player
    clip={playing}
    onclose={() => (playing = null)}
    onprev={() => (playing = neighbour(-1) ?? playing)}
    onnext={() => (playing = neighbour(1) ?? playing)}
    onfavorite={toggleFav}
    ondelete={(c) => remove([c.path])}
    ontoast={toast}
    onrenamed={(c, path, name) => {
      clips = clips.map((x) => (x.path === c.path ? { ...x, path, name } : x));
      playing = { ...c, path, name };
    }}
    ontrimmed={async (path, replaced) => {
      await loadClips();
      const fresh = clips.find((x) => x.path === path);
      if (fresh) playing = fresh;
      toast(replaced ? "Trimmed. The original is in the Recycle Bin." : "Trimmed copy saved next to the original.");
    }}
  />
{/if}

<div class="toasts" aria-live="polite">
  {#each toasts as t (t.id)}
    <div class="toast" class:error={t.error}>{#if !t.error}<span class="toast-ok">{@html icons.check}</span>{/if}<span>{t.text}</span></div>
  {/each}
</div>

<style>
  .app {
    display: grid;
    grid-template-columns: 232px 1fr;
    height: 100%;
  }
  aside {
    display: flex;
    flex-direction: column;
    min-height: 0;
    background: var(--panel);
    border-right: 1px solid var(--line);
    padding: 7px 10px 10px;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 2px 10px 14px;
  }
  .logo {
    width: 18px;
    height: 18px;
    border-radius: 50%;
    border: 2px solid var(--text);
    display: grid;
    place-items: center;
  }
  .logo span {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--rec);
  }
  .word {
    font-size: 15px;
    font-weight: 600;
    letter-spacing: -0.01em;
  }
  .status {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 0 0 14px;
    padding: 10px 12px;
    border-radius: var(--radius);
    background: var(--panel-2);
    border: 1px solid var(--line);
    font-weight: 500;
  }
  .status-text {
    flex: 1;
    min-width: 0;
  }
  .status-sub {
    font-size: 12px;
    font-weight: 400;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pulse {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--faint);
  }
  /* A slow breathe, not a ping: it is on screen all the time. */
  .status.rec .pulse {
    background: var(--rec);
    box-shadow: 0 0 0 3px rgba(239, 68, 68, 0.18);
    animation: breathe 2.4s ease-in-out infinite;
  }
  .status.warn .pulse {
    background: var(--amber);
    box-shadow: 0 0 0 3px rgba(245, 184, 74, 0.16);
  }
  .status.bad .pulse {
    background: var(--rec);
  }
  @keyframes breathe {
    50% {
      opacity: 0.35;
    }
  }
  .mini {
    flex: none;
    height: 26px;
    padding: 0 10px;
    border-radius: 7px;
    background: var(--rec);
    color: white;
    font-size: 12px;
    font-weight: 600;
    transition: transform 160ms var(--ease-out);
  }
  .mini:active {
    transform: scale(0.97);
  }
  nav {
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  nav button,
  .aside-foot button {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 32px;
    padding: 0 10px;
    border-radius: 7px;
    color: var(--soft);
    text-align: left;
    transition:
      background-color 120ms ease,
      color 120ms ease,
      transform 160ms var(--ease-out);
  }
  nav button:active,
  .aside-foot button:active {
    transform: scale(0.98);
  }
  nav button.active,
  .aside-foot button.active {
    background: var(--selected);
    color: var(--text);
  }
  @media (hover: hover) and (pointer: fine) {
    nav button:hover,
    .aside-foot button:hover {
      background: var(--hover);
      color: var(--text);
    }
  }
  nav button :global(svg),
  .aside-foot button :global(svg) {
    width: 16px;
    height: 16px;
    flex: none;
  }
  nav button span:not(.initial) {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  nav em {
    font-style: normal;
    font-size: 12px;
    color: var(--faint);
    font-variant-numeric: tabular-nums;
  }
  nav em.warn {
    color: var(--amber);
  }
  .games-head {
    margin: 18px 10px 6px;
    font-size: 11px;
    font-weight: 500;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--muted);
  }
  .games {
    flex: 1;
    overflow-y: auto;
    min-height: 0;
  }
  .initial {
    flex: none;
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    border-radius: 5px;
    background: #222226;
    font-size: 10px;
    font-weight: 600;
    color: var(--soft);
  }
  .game-icon {
    flex: none;
    width: 18px;
    height: 18px;
    object-fit: contain;
  }
  .title-icon {
    flex: none;
    width: 36px;
    height: 36px;
    object-fit: contain;
    margin-right: 2px;
  }
  .none {
    margin: 4px 10px;
    font-size: 12px;
    color: var(--faint);
  }
  .aside-foot {
    border-top: 1px solid var(--line);
    padding-top: 8px;
    margin-top: 8px;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  main {
    overflow-y: auto;
    min-height: 0;
  }
  .top {
    position: sticky;
    top: 0;
    z-index: 5;
    background: rgba(10, 10, 11, 0.86);
    backdrop-filter: blur(14px);
    padding: 40px 28px 18px;
  }
  .titlebar,
  .selbar {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 40px;
  }
  .selbar strong {
    font-size: 14px;
    font-weight: 600;
  }
  h1 {
    margin: 0;
    font-size: 20px;
    font-weight: 600;
    letter-spacing: -0.015em;
  }
  .count {
    font-size: 12.5px;
  }
  .spacer {
    flex: 1;
  }
  .search {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 32px;
    width: 240px;
    padding: 0 6px 0 10px;
    border-radius: var(--radius-sm);
    background: var(--panel-2);
    border: 1px solid var(--line-2);
    color: var(--muted);
    transition: border-color 120ms ease;
  }
  .search:focus-within {
    border-color: rgba(255, 255, 255, 0.28);
  }
  .search :global(svg) {
    width: 15px;
    height: 15px;
    flex: none;
  }
  .search input {
    flex: 1;
    min-width: 0;
    border: none;
    outline: none;
    background: transparent;
  }
  .search .hint {
    font-size: 11px;
    font-weight: 500;
    padding: 0 5px;
    color: var(--muted);
    border-bottom-width: 1px;
  }
  .search:focus-within .hint {
    opacity: 0;
  }
  .banner {
    display: flex;
    align-items: center;
    gap: 12px;
    margin: 0 28px 18px;
    padding: 10px 12px 10px 14px;
    border-radius: var(--radius);
    background: rgba(245, 184, 74, 0.06);
    border: 1px solid rgba(245, 184, 74, 0.18);
    color: #e9d6b0;
  }
  .banner :global(svg) {
    width: 16px;
    height: 16px;
    color: var(--amber);
    flex: none;
  }
  .banner strong {
    color: #f7e4c0;
    font-weight: 600;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(228px, 1fr));
    gap: 26px 18px;
    padding: 2px 28px 40px;
  }
  .empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    padding: 96px 30px;
  }
  .empty-icon {
    display: grid;
    place-items: center;
    width: 52px;
    height: 52px;
    border-radius: 14px;
    background: var(--panel-2);
    border: 1px solid var(--line);
    color: var(--muted);
    margin-bottom: 16px;
  }
  .empty-icon :global(svg) {
    width: 24px;
    height: 24px;
  }
  .empty h2 {
    margin: 0 0 6px;
    font-size: 16px;
    font-weight: 600;
  }
  .empty p {
    max-width: 380px;
    margin: 0;
  }
  kbd {
    font: inherit;
    font-weight: 500;
    color: var(--text);
    padding: 1px 6px;
    border-radius: 5px;
    border: 1px solid var(--line-2);
    border-bottom-width: 2px;
    background: var(--panel-2);
    transition: opacity 120ms ease;
  }
  .toasts {
    position: fixed;
    left: 50%;
    bottom: 24px;
    transform: translateX(-50%);
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    z-index: 50;
    pointer-events: none;
  }
  /* Transition + @starting-style rather than keyframes, so rapid toasts retarget smoothly. */
  .toast {
    display: flex;
    align-items: center;
    gap: 10px;
    max-width: 460px;
    padding: 11px 16px 11px 14px;
    border-radius: var(--radius);
    background: var(--text);
    color: var(--bg);
    font-weight: 500;
    box-shadow: 0 12px 30px rgba(0, 0, 0, 0.45);
    transition:
      opacity 400ms ease,
      transform 400ms ease;
  }
  @starting-style {
    .toast {
      opacity: 0;
      transform: translateY(16px);
    }
  }
  .toast-ok {
    display: grid;
    color: #16a34a;
  }
  .toast-ok :global(svg) {
    width: 16px;
    height: 16px;
    stroke-width: 2.4;
  }
  .toast.error {
    background: #2a1416;
    border: 1px solid rgba(239, 68, 68, 0.4);
    color: #fecaca;
  }
</style>
