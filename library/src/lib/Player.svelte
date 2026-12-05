<script>
  import { api, fileUrl, fmtSize, fmtDate, fmtDuration, errText } from "./api.js";
  import { fade } from "svelte/transition";
  import { icons } from "./icons.js";
  import ExportDialog from "./ExportDialog.svelte";

  let { clip, onclose, onprev, onnext, onfavorite, ondelete, onrenamed, ontrimmed, ontoast } = $props();

  let editing = $state(false);
  let draft = $state("");
  let sharing = $state(false);
  let video = $state();
  // Bumped after a trim replaces the file in place, so the video reloads from disk.
  let rev = $state(0);

  // Trim mode
  const MIN_KEEP = 0.5;
  let trimming = $state(false);
  let busy = $state(false);
  let dur = $state(0);
  let tStart = $state(0);
  let tEnd = $state(0);
  let now = $state(0);
  let strip = $state("");
  let track = $state();
  let dragging = null;

  const src = $derived(fileUrl(clip.path) + (rev ? `?v=${rev}` : ""));
  const pct = (t) => (dur > 0 ? (Math.min(Math.max(t, 0), dur) / dur) * 100 : 0);

  function fmtT(s) {
    s = Math.max(0, s);
    const m = Math.floor(s / 60);
    const sec = s - m * 60;
    return `${m}:${sec.toFixed(1).padStart(4, "0")}`;
  }
  function fmtLen(s) {
    return s >= 60 ? `${Math.floor(s / 60)} min ${Math.round(s % 60)} s` : `${s.toFixed(1)} s`;
  }

  function startEdit() {
    draft = clip.name;
    editing = true;
  }

  async function commitEdit() {
    if (!editing) return;
    editing = false;
    const name = draft.trim();
    if (!name || name === clip.name) return;
    try {
      const path = await api.renameClip(clip.path, name);
      onrenamed?.(clip, path, name);
    } catch (e) {
      ontoast?.(errText(e), true);
    }
  }

  function startTrim() {
    dur = video?.duration && isFinite(video.duration) ? video.duration : clip.duration;
    if (!dur) return;
    tStart = 0;
    tEnd = dur;
    now = video?.currentTime ?? 0;
    strip = "";
    trimming = true;
    const forPath = clip.path;
    api
      .trimStrip(clip.path)
      .then((p) => {
        if (trimming && clip.path === forPath) strip = fileUrl(p);
      })
      .catch(() => {});
  }

  function stopTrim() {
    trimming = false;
    dragging = null;
  }

  // Leaving the clip (previous / next) ends trim mode.
  $effect(() => {
    clip.path;
    return () => stopTrim();
  });

  // Smooth playhead, and playback loops inside the kept part.
  $effect(() => {
    if (!trimming) return;
    let raf = requestAnimationFrame(function tick() {
      if (video) {
        now = video.currentTime;
        if (!dragging && !video.paused && (now >= tEnd - 0.03 || now < tStart - 0.25)) {
          video.currentTime = tStart;
          now = tStart;
        }
      }
      raf = requestAnimationFrame(tick);
    });
    return () => cancelAnimationFrame(raf);
  });

  function timeAt(e) {
    const r = track.getBoundingClientRect();
    return Math.min(Math.max((e.clientX - r.left) / r.width, 0), 1) * dur;
  }

  function seek(t) {
    if (video) video.currentTime = t;
    now = t;
  }

  function setStart(t) {
    tStart = Math.max(0, Math.min(t, tEnd - MIN_KEEP));
    return tStart;
  }
  function setEnd(t) {
    tEnd = Math.min(dur, Math.max(t, tStart + MIN_KEEP));
    return tEnd;
  }

  function grab(e, which) {
    if (e.button !== 0 || busy) return;
    e.stopPropagation();
    e.currentTarget.setPointerCapture(e.pointerId);
    dragging = which;
    video?.pause();
  }

  function trackDown(e) {
    if (e.button !== 0 || busy) return;
    track.setPointerCapture(e.pointerId);
    dragging = "head";
    seek(timeAt(e));
  }

  function move(e) {
    if (!dragging) return;
    const t = timeAt(e);
    if (dragging === "start") seek(setStart(t));
    else if (dragging === "end") seek(setEnd(t));
    else seek(t);
  }

  function release() {
    dragging = null;
  }

  function handleKey(e, which) {
    const step = e.shiftKey ? 1 : 0.1;
    let d = 0;
    if (e.key === "ArrowLeft") d = -step;
    else if (e.key === "ArrowRight") d = step;
    else return;
    e.preventDefault();
    e.stopPropagation();
    video?.pause();
    seek(which === "start" ? setStart(tStart + d) : setEnd(tEnd + d));
  }

  async function saveTrim(replace) {
    if (busy) return;
    busy = true;
    video?.pause();
    // Let go of the file so Windows can move it to the Recycle Bin.
    if (replace && video) {
      video.removeAttribute("src");
      video.load();
    }
    try {
      const path = await api.trimClip(clip.path, tStart, tEnd, replace);
      stopTrim();
      await ontrimmed?.(path, replace);
    } catch (e) {
      ontoast?.(errText(e), true);
    } finally {
      if (replace) rev++;
      busy = false;
    }
  }

  function key(e) {
    if (sharing || editing) return;
    if (trimming) {
      if (busy) return;
      const tag = e.target?.tagName;
      if (e.key === "Escape") stopTrim();
      else if ((e.key === "i" || e.key === "I") && tag !== "INPUT") setStart(now);
      else if ((e.key === "o" || e.key === "O") && tag !== "INPUT") setEnd(now);
      else if (e.key === " " && tag !== "VIDEO" && tag !== "BUTTON") {
        e.preventDefault();
        if (video?.paused) {
          if (now < tStart || now >= tEnd - 0.05) seek(tStart);
          video.play();
        } else video?.pause();
      }
      return;
    }
    if (e.key === "Escape") onclose();
    else if (e.key === "ArrowRight" && e.altKey) onnext?.();
    else if (e.key === "ArrowLeft" && e.altKey) onprev?.();
    else if (e.key === "Delete") ondelete?.(clip);
    else if ((e.key === "t" || e.key === "T") && !e.ctrlKey && !e.altKey) startTrim();
  }
</script>

<svelte:window onkeydown={key} />

<div class="player" out:fade|global={{ duration: 130 }}>
  <button class="backdrop" onclick={() => !trimming && onclose()} aria-label="Close player" tabindex="-1"></button>
  <div class="panel" class:trimming role="dialog" aria-modal="true" aria-label={clip.name}>
    <div class="stage">
      {#key src}
        <!-- svelte-ignore a11y_media_has_caption -->
        <video bind:this={video} {src} controls autoplay></video>
      {/key}
    </div>

    {#if trimming}
      <div class="trim">
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class="track"
          class:busy
          bind:this={track}
          onpointerdown={trackDown}
          onpointermove={move}
          onpointerup={release}
          onpointercancel={release}
        >
          <div class="frames" class:loaded={!!strip} style:background-image={strip ? `url("${strip}")` : null}></div>
          <div class="shade" style:width="{pct(tStart)}%"></div>
          <div class="shade end" style:width="{100 - pct(tEnd)}%"></div>
          <div class="sel" style:left="{pct(tStart)}%" style:right="{100 - pct(tEnd)}%"></div>
          <div class="playhead" style:transform="translateX({pct(now)}%)"><span></span></div>
          <div
            class="handle start"
            style:left="{pct(tStart)}%"
            role="slider"
            tabindex="0"
            aria-label="Start"
            aria-valuemin="0"
            aria-valuemax={dur}
            aria-valuenow={tStart}
            aria-valuetext={fmtT(tStart)}
            onpointerdown={(e) => grab(e, "start")}
            onpointermove={move}
            onpointerup={release}
            onpointercancel={release}
            onkeydown={(e) => handleKey(e, "start")}
          ></div>
          <div
            class="handle end"
            style:left="{pct(tEnd)}%"
            role="slider"
            tabindex="0"
            aria-label="End"
            aria-valuemin="0"
            aria-valuemax={dur}
            aria-valuenow={tEnd}
            aria-valuetext={fmtT(tEnd)}
            onpointerdown={(e) => grab(e, "end")}
            onpointermove={move}
            onpointerup={release}
            onpointercancel={release}
            onkeydown={(e) => handleKey(e, "end")}
          ></div>
        </div>

        <div class="trim-bar">
          <div class="readout">
            <span class="range">{fmtT(tStart)} – {fmtT(tEnd)}</span>
            <span class="keeps">Keeps {fmtLen(tEnd - tStart)} of {fmtLen(dur)}</span>
          </div>
          <div class="trim-actions">
            <button class="btn ghost" onclick={stopTrim} disabled={busy}>Cancel</button>
            <button class="btn" onclick={() => saveTrim(false)} disabled={busy}>Save as copy</button>
            <button class="btn primary" onclick={() => saveTrim(true)} disabled={busy}>
              {#if busy}<span class="spin" aria-hidden="true"></span> Trimming…{:else}{@html icons.check} Replace original{/if}
            </button>
          </div>
        </div>
        <div class="foot">Drag the handles, or press I / O to set start / end at the playhead · Space plays the kept part · Replace sends the original to the Recycle Bin</div>
      </div>
    {:else}
      <div class="info">
        <div class="title">
          {#if editing}
            <!-- svelte-ignore a11y_autofocus -->
            <input
              class="field name-input"
              bind:value={draft}
              autofocus
              onblur={commitEdit}
              onkeydown={(e) => {
                if (e.key === "Enter") commitEdit();
                if (e.key === "Escape") editing = false;
              }}
            />
          {:else}
            <button class="name" onclick={startEdit} title="Rename">
              <span>{clip.name}</span>
              <span class="pencil">{@html icons.pencil}</span>
            </button>
          {/if}
          <div class="sub">{clip.game} · {fmtDate(clip.created)} · {fmtDuration(clip.duration)} · {fmtSize(clip.size)}</div>
        </div>
        <div class="actions">
          <button class="icon-btn" class:fav={clip.favorite} onclick={() => onfavorite?.(clip)} title="Favourite (kept out of old-clip reminders)" aria-label="Favourite">
            {@html clip.favorite ? icons.starFilled : icons.star}
          </button>
          <button class="icon-btn" onclick={() => api.reveal(clip.path)} title="Show in folder" aria-label="Show in folder">{@html icons.folder}</button>
          <button class="icon-btn" onclick={() => { video?.pause(); api.openPath(clip.path); }} title="Open in your video player" aria-label="Open in your video player">{@html icons.external}</button>
          <button class="icon-btn danger" onclick={() => ondelete?.(clip)} title="Move to Recycle Bin (Del)" aria-label="Move to Recycle Bin">{@html icons.trash}</button>
          <span class="sep"></span>
          <button class="btn" onclick={startTrim} title="Cut out the parts you don't need (T)">{@html icons.scissors} Trim</button>
          <button class="btn primary" onclick={() => { video?.pause(); sharing = true; }}>{@html icons.share} Share</button>
          <button class="icon-btn" onclick={onclose} title="Close (Esc)" aria-label="Close">{@html icons.x}</button>
        </div>
      </div>
      <div class="foot">Alt + ← / → for previous / next clip · T to trim · Plays the mixed audio track</div>
    {/if}
  </div>
</div>

{#if sharing}
  <ExportDialog {clip} onclose={() => (sharing = false)} />
{/if}

<style>
  .player {
    position: fixed;
    inset: 0;
    z-index: 20;
    display: grid;
    place-items: center;
    /* Top padding clears the window's caption buttons. */
    padding: 40px 32px 24px;
  }
  .backdrop {
    position: absolute;
    inset: 0;
    background: rgba(0, 0, 0, 0.62);
    cursor: default;
    transition: opacity 180ms ease;
  }
  /* Enter: fade + slight scale from the centre (a modal, so no trigger origin). */
  .panel {
    position: relative;
    display: flex;
    flex-direction: column;
    width: min(1180px, 100%);
    max-height: 100%;
    border-radius: 14px;
    overflow: hidden;
    background: var(--panel-2);
    border: 1px solid var(--line-2);
    box-shadow: 0 30px 80px rgba(0, 0, 0, 0.6);
    transition:
      opacity 200ms var(--ease-out),
      transform 220ms var(--ease-out);
  }
  @starting-style {
    .backdrop {
      opacity: 0;
    }
    .panel {
      opacity: 0;
      transform: scale(0.96);
    }
  }
  .stage {
    min-height: 0;
    display: grid;
    place-items: center;
    background: #000;
  }
  video {
    display: block;
    width: 100%;
    max-height: calc(100vh - 206px);
    background: #000;
    outline: none;
  }
  .panel.trimming video {
    max-height: calc(100vh - 262px);
  }
  .info {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 14px 14px 4px 18px;
  }
  .title {
    flex: 1;
    min-width: 0;
  }
  .name {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    max-width: 100%;
    font-size: 15px;
    font-weight: 600;
    letter-spacing: -0.01em;
  }
  .name span:first-child {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pencil {
    display: grid;
    color: var(--faint);
    opacity: 0;
    transition: opacity 120ms ease;
  }
  .pencil :global(svg) {
    width: 14px;
    height: 14px;
  }
  .name:hover .pencil,
  .name:focus-visible .pencil {
    opacity: 1;
  }
  .name-input {
    width: min(520px, 100%);
    font-size: 14px;
    font-weight: 600;
  }
  .sub {
    font-size: 12px;
    color: var(--muted);
    margin-top: 1px;
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 2px;
  }
  .sep {
    width: 1px;
    height: 18px;
    margin: 0 8px;
    background: var(--line-2);
  }
  .actions .btn {
    margin-right: 4px;
  }
  .fav {
    color: var(--amber);
  }
  @media (hover: hover) and (pointer: fine) {
    .icon-btn.danger:hover {
      color: #fca5a5;
    }
  }
  .foot {
    padding: 4px 18px 14px;
    font-size: 11.5px;
    color: var(--faint);
  }

  /* ---- Trim ---- */
  .trim {
    padding-top: 14px;
  }
  .trim .foot {
    padding-top: 2px;
  }
  .track {
    position: relative;
    height: 52px;
    margin: 0 24px;
    border-radius: 8px;
    background: var(--raised);
    cursor: pointer;
    touch-action: none;
    user-select: none;
  }
  .track.busy {
    pointer-events: none;
    opacity: 0.6;
  }
  .frames {
    position: absolute;
    inset: 0;
    border-radius: 8px;
    background-size: 100% 100%;
    opacity: 0;
    transition: opacity 220ms ease;
  }
  .frames.loaded {
    opacity: 1;
  }
  /* Parts that get cut off. */
  .shade {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 0;
    border-radius: 8px 0 0 8px;
    background: rgba(10, 10, 11, 0.74);
  }
  .shade.end {
    left: auto;
    right: 0;
    border-radius: 0 8px 8px 0;
  }
  /* The part that is kept: a white frame between the two handles. */
  .sel {
    position: absolute;
    top: -2px;
    bottom: -2px;
    border-top: 2px solid var(--text);
    border-bottom: 2px solid var(--text);
    pointer-events: none;
  }
  .handle {
    position: absolute;
    top: -2px;
    bottom: -2px;
    width: 14px;
    background: var(--text);
    cursor: ew-resize;
    touch-action: none;
    display: grid;
    place-items: center;
    transition: transform 120ms var(--ease-out);
  }
  .handle.start {
    transform: translateX(-100%);
    border-radius: 6px 0 0 6px;
  }
  .handle.end {
    border-radius: 0 6px 6px 0;
  }
  /* Grip line */
  .handle::after {
    content: "";
    width: 2px;
    height: 16px;
    border-radius: 1px;
    background: var(--bg);
    opacity: 0.55;
  }
  /* Bigger hit area than the visible handle. */
  .handle::before {
    content: "";
    position: absolute;
    inset: -6px -8px;
  }
  .handle:focus-visible {
    outline: 2px solid var(--text);
    outline-offset: 2px;
  }
  .playhead {
    position: absolute;
    inset: -6px 0;
    pointer-events: none;
    will-change: transform;
  }
  .playhead span {
    position: absolute;
    top: 0;
    bottom: 0;
    left: -1px;
    width: 2px;
    border-radius: 1px;
    background: var(--rec);
    box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.35);
  }
  .trim-bar {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 14px 14px 6px 24px;
  }
  .readout {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: baseline;
    gap: 12px;
  }
  .range {
    font-size: 14px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    letter-spacing: -0.01em;
  }
  .keeps {
    font-size: 12px;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }
  .trim-actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .spin {
    width: 13px;
    height: 13px;
    border-radius: 50%;
    border: 2px solid currentColor;
    border-right-color: transparent;
    animation: spin 700ms linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
