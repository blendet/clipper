<script>
  import { onMount } from "svelte";
  import { api, fileUrl, fmtDuration, fmtSize, fmtDate } from "./api.js";
  import { icons } from "./icons.js";

  let { clip, showGame = false, selecting = false, selected = false, onopen, onselect, onfavorite } = $props();

  let el;
  let thumb = $state(null);
  let failed = $state(false);

  onMount(() => {
    // Only make thumbnails for cards that scroll into view.
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          io.disconnect();
          api
            .thumbnail(clip.path)
            .then((p) => (thumb = fileUrl(p)))
            .catch(() => (failed = true));
        }
      },
      { rootMargin: "300px" },
    );
    io.observe(el);
    return () => io.disconnect();
  });

  function click(e) {
    if (selecting || e.ctrlKey || e.shiftKey) onselect?.(clip, e);
    else onopen?.(clip);
  }
</script>

<div class="card" class:selected bind:this={el}>
  <button class="thumb" onclick={click} aria-label={`Play ${clip.name}`}>
    {#if thumb}
      <img src={thumb} alt="" loading="lazy" draggable="false" />
    {:else}
      <div class="placeholder" class:failed>{@html icons.film}</div>
    {/if}
    <span class="duration">{fmtDuration(clip.duration)}</span>
    <span class="play">{@html icons.play}</span>
    {#if selecting}
      <span class="check" class:on={selected}>{#if selected}{@html icons.check}{/if}</span>
    {/if}
  </button>
  <div class="meta">
    <div class="row">
      <span class="name" title={clip.name}>{clip.name}</span>
      <button
        class="fav"
        class:on={clip.favorite}
        title={clip.favorite ? "Remove from favourites" : "Add to favourites"}
        onclick={() => onfavorite?.(clip)}>{@html clip.favorite ? icons.starFilled : icons.star}</button
      >
    </div>
    <div class="sub">
      {#if showGame}<span class="game">{clip.game}</span><span class="dot">·</span>{/if}
      <span>{fmtDate(clip.created)}</span><span class="dot">·</span><span>{fmtSize(clip.size)}</span>
    </div>
  </div>
</div>

<style>
  .card {
    min-width: 0;
  }
  .thumb {
    position: relative;
    display: block;
    width: 100%;
    aspect-ratio: 16 / 9;
    border-radius: var(--radius);
    overflow: hidden;
    background: var(--panel-2);
    outline: 2px solid transparent;
    outline-offset: 2px;
    transition:
      outline-color 120ms ease,
      transform 160ms var(--ease-out);
  }
  .thumb:active {
    transform: scale(0.98);
  }
  .card.selected .thumb {
    outline-color: var(--text);
  }
  .thumb img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
    transition: filter 150ms ease;
  }
  .placeholder {
    display: grid;
    place-items: center;
    width: 100%;
    height: 100%;
    color: var(--faint);
  }
  .placeholder :global(svg) {
    width: 26px;
    height: 26px;
  }
  .placeholder:not(.failed) {
    animation: pulse 1.4s ease-in-out infinite;
  }
  @keyframes pulse {
    50% {
      opacity: 0.5;
    }
  }
  .duration {
    position: absolute;
    right: 8px;
    bottom: 8px;
    padding: 2px 6px;
    border-radius: 5px;
    background: rgba(0, 0, 0, 0.7);
    font-size: 11.5px;
    font-weight: 500;
    font-variant-numeric: tabular-nums;
  }
  .play {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    opacity: 0;
    transition: opacity 150ms ease;
  }
  .play :global(svg) {
    box-sizing: content-box;
    width: 18px;
    height: 18px;
    padding: 13px 12px 13px 14px;
    border-radius: 50%;
    background: rgba(255, 255, 255, 0.92);
    color: var(--bg);
    fill: currentColor;
  }
  @media (hover: hover) and (pointer: fine) {
    .thumb:hover img {
      filter: brightness(0.78);
    }
    .thumb:hover .play {
      opacity: 1;
    }
    .fav:hover {
      color: var(--text);
    }
    .card:hover .fav {
      opacity: 1;
    }
  }
  .check {
    position: absolute;
    top: 8px;
    left: 8px;
    width: 20px;
    height: 20px;
    border-radius: 6px;
    border: 1.5px solid rgba(255, 255, 255, 0.85);
    background: rgba(0, 0, 0, 0.35);
    display: grid;
    place-items: center;
    color: var(--bg);
    transition:
      background-color 120ms ease,
      border-color 120ms ease;
  }
  .check.on {
    background: var(--text);
    border-color: var(--text);
  }
  .check :global(svg) {
    width: 13px;
    height: 13px;
    stroke-width: 3;
  }
  .meta {
    padding: 10px 2px 0;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .name {
    flex: 1;
    min-width: 0;
    font-weight: 500;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .fav {
    color: var(--faint);
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    border-radius: 6px;
    opacity: 0;
    transition:
      opacity 120ms ease,
      color 120ms ease;
  }
  .fav:focus-visible,
  .fav.on {
    opacity: 1;
  }
  .fav.on {
    color: var(--amber);
  }
  .fav :global(svg) {
    width: 15px;
    height: 15px;
  }
  .sub {
    margin-top: 1px;
    font-size: 12px;
    color: var(--muted);
    display: flex;
    gap: 5px;
    white-space: nowrap;
    overflow: hidden;
  }
  .game {
    color: var(--soft);
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .dot {
    color: var(--faint);
  }
</style>