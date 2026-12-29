import { invoke } from '@tauri-apps/api/core';

export interface KeyBinding {
  code: string;
  label: string;
}

export interface Sound {
  id: string;
  name: string;
  duration_ms: number;
  hotkey: KeyBinding | null;
}

export type Theme =
  | 'default'
  | 'ios'
  | 'cyberpunk'
  | 'catppuccin'
  | 'gruvbox'
  | 'windows10'
  | 'windows11';
export type Mode = 'dark' | 'light';
export type BackendPref = 'auto' | 'pipewire' | 'pulseaudio';

export interface Settings {
  local_volume: number;
  remote_volume: number;
  allow_overlap: boolean;
  allow_multiple_output_apps: boolean;
  theme: Theme;
  mode: Mode;
  stop_hotkey: KeyBinding | null;
  minimize_to_tray: boolean;
  hardware_acceleration: boolean;
  debug_export: boolean;
  mic_passthrough: boolean;
  backend: BackendPref;
}

export interface BackendState {
  available: boolean;
  kind: string | null;
  label: string;
  /** Backend preference this process started with; differs from settings.backend until restart. */
  preference: BackendPref;
  virtual_sink: string | null;
  virtual_mic: string | null;
  default_mic: string | null;
  mic_passthrough: boolean;
  error: string | null;
}

export interface HotkeyState {
  status: 'evdev' | 'x11' | 'unavailable' | 'starting';
  detail: string;
}

export interface NowPlaying {
  sound_id: string;
  name: string;
}

export interface AppState {
  settings: Settings;
  sounds: Sound[];
  backend: BackendState;
  hotkeys: HotkeyState;
  now_playing: NowPlaying[];
  /** True inside a Flatpak sandbox; native PipeWire is unavailable. */
  flatpak: boolean;
}

export type AppKind = 'playback' | 'recording';

export interface AppInfo {
  id: string;
  kind: AppKind;
  name: string;
  binary: string | null;
  pid: number | null;
  attached: boolean;
}

export interface ImportOutcome {
  file: string;
  ok: boolean;
  error: string | null;
}

export interface LibrarySummary {
  added: number;
  removed: number;
  total: number;
}

export const getState = () => invoke<AppState>('get_state');
export const playSound = (id: string) => invoke<void>('play_sound', { id });
export const stopSound = (id: string) => invoke<void>('stop_sound', { id });
export const stopAll = () => invoke<void>('stop_all');
export const importFiles = (paths: string[]) => invoke<ImportOutcome[]>('import_files', { paths });
export const importFolder = (path: string) => invoke<ImportOutcome[]>('import_folder', { path });
export const refreshLibrary = () => invoke<LibrarySummary>('refresh_library');
export const clearLibrary = () => invoke<number>('clear_library');
export const removeSound = (id: string) => invoke<void>('remove_sound', { id });
export const bindSoundKey = (id: string, code: string | null) =>
  invoke<void>('bind_sound_key', { id, code });
export const bindStopKey = (code: string | null) => invoke<void>('bind_stop_key', { code });
export const updateSettings = (settings: Settings) =>
  invoke<void>('update_settings', { settings });
export const setVolumes = (local: number, remote: number) =>
  invoke<void>('set_volumes', { local, remote });
export const listApps = () => invoke<AppInfo[]>('list_apps');
export const attachApp = (id: string, kind: AppKind, attach: boolean) =>
  invoke<AppInfo[]>('attach_app', { id, kind, attach });
export const exportDebug = (path: string) => invoke<void>('export_debug', { path });
export const restartApp = () => invoke<void>('restart_app');
