import { invoke, convertFileSrc } from "@tauri-apps/api/core";

export const api = {
  overview: () => invoke("overview"),
  launchArgs: () => invoke("launch_args"),
  listClips: () => invoke("list_clips"),
  gameIcons: () => invoke("game_icons"),
  thumbnail: (path) => invoke("thumbnail", { path }),
  setFavorite: (path, favorite) => invoke("set_favorite", { path, favorite }),
  deleteClips: (paths) => invoke("delete_clips", { paths }),
  renameClip: (path, name) => invoke("rename_clip", { path, name }),
  reveal: (path) => invoke("reveal", { path }),
  openPath: (path) => invoke("open_path", { path }),
  openClipsFolder: () => invoke("open_clips_folder"),
  copyFile: (path) => invoke("copy_file", { path }),
  clipTracks: (path) => invoke("clip_tracks", { path }),
  exportClip: (path, options) => invoke("export_clip", { path, options }),
  captureHotkey: () => invoke("capture_hotkey"),
  cancelHotkeyCapture: () => invoke("cancel_hotkey_capture"),
  trimClip: (path, start, end, replace) => invoke("trim_clip", { path, start, end, replace }),
  trimStrip: (path) => invoke("trim_strip", { path }),
  saveConfig: (config) => invoke("save_config", { config }),
  defaultClipsDir: () => invoke("default_clips_dir"),
  startRecorder: () => invoke("start_recorder"),
};

export const fileUrl = (path) => convertFileSrc(path);

export function fmtDuration(s) {
  if (!s || s < 0) return "0:00";
  const m = Math.floor(s / 60);
  const sec = Math.floor(s % 60);
  return `${m}:${String(sec).padStart(2, "0")}`;
}

export function fmtSize(bytes) {
  if (bytes >= 1e9) return `${(bytes / 1e9).toFixed(2)} GB`;
  if (bytes >= 1e6) return `${(bytes / 1e6).toFixed(1)} MB`;
  return `${Math.max(1, Math.round(bytes / 1e3))} KB`;
}

const rtf = new Intl.RelativeTimeFormat(undefined, { numeric: "auto" });
export function fmtDate(ms) {
  const d = new Date(ms);
  const now = new Date();
  const startOfDay = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const days = Math.round((startOfDay(now) - startOfDay(d)) / 86400000);
  const time = d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  if (days === 0) return `Today, ${time}`;
  if (days === 1) return `Yesterday, ${time}`;
  if (days < 7) return `${rtf.format(-days, "day")}, ${time}`;
  return d.toLocaleDateString(undefined, { day: "numeric", month: "short", year: d.getFullYear() === now.getFullYear() ? undefined : "numeric" });
}

export function fmtSecs(s) {
  if (s >= 60 && s % 60 === 0) return `${s / 60} min`;
  if (s > 60) return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")} min`;
  return `${s} s`;
}

export function errText(e) {
  return typeof e === "string" ? e : e?.message ?? String(e);
}
