<script>
  import { untrack } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, errText, fmtSecs } from "./api.js";
  import { icons } from "./icons.js";

  let { config, hotkeyErrors = [], onsaved, ontoast } = $props();

  // Local editable copy (taken once); saved automatically shortly after each change.
  let c = $state(untrack(() => structuredClone($state.snapshot(config))));
  let saveState = $state("");
  let capturing = $state(-1);
  let timer;

  const BUFFERS = [30, 60, 120, 180, 300, 600];
  const LENGTHS = [15, 30, 45, 60, 90, 120, 180, 300, 600];
  const RESOLUTIONS = [
    [1280, 720],
    [1600, 900],
    [1920, 1080],
    [2560, 1440],
  ];

  function changed() {
    saveState = "";
    clearTimeout(timer);
    timer = setTimeout(save, 450);
  }

  async function save() {
    try {
      // The on/off switch belongs to the tray: take its current value, not the one from when this page opened.
      const saved = await api.saveConfig({ ...$state.snapshot(c), recording_enabled: config.recording_enabled });
      saveState = "Saved";
      onsaved?.(saved);
      setTimeout(() => saveState === "Saved" && (saveState = ""), 1500);
    } catch (e) {
      ontoast?.(`Could not save settings: ${errText(e)}`, true);
    }
  }

  // Rough RAM estimate, same formula as the recorder.
  let ramMb = $derived.by(() => {
    const peak = { high: 50, small: 20 }[c.video.quality] ?? 35;
    const scale = Math.min(3, Math.max(0.3, (c.video.width * c.video.height * c.video.fps) / (1920 * 1080 * 60)));
    return Math.round(peak * scale * 0.6 / 8 * c.buffer_seconds + 0.576 * c.buffer_seconds);
  });

  // Per-row problem with a hotkey: from picking one, or reported by the recorder.
  let pickError = $state({ index: -1, text: "" });

  const sameKeys = (a, b) => a.toLowerCase().replace(/\s/g, "") === b.toLowerCase().replace(/\s/g, "");
  function rowError(i, keys) {
    if (pickError.index === i) return pickError.text;
    const reported = hotkeyErrors.find((e) => sameKeys(e.split(":")[0], keys));
    return reported ? `${reported.split(":").slice(1).join(":").trim() || "Not working"}. Pick another key.` : "";
  }

  // The recorder listens to the whole keyboard, so the key is read by the app's backend
  // rather than this page (another program's hotkey would never reach the page).
  async function pickHotkey(i) {
    if (capturing !== -1) return;
    capturing = i;
    pickError = { index: -1, text: "" };
    try {
      const r = await api.captureHotkey();
      if (capturing !== i) return;
      if (r.kind === "keys") {
        const dupe = c.hotkeys.findIndex((h, j) => j !== i && sameKeys(h.keys, r.keys));
        if (dupe !== -1) {
          pickError = { index: i, text: `${r.keys} is already your other hotkey.` };
        } else {
          c.hotkeys[i].keys = r.keys;
          changed();
        }
      } else if (r.kind === "error") {
        pickError = { index: i, text: r.message };
      }
    } catch (e) {
      pickError = { index: i, text: errText(e) };
    } finally {
      if (capturing === i) capturing = -1;
    }
  }

  function stopPicking() {
    if (capturing !== -1) {
      capturing = -1;
      api.cancelHotkeyCapture();
    }
  }

  function addHotkey() {
    const used = new Set(c.hotkeys.map((h) => h.keys));
    const free = ["Alt+F9", "Alt+F10", "Alt+F11", "Alt+F12", "Alt+F8"].find((k) => !used.has(k)) ?? "Ctrl+Alt+F9";
    c.hotkeys.push({ keys: free, seconds: Math.min(60, c.buffer_seconds) });
    changed();
  }

  async function pickFolder() {
    const dir = await open({ directory: true, defaultPath: c.clips_dir, title: "Choose where clips are saved" });
    if (typeof dir === "string") {
      c.clips_dir = dir;
      changed();
    }
  }

  async function resetFolder() {
    c.clips_dir = await api.defaultClipsDir();
    changed();
  }

  function setRes(v) {
    const [w, h] = v.split("x").map(Number);
    c.video.width = w;
    c.video.height = h;
    changed();
  }

  let voiceApps = $state(untrack(() => c.audio.voice_apps.join(", ")));
</script>

<div class="settings">
  <div class="head" data-tauri-drag-region>
    <h1 data-tauri-drag-region>Settings</h1>
    <span class="saved" class:show={saveState}>{@html icons.check} {saveState}</span>
  </div>

  <section>
    <h2>Recording</h2>
    <div class="row">
      <div class="label">
        <div>Replay buffer</div>
        <div class="desc">Clipper keeps this much gameplay in memory. Your longest possible clip.</div>
      </div>
      <div class="control">
        <select class="field" bind:value={c.buffer_seconds} onchange={() => { c.hotkeys.forEach((h) => (h.seconds = Math.min(h.seconds, c.buffer_seconds))); changed(); }}>
          {#each BUFFERS as b}<option value={b}>{fmtSecs(b)}</option>{/each}
        </select>
        <span class="note" title="Fast-moving games use the most; menus and calm scenes much less.">up to ≈ {ramMb >= 1000 ? `${(ramMb / 1000).toFixed(1)} GB` : `${ramMb} MB`} RAM</span>
      </div>
    </div>

    <div class="row top">
      <div class="label">
        <div>Save hotkeys</div>
        <div class="desc">Each hotkey saves a different length. Click one, then press the keys you want. A single F-key works too.</div>
      </div>
      <div class="control col">
        {#each c.hotkeys as hk, i}
          {@const problem = rowError(i, hk.keys)}
          <div class="hotkey">
            <button
              class="keycap"
              class:capturing={capturing === i}
              class:bad={problem && capturing !== i}
              onclick={() => (capturing === i ? stopPicking() : pickHotkey(i))}
              onblur={() => capturing === i && stopPicking()}
            >
              {capturing === i ? "Press keys… (Esc cancels)" : hk.keys}
            </button>
            <span class="muted">saves last</span>
            <select class="field small" bind:value={hk.seconds} onchange={changed}>
              {#each [...new Set([...LENGTHS, hk.seconds])].filter((l) => l <= c.buffer_seconds).sort((a, b) => a - b) as l}<option value={l}>{fmtSecs(l)}</option>{/each}
            </select>
            <button class="icon-btn" title="Remove" onclick={() => { c.hotkeys.splice(i, 1); pickError = { index: -1, text: "" }; changed(); }} disabled={c.hotkeys.length <= 1}>{@html icons.x}</button>
          </div>
          {#if problem && capturing !== i}<p class="hk-error" role="alert">{problem}</p>{/if}
        {/each}
        {#if c.hotkeys.length < 6}
          <button class="link" onclick={addHotkey}>+ Add hotkey</button>
        {/if}
      </div>
    </div>

    <label class="row clickable">
      <div class="label">
        <div>Start with Windows</div>
        <div class="desc">The recorder starts in the tray when you log in.</div>
      </div>
      <input type="checkbox" class="switch" bind:checked={c.start_with_windows} onchange={changed} />
    </label>

    <label class="row clickable">
      <div class="label">
        <div>Sound when you clip</div>
        <div class="desc">A short chime the moment you press the hotkey, so you know it worked mid-game.</div>
      </div>
      <input type="checkbox" class="switch" bind:checked={c.save_sound} onchange={changed} />
    </label>

    <label class="row clickable">
      <div class="label">
        <div>Notification when a clip is saved</div>
        <div class="desc">Windows holds notifications back during fullscreen games, so they can arrive late. Problems are always shown.</div>
      </div>
      <input type="checkbox" class="switch" bind:checked={c.notify_on_save} onchange={changed} />
    </label>
  </section>

  <section>
    <h2>Video</h2>
    <div class="row">
      <div class="label">
        <div>Quality</div>
        <div class="desc">Encoded on your graphics card (NVENC), so it barely affects FPS.</div>
      </div>
      <select class="field" bind:value={c.video.quality} onchange={changed}>
        <option value="high">High (bigger files)</option>
        <option value="balanced">Balanced</option>
        <option value="small">Small files</option>
      </select>
    </div>
    <div class="row">
      <div class="label"><div>Resolution</div><div class="desc">Clips are saved at this size.</div></div>
      <select class="field" value={`${c.video.width}x${c.video.height}`} onchange={(e) => setRes(e.currentTarget.value)}>
        {#each RESOLUTIONS as [w, h]}<option value={`${w}x${h}`}>{w} × {h}</option>{/each}
        {#if !RESOLUTIONS.some(([w, h]) => w === c.video.width && h === c.video.height)}
          <option value={`${c.video.width}x${c.video.height}`}>{c.video.width} × {c.video.height}</option>
        {/if}
      </select>
    </div>
    <div class="row">
      <div class="label"><div>Frame rate</div></div>
      <select class="field" bind:value={c.video.fps} onchange={changed}>
        {#each [30, 60, 120, 144] as f}<option value={f}>{f} fps</option>{/each}
      </select>
    </div>
    <div class="row">
      <div class="label">
        <div>Stretched resolutions</div>
        <div class="desc">For e.g. CS2 at 1280×960. "Stretch" saves what you see on screen.</div>
      </div>
      <select class="field" bind:value={c.video.fit} onchange={changed}>
        <option value="stretch">Stretch to fill</option>
        <option value="fit">Keep 4:3 with black bars</option>
      </select>
    </div>
    <div class="row">
      <div class="label"><div>Monitor</div></div>
      <select class="field" bind:value={c.video.monitor} onchange={changed}>
        <option value={0}>Main monitor</option>
        <option value={1}>Second monitor</option>
        <option value={2}>Third monitor</option>
      </select>
    </div>
    <label class="row clickable">
      <div class="label"><div>Record mouse cursor</div></div>
      <input type="checkbox" class="switch" bind:checked={c.video.capture_cursor} onchange={changed} />
    </label>
  </section>

  <section>
    <h2>Audio</h2>
    <label class="row clickable">
      <div class="label">
        <div>Voice chat on its own track</div>
        <div class="desc">Lets you leave voice chat out when sharing a clip. Game audio is recorded without it.</div>
      </div>
      <input type="checkbox" class="switch" bind:checked={c.audio.separate_voice_chat} onchange={changed} />
    </label>
    {#if c.audio.separate_voice_chat}
      <div class="row">
        <div class="label"><div>Voice chat apps</div><div class="desc">Program names, separated by commas.</div></div>
        <input
          class="field wide"
          bind:value={voiceApps}
          onchange={() => {
            c.audio.voice_apps = voiceApps.split(",").map((s) => s.trim()).filter(Boolean);
            changed();
          }}
        />
      </div>
    {/if}
    <label class="row clickable">
      <div class="label"><div>Record my microphone</div><div class="desc">On its own track too.</div></div>
      <input type="checkbox" class="switch" bind:checked={c.audio.record_mic} onchange={changed} />
    </label>
    {#if c.audio.record_mic}
      <div class="row">
        <div class="label"><div>Mic volume in the mix</div></div>
        <div class="control">
          <input type="range" min="0" max="200" step="5" bind:value={c.audio.mic_volume} onchange={changed} />
          <span class="note num">{c.audio.mic_volume}%</span>
        </div>
      </div>
    {/if}
  </section>

  <section>
    <h2>Storage</h2>
    <div class="row">
      <div class="label"><div>Clips folder</div><div class="desc path" title={c.clips_dir}>{c.clips_dir}</div></div>
      <div class="control">
        <button class="btn" onclick={pickFolder}>{@html icons.folder} Change</button>
        <button class="btn ghost" onclick={resetFolder}>Default</button>
      </div>
    </div>
    <div class="row">
      <div class="label">
        <div>Old clip reminder</div>
        <div class="desc">Clipper never deletes clips. It only reminds you, at most once a week. Favourites are skipped.</div>
      </div>
      <select class="field" bind:value={c.old_clip_days} onchange={changed}>
        <option value={0}>Off</option>
        {#each [14, 30, 60, 90, 180] as d}<option value={d}>Older than {d} days</option>{/each}
      </select>
    </div>
  </section>

  <section>
    <h2>Advanced</h2>
    <div class="row">
      <div class="label">
        <div>Capture method</div>
        <div class="desc">Switch only if a game records as a black screen.</div>
      </div>
      <select class="field" bind:value={c.video.capture} onchange={changed}>
        <option value="wgc">Windows Graphics Capture</option>
        <option value="dda">Desktop Duplication</option>
      </select>
    </div>
    <div class="row">
      <div class="label"><div>Video codec</div><div class="desc">H.264 plays everywhere, including Discord's player.</div></div>
      <select class="field" bind:value={c.video.codec} onchange={changed}>
        <option value="h264">H.264</option>
        <option value="hevc">HEVC (smaller files)</option>
      </select>
    </div>
    <div class="row">
      <div class="label"><div>FFmpeg location</div><div class="desc">Leave empty to find it automatically.</div></div>
      <input class="field wide" placeholder="Automatic" value={c.ffmpeg_path ?? ""} onchange={(e) => { c.ffmpeg_path = e.currentTarget.value.trim() || null; changed(); }} />
    </div>
  </section>
</div>

<style>
  .settings {
    max-width: 780px;
    padding: 44px 36px 60px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 14px;
    margin-bottom: 8px;
  }
  h1 {
    margin: 0;
    font-size: 20px;
    font-weight: 600;
    letter-spacing: -0.015em;
  }
  .saved {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    color: var(--green);
    font-size: 13px;
    opacity: 0;
    transition: opacity 200ms;
  }
  .saved.show {
    opacity: 1;
  }
  .saved :global(svg) {
    width: 14px;
    height: 14px;
  }
  section {
    margin-top: 26px;
  }
  h2 {
    margin: 0 0 6px;
    font-size: 11px;
    font-weight: 500;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--muted);
  }
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 24px;
    padding: 13px 0;
    border-bottom: 1px solid var(--line);
  }
  .row.top {
    align-items: flex-start;
  }
  .row.clickable {
    cursor: pointer;
  }
  .label {
    min-width: 0;
  }
  .desc {
    font-size: 12.5px;
    color: var(--muted);
    margin-top: 2px;
  }
  .desc.path {
    max-width: 420px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .control {
    display: flex;
    align-items: center;
    gap: 10px;
    flex: none;
  }
  .control.col {
    flex-direction: column;
    align-items: flex-end;
    gap: 8px;
  }
  .note {
    font-size: 12.5px;
    color: var(--muted);
  }
  .num {
    width: 44px;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  select.field {
    min-width: 200px;
  }
  select.field.small {
    min-width: 96px;
  }
  .field.wide {
    width: 300px;
  }
  .hotkey {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .keycap {
    min-width: 132px;
    height: 34px;
    padding: 0 12px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--line-2);
    border-bottom-width: 2px;
    background: var(--panel-2);
    font-weight: 500;
    font-variant-numeric: tabular-nums;
    transition: border-color 120ms ease, color 120ms ease;
  }
  .keycap:hover {
    border-color: rgba(255, 255, 255, 0.2);
  }
  .keycap.capturing {
    border-color: var(--text);
    color: var(--text);
  }
  .keycap.bad {
    border-color: rgba(239, 68, 68, 0.55);
    color: #fca5a5;
  }
  .hk-error {
    max-width: 380px;
    margin: -2px 0 4px;
    font-size: 12px;
    line-height: 1.4;
    color: #fca5a5;
    text-align: right;
  }
  .link {
    color: var(--muted);
    font-size: 13px;
    padding: 4px 2px;
  }
  .link:hover {
    color: var(--text);
  }
  input[type="range"] {
    width: 180px;
    accent-color: var(--text);
  }
  .switch {
    appearance: none;
    flex: none;
    width: 38px;
    height: 22px;
    border-radius: 22px;
    background: #2a2a2f;
    position: relative;
    cursor: pointer;
    transition: background-color 150ms ease;
    margin: 0;
  }
  .switch::after {
    content: "";
    position: absolute;
    top: 3px;
    left: 3px;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: var(--text);
    transition:
      transform 180ms var(--ease-out),
      background-color 150ms ease;
  }
  .switch:checked {
    background: var(--text);
  }
  .switch:checked::after {
    background: var(--bg);
  }
  .switch:checked::after {
    transform: translateX(16px);
  }
  .icon-btn:disabled {
    opacity: 0.3;
    cursor: default;
  }
</style>
