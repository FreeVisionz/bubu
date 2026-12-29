<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { fade, fly } from 'svelte/transition';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import { open, save, ask } from '@tauri-apps/plugin-dialog';
  import { getCurrentWebview } from '@tauri-apps/api/webview';
  import * as api from './lib/api';
  import type { AppInfo, AppState, BackendPref, ImportOutcome, NowPlaying, Settings, Sound, Theme } from './lib/api';
  import SoundItem from './lib/components/SoundItem.svelte';
  import SettingsPanel from './lib/components/SettingsPanel.svelte';
  import iconUrl from '../assets/bubu-app-icon.svg';

  const AUDIO_EXTENSIONS = ['mp3', 'wav', 'flac', 'ogg', 'oga', 'opus', 'mka', 'mkv', 'm4a', 'aac', 'mp4', 'caf', 'aiff', 'webm'];
  const BACKEND_LABELS: Record<BackendPref, string> = {
    auto: 'Auto',
    pipewire: 'PipeWire',
    pulseaudio: 'PulseAudio',
  };
  const THEMES: { id: Theme; label: string }[] = [
    { id: 'default', label: 'Default' },
    { id: 'ios', label: 'iOS' },
    { id: 'cyberpunk', label: 'Cyberpunk' },
    { id: 'catppuccin', label: 'Catppuccin' },
    { id: 'gruvbox', label: 'Gruvbox' },
    { id: 'windows10', label: 'Windows 10' },
    { id: 'windows11', label: 'Windows 11' },
  ];

  let snap = $state<AppState | null>(null);
  let apps = $state<AppInfo[]>([]);
  let view = $state<'grid' | 'list'>('grid');
  let settingsOpen = $state(true);
  let toasts = $state<{ id: number; text: string; kind: 'info' | 'error' }[]>([]);
  let bindingSound = $state<string | null>(null);
  let bindingStop = $state(false);
  let dragOver = $state(false);
  let importBusy = $state(false);
  let libraryBusy = $state(false);
  let appsBusy = $state<string | null>(null);
  let themeMenuOpen = $state(false);
  let themeMenuEl = $state<HTMLDivElement | undefined>(undefined);
  let themeBtnEl = $state<HTMLButtonElement | undefined>(undefined);
  let backendBusy = $state(false);
  let backendDialog = $state<{ to: BackendPref } | null>(null);
  let restarting = $state(false);
  let restartBtnEl = $state<HTMLButtonElement | undefined>(undefined);
  let laterBtnEl = $state<HTMLButtonElement | undefined>(undefined);
  let appsFetching = false;
  let volumeFrame: number | null = null;
  let settingsQueue: Promise<boolean> = Promise.resolve(true);
  let toastSeq = 0;

  const nowPlaying = $derived(snap?.now_playing ?? []);
  const playingIds = $derived(new Set(nowPlaying.map((n) => n.sound_id)));
  const bindingAny = $derived(bindingSound !== null || bindingStop);

  function motionMs(ms: number): number {
    return window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : ms;
  }

  function errText(e: unknown): string {
    if (typeof e === 'string') return e;
    if (e instanceof Error) return e.message;
    return String(e);
  }

  function toast(text: string, kind: 'info' | 'error' = 'info') {
    const id = ++toastSeq;
    toasts = [...toasts.slice(-3), { id, text, kind }];
    setTimeout(() => {
      toasts = toasts.filter((t) => t.id !== id);
    }, kind === 'error' ? 6000 : 3500);
  }

  async function refreshState() {
    try {
      snap = await api.getState();
    } catch (e) {
      toast(`Could not load state: ${errText(e)}`, 'error');
    }
  }

  async function refreshApps() {
    if (appsFetching || appsBusy) return;
    if (!snap?.backend.available) {
      apps = [];
      return;
    }
    appsFetching = true;
    try {
      const next = await api.listApps();
      // Avoid replacing the array (and re-rendering the sidebar) when polling
      // returns an identical app list.
      if (JSON.stringify(next) !== JSON.stringify(apps)) apps = next;
    } catch {
      /* keep the previous list on transient backend errors */
    } finally {
      appsFetching = false;
    }
  }

  function toggleSettings() {
    settingsOpen = !settingsOpen;
    if (settingsOpen) void refreshApps();
  }

  /// Surface the per-file outcomes of an import in toasts and return the ok count.
  function reportImport(outcomes: ImportOutcome[], emptyHint = false): number {
    const ok = outcomes.filter((o) => o.ok).length;
    const failed = outcomes.filter((o) => !o.ok);
    if (ok > 0) toast(`Added ${ok} sound${ok === 1 ? '' : 's'} to the library`);
    else if (emptyHint && outcomes.length === 0) toast('No supported audio files found in that folder');
    for (const f of failed.slice(0, 4)) {
      const name = f.file.split('/').pop() ?? f.file;
      toast(`${name}: ${f.error ?? 'could not import'}`, 'error');
    }
    if (failed.length > 4) toast(`…and ${failed.length - 4} more failed`, 'error');
    return ok;
  }

  async function handleImport(paths: string[]) {
    if (importBusy || libraryBusy || paths.length === 0) return;
    importBusy = true;
    try {
      const outcomes = await api.importFiles(paths);
      reportImport(outcomes);
      await refreshState();
    } catch (e) {
      toast(`Import failed: ${errText(e)}`, 'error');
    } finally {
      importBusy = false;
    }
  }

  async function chooseFiles() {
    if (importBusy || libraryBusy) return;
    try {
      const picked = await open({
        multiple: true,
        title: 'Add audio files to bubu',
        filters: [{ name: 'Audio', extensions: AUDIO_EXTENSIONS }],
      });
      if (!picked) return;
      await handleImport(Array.isArray(picked) ? picked : [picked]);
    } catch (e) {
      toast(`Could not open file picker: ${errText(e)}`, 'error');
    }
  }

  /// FOLDER uses the native directory chooser (works across desktop
  /// environments) and imports supported files found below the chosen folder.
  async function chooseFolder() {
    if (importBusy || libraryBusy) return;
    let picked: string | string[] | null = null;
    try {
      picked = await open({
        directory: true,
        multiple: false,
        title: 'Add a folder of sounds to bubu',
      });
    } catch (e) {
      toast(`Could not open folder picker: ${errText(e)}`, 'error');
      return;
    }
    const folder = typeof picked === 'string' ? picked : Array.isArray(picked) ? (picked[0] ?? null) : null;
    if (!folder) return;

    importBusy = true;
    try {
      const outcomes = await api.importFolder(folder);
      reportImport(outcomes, true);
      await refreshState();
    } catch (e) {
      toast(`Folder import failed: ${errText(e)}`, 'error');
    } finally {
      importBusy = false;
    }
  }

  async function clearLibrary() {
    if (!snap || importBusy || libraryBusy) return;
    let confirmed = false;
    try {
      confirmed = await ask('Remove all imported sounds and delete their files from the library?', {
        title: 'Clear bubu library',
        kind: 'warning',
      });
    } catch {
      confirmed = false;
    }
    if (!confirmed) return;
    bindingSound = null;
    bindingStop = false;
    libraryBusy = true;
    try {
      const removed = await api.clearLibrary();
      await refreshState();
      toast(removed > 0 ? `Cleared ${removed} sound${removed === 1 ? '' : 's'} from the library` : 'Library is already empty');
    } catch (e) {
      toast(`Clear failed: ${errText(e)}`, 'error');
      await refreshState();
    } finally {
      libraryBusy = false;
    }
  }

  async function refreshLibrary() {
    if (!snap || importBusy || libraryBusy) return;
    libraryBusy = true;
    try {
      const summary = await api.refreshLibrary();
      await refreshState();
      if (bindingSound !== null && !snap?.sounds.some((s) => s.id === bindingSound)) bindingSound = null;
      const parts: string[] = [];
      if (summary.added > 0) parts.push(`added ${summary.added}`);
      if (summary.removed > 0) parts.push(`removed ${summary.removed}`);
      toast(
        parts.length > 0
          ? `Library refreshed (${parts.join(', ')}) — ${summary.total} total`
          : `Library up to date — ${summary.total} sound${summary.total === 1 ? '' : 's'}`,
      );
    } catch (e) {
      toast(`Refresh failed: ${errText(e)}`, 'error');
      await refreshState();
    } finally {
      libraryBusy = false;
    }
  }

  async function play(sound: Sound) {
    if (bindingAny) return;
    try {
      await api.playSound(sound.id);
    } catch (e) {
      toast(errText(e), 'error');
    }
  }

  async function stopSound(sound: Sound) {
    try {
      await api.stopSound(sound.id);
    } catch (e) {
      toast(errText(e), 'error');
    }
  }

  async function stopAll() {
    try {
      await api.stopAll();
    } catch (e) {
      toast(errText(e), 'error');
    }
  }

  async function removeSound(sound: Sound) {
    if (bindingSound === sound.id) bindingSound = null;
    let confirmed = false;
    try {
      confirmed = await ask(`Remove "${sound.name}" from the library and delete its file?`, {
        title: 'bubu',
        kind: 'warning',
      });
    } catch {
      confirmed = false;
    }
    if (!confirmed) return;
    try {
      await api.removeSound(sound.id);
      await refreshState();
    } catch (e) {
      toast(errText(e), 'error');
    }
  }

  function toggleBindSound(sound: Sound) {
    bindingStop = false;
    bindingSound = bindingSound === sound.id ? null : sound.id;
  }

  function toggleBindStop() {
    bindingSound = null;
    bindingStop = !bindingStop;
  }

  async function applyBind(code: string) {
    if (bindingSound !== null) {
      const id = bindingSound;
      bindingSound = null;
      try {
        await api.bindSoundKey(id, code);
        await refreshState();
      } catch (e) {
        toast(errText(e), 'error');
      }
      return;
    }
    if (bindingStop) {
      bindingStop = false;
      try {
        await api.bindStopKey(code);
        await refreshState();
      } catch (e) {
        toast(errText(e), 'error');
      }
    }
  }

  async function clearSoundKey(sound: Sound) {
    if (bindingSound === sound.id) bindingSound = null;
    try {
      await api.bindSoundKey(sound.id, null);
      await refreshState();
    } catch (e) {
      toast(errText(e), 'error');
    }
  }

  async function clearStopKey() {
    bindingStop = false;
    try {
      await api.bindStopKey(null);
      await refreshState();
    } catch (e) {
      toast(errText(e), 'error');
    }
  }

  // Browser shortcuts (inspect, reload, view source, print, save) are not
  // needed in this shell. Blocked unless binding a hotkey, so F12/F5 can
  // still be bound as sound keys.
  function isBrowserShortcut(e: KeyboardEvent): boolean {
    const mod = e.ctrlKey || e.metaKey;
    const key = e.key.toLowerCase();
    if (e.key === 'F12' || e.key === 'F5') return true;
    if (mod && e.shiftKey && ['i', 'j', 'c', 'k', 'r'].includes(key)) return true;
    if (mod && !e.altKey && ['r', 'u', 'p', 's'].includes(key)) return true;
    return false;
  }

  function onKeyDownCapture(e: KeyboardEvent) {
    if (!bindingAny) {
      if (isBrowserShortcut(e)) {
        e.preventDefault();
        e.stopPropagation();
      }
      return;
    }
    e.preventDefault();
    e.stopPropagation();
    if (e.repeat) return;
    if (!e.code) {
      toast('That key does not report a code; try another key', 'error');
      return;
    }
    void applyBind(e.code);
  }

  function isLightMode(): boolean {
    return snap?.settings.mode === 'light';
  }

  function toggleTheme() {
    if (!snap) return;
    themeMenuOpen = false;
    void patchSettings({ mode: snap.settings.mode === 'light' ? 'dark' : 'light' });
  }

  function closeThemeMenu(restoreFocus = false) {
    if (!themeMenuOpen) return;
    themeMenuOpen = false;
    if (restoreFocus) void tick().then(() => themeBtnEl?.focus());
  }

  function toggleThemeMenu() {
    themeMenuOpen = !themeMenuOpen;
    if (themeMenuOpen) {
      void tick().then(() => {
        const active = themeMenuEl?.querySelector<HTMLButtonElement>('.theme-option.active');
        const first = themeMenuEl?.querySelector<HTMLButtonElement>('.theme-option');
        (active ?? first)?.focus();
      });
    }
  }

  function selectTheme(theme: Theme) {
    const wasOpen = themeMenuOpen;
    themeMenuOpen = false;
    if (snap && snap.settings.theme !== theme) void patchSettings({ theme });
    if (wasOpen) void tick().then(() => themeBtnEl?.focus());
  }

  function onThemeMenuKeyDown(event: KeyboardEvent) {
    if (!themeMenuOpen) return;
    const options = Array.from(
      themeMenuEl?.querySelectorAll<HTMLButtonElement>('.theme-option') ?? [],
    );
    if (options.length === 0) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      closeThemeMenu(true);
      return;
    }
    const current = options.indexOf(document.activeElement as HTMLButtonElement);
    let next: number | null = null;
    if (event.key === 'ArrowDown') next = (current + 1) % options.length;
    else if (event.key === 'ArrowUp') next = (current - 1 + options.length) % options.length;
    else if (event.key === 'Home') next = 0;
    else if (event.key === 'End') next = options.length - 1;
    if (next !== null) {
      event.preventDefault();
      options[next]?.focus();
    }
  }

  function onWindowPointerDown(event: PointerEvent) {
    if (!themeMenuOpen) return;
    if (themeMenuEl && event.target instanceof Node && themeMenuEl.contains(event.target)) return;
    themeMenuOpen = false;
  }

  function onWindowKeyDown(event: KeyboardEvent) {
    if (event.key === 'Escape' && themeMenuOpen) closeThemeMenu(true);
  }

  function patchSettings(patch: Partial<Settings>): Promise<boolean> {
    if (!snap) return Promise.resolve(false);
    const next: Settings = { ...snap.settings, ...patch };
    snap.settings = next;
    // Serialize full-settings IPC so rapid theme/mode/checkbox clicks arrive at
    // the backend in click order instead of racing in spawn_blocking workers.
    settingsQueue = settingsQueue.then(async () => {
      try {
        await api.updateSettings(next);
        return true;
      } catch (e) {
        toast(errText(e), 'error');
        await refreshState();
        return false;
      }
    });
    return settingsQueue;
  }

  /// Save the backend preference first, then prompt to restart. Declining
  /// ("Later") keeps the saved choice and shows the pending-restart hint.
  async function selectBackend(backend: BackendPref) {
    if (!snap || backendBusy || backend === snap.settings.backend) return;
    bindingSound = null;
    bindingStop = false;
    themeMenuOpen = false;
    backendBusy = true;
    const ok = await patchSettings({ backend });
    backendBusy = false;
    if (!ok || !snap || snap.settings.backend !== backend) return;
    openBackendRestartDialog();
  }

  /// Open the restart prompt for the saved preference; selecting the preference
  /// this process already started with needs no restart.
  function openBackendRestartDialog() {
    if (!snap || snap.settings.backend === snap.backend.preference) return;
    bindingSound = null;
    bindingStop = false;
    themeMenuOpen = false;
    backendDialog = { to: snap.settings.backend };
    void tick().then(() => restartBtnEl?.focus());
  }

  function closeBackendDialog() {
    if (restarting) return;
    backendDialog = null;
    void tick().then(() => document.getElementById('backend-trigger')?.focus());
  }

  async function confirmRestart() {
    if (!backendDialog || restarting) return;
    if (importBusy || libraryBusy) {
      toast('Wait for the library operation to finish before restarting', 'error');
      return;
    }
    restarting = true;
    // Do not race a pending settings save into process restart.
    const saved = await settingsQueue;
    if (!saved) {
      restarting = false;
      return;
    }
    try {
      await api.restartApp();
    } catch (e) {
      restarting = false;
      toast(`Restart failed: ${errText(e)}`, 'error');
    }
  }

  function onBackendDialogKeyDown(event: KeyboardEvent) {
    if (event.key === 'Escape') {
      event.preventDefault();
      closeBackendDialog();
      return;
    }
    if (event.key === 'Tab') {
      const buttons = [laterBtnEl, restartBtnEl].filter(
        (button): button is HTMLButtonElement => button !== undefined,
      );
      if (buttons.length === 0) return;
      const index = buttons.indexOf(document.activeElement as HTMLButtonElement);
      if (event.shiftKey && index <= 0) {
        event.preventDefault();
        buttons[buttons.length - 1]?.focus();
      } else if (!event.shiftKey && (index === -1 || index === buttons.length - 1)) {
        event.preventDefault();
        buttons[0]?.focus();
      }
    }
  }

  function changeVolumes(local: number, remote: number) {
    if (!snap) return;
    snap.settings.local_volume = local;
    snap.settings.remote_volume = remote;
    // Coalesce slider drags to one IPC call per painted frame instead of one
    // per input event (the persistence call on `change` still sends the final value).
    if (volumeFrame !== null) return;
    volumeFrame = requestAnimationFrame(() => {
      volumeFrame = null;
      if (!snap) return;
      void api
        .setVolumes(snap.settings.local_volume, snap.settings.remote_volume)
        .catch((e) => toast(errText(e), 'error'));
    });
  }

  async function attach(app: AppInfo, attachIt: boolean) {
    appsBusy = app.id;
    try {
      apps = await api.attachApp(app.id, app.kind, attachIt);
    } catch (e) {
      toast(errText(e), 'error');
      appsBusy = null;
      await refreshApps();
    } finally {
      appsBusy = null;
    }
  }

  async function exportDebug() {
    // The Debug checkbox saves asynchronously; wait so an immediate click
    // cannot reach the backend before debug_export is persisted.
    await settingsQueue;
    if (!snap?.settings.debug_export) return;
    try {
      const path = await save({
        title: 'Export bubu debug info',
        defaultPath: 'bubu-debug.txt',
        filters: [{ name: 'Text', extensions: ['txt'] }],
      });
      if (!path) return;
      await api.exportDebug(path);
      toast('Debug info exported');
    } catch (e) {
      toast(`Export failed: ${errText(e)}`, 'error');
    }
  }

  $effect(() => {
    const theme = snap?.settings.theme ?? 'default';
    document.documentElement.dataset.theme = theme;
    document.documentElement.dataset.mode = snap?.settings.mode ?? 'dark';
  });

  onMount(() => {
    const unlisteners: UnlistenFn[] = [];
    let disposed = false;
    const track = (un: UnlistenFn) => {
      if (disposed) un();
      else unlisteners.push(un);
    };

    void (async () => {
      await refreshState();
      if (disposed) return;
      await refreshApps();
    })();

    void (async () => {
      try {
        track(
          await listen<NowPlaying[]>('playback', (e) => {
            if (snap) snap.now_playing = e.payload;
          }),
        );
        track(
          await listen<string>('notice', (e) => toast(e.payload, 'error')),
        );
        track(
          await listen('library-changed', () => {
            void refreshState();
          }),
        );
        track(
          await listen('state-changed', () => {
            void refreshState();
          }),
        );
      } catch {
        /* events are optional; the UI still works through polling state */
      }
      // Re-read once listeners are attached: hotkey listeners usually finish
      // after the first render and their state-changed event may have fired
      // before this page could subscribe to it.
      if (!disposed) await refreshState();
    })();

    const settle = setTimeout(() => {
      if (!disposed) void refreshState();
    }, 1500);

    void (async () => {
      try {
        track(
          await getCurrentWebview().onDragDropEvent((event) => {
            if (event.payload.type === 'over' || event.payload.type === 'enter') {
              dragOver = true;
            } else if (event.payload.type === 'drop') {
              dragOver = false;
              if (event.payload.paths.length > 0) void handleImport(event.payload.paths);
            } else {
              dragOver = false;
            }
          }),
        );
      } catch {
        /* drag and drop unsupported */
      }
    })();

    // Only poll while the window is focused; the focus listener below refreshes
    // immediately when the user returns, so a hidden/unfocused window doesn't
    // spawn backend app scans (PulseAudio runs one pactl process per poll).
    const poll = setInterval(() => {
      if (!document.hidden && document.hasFocus() && settingsOpen) void refreshApps();
    }, 5000);

    const onVisible = () => {
      if (!document.hidden && settingsOpen) void refreshApps();
    };
    const onFocus = () => {
      void refreshState();
      if (settingsOpen) void refreshApps();
    };
    document.addEventListener('visibilitychange', onVisible);
    window.addEventListener('focus', onFocus);
    window.addEventListener('keydown', onKeyDownCapture, true);

    return () => {
      disposed = true;
      clearInterval(poll);
      clearTimeout(settle);
      if (volumeFrame !== null) {
        cancelAnimationFrame(volumeFrame);
        volumeFrame = null;
      }
      document.removeEventListener('visibilitychange', onVisible);
      window.removeEventListener('focus', onFocus);
      window.removeEventListener('keydown', onKeyDownCapture, true);
      for (const un of unlisteners) un();
    };
  });
</script>

<svelte:window onpointerdown={onWindowPointerDown} onkeydown={onWindowKeyDown} />

{#if !snap}
  <div class="boot">
    <img src={iconUrl} alt="" />
    <p>loading bubu…</p>
  </div>
{:else}
  <div
    class={{ shell: true, 'settings-open': settingsOpen, capturing: bindingAny }}
    inert={backendDialog !== null}
  >
    <main class="main">
      <header class="panel topbar">
        <div class="topbar-row">
          <div class="brand">
            <img src={iconUrl} alt="bubu logo" />
            <div class="brand-text">
              <h1>bubu</h1>
              <span>soundboard for your virtual microphone</span>
            </div>
          </div>
          <div class="topbar-tools">
            <button
              class="icon-btn"
              onclick={toggleTheme}
              aria-label={isLightMode() ? 'Switch to dark mode' : 'Switch to light mode'}
              title={isLightMode() ? 'Switch to dark mode' : 'Switch to light mode'}
            >
              {#if isLightMode()}
                <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                  <path d="M20.5 14.5A8.5 8.5 0 0 1 9.5 3.5a8.5 8.5 0 1 0 11 11z"></path>
                </svg>
              {:else}
                <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                  <circle cx="12" cy="12" r="4"></circle>
                  <path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M4.93 19.07l1.41-1.41M17.66 6.34l1.41-1.41"></path>
                </svg>
              {/if}
            </button>
            <div class="theme-menu-wrap" bind:this={themeMenuEl}>
              <button
                bind:this={themeBtnEl}
                class={{ 'icon-btn': true, active: themeMenuOpen }}
                onclick={toggleThemeMenu}
                aria-label="Choose theme"
                aria-haspopup="menu"
                aria-expanded={themeMenuOpen}
                aria-controls="theme-menu"
                title="Choose theme"
              >
                <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                  <path d="M12 22a10 10 0 1 1 10-10c0 2.8-2.2 5-5 5h-1.8a1.8 1.8 0 0 0-1.3 3.1c.4.4.6.9.5 1.4-.1.8-.8 1.5-2.4 1.5z"></path>
                  <circle cx="7.5" cy="10.5" r="1"></circle>
                  <circle cx="10.5" cy="6.5" r="1"></circle>
                  <circle cx="15" cy="7" r="1"></circle>
                  <circle cx="18" cy="10.5" r="1"></circle>
                </svg>
              </button>
              <div
                id="theme-menu"
                class={{ 'theme-menu': true, open: themeMenuOpen }}
                role="menu"
                aria-label="Choose theme"
                aria-hidden={!themeMenuOpen}
                inert={!themeMenuOpen}
                onkeydown={onThemeMenuKeyDown}
              >
                {#each THEMES as theme (theme.id)}
                  <button
                    class={{ 'theme-option': true, active: snap.settings.theme === theme.id }}
                    role="menuitemradio"
                    aria-checked={snap.settings.theme === theme.id}
                    onclick={() => selectTheme(theme.id)}
                  >
                    <span>{theme.label}</span>
                    {#if snap.settings.theme === theme.id}
                      <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                        <path d="M20 6 9 17l-5-5"></path>
                      </svg>
                    {/if}
                  </button>
                {/each}
              </div>
            </div>
            <button
              class={{ 'icon-btn': true, active: settingsOpen }}
              onclick={toggleSettings}
              aria-label={settingsOpen ? 'Hide settings' : 'Show settings'}
              aria-controls="settings-panel"
              aria-expanded={settingsOpen}
              title={settingsOpen ? 'Hide settings' : 'Show settings'}
            >
              <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <circle cx="12" cy="12" r="3.2"></circle>
                <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"></path>
              </svg>
            </button>
          </div>
        </div>
        <div class="actions">
          <button class="icon-btn" onclick={chooseFolder} disabled={importBusy || libraryBusy} aria-label="Add folder" title="Add every supported audio file from a folder">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"></path>
              <path d="M12 11v5M9.5 13.5h5"></path>
            </svg>
          </button>
          <button class="icon-btn" onclick={chooseFiles} disabled={importBusy || libraryBusy} aria-label={importBusy ? 'Adding files…' : 'Add audio files'} title="Add individual audio files" aria-busy={importBusy}>
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M14 3H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9z"></path>
              <path d="M14 3v6h6"></path>
              <path d="M12 12v6M9 15h6"></path>
            </svg>
          </button>
          <button
            class="icon-btn danger"
            onclick={clearLibrary}
            disabled={importBusy || libraryBusy || snap.sounds.length === 0}
            aria-label="Clear library"
            title="Remove all imported sounds and delete their library files"
          >
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v5M14 11v5"></path>
            </svg>
          </button>
          <button
            class="icon-btn"
            onclick={refreshLibrary}
            disabled={importBusy || libraryBusy}
            aria-label={libraryBusy ? 'Refreshing library…' : 'Refresh library'}
            title="Rescan the library folder for added or removed files"
            aria-busy={libraryBusy}
          >
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M20 11a8 8 0 0 0-14.8-3.4L3 10M3 5v5h5M4 13a8 8 0 0 0 14.8 3.4L21 14M21 19v-5h-5"></path>
            </svg>
          </button>
          <button
            class="icon-btn"
            onclick={() => (view = view === 'grid' ? 'list' : 'grid')}
            aria-label={view === 'grid' ? 'Switch to list view' : 'Switch to grid view'}
            title={view === 'grid' ? 'Switch to list view' : 'Switch to grid view'}
          >
            {#if view === 'grid'}
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <path d="M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01"></path>
              </svg>
            {:else}
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <rect x="3" y="3" width="7" height="7" rx="1"></rect>
                <rect x="14" y="3" width="7" height="7" rx="1"></rect>
                <rect x="3" y="14" width="7" height="7" rx="1"></rect>
                <rect x="14" y="14" width="7" height="7" rx="1"></rect>
              </svg>
            {/if}
          </button>
          <button class="icon-btn danger" onclick={stopAll} aria-label="Stop all sounds" title="Stop every playing sound">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <rect x="6" y="6" width="12" height="12" rx="2"></rect>
            </svg>
          </button>
        </div>
      </header>

      {#if !snap.backend.available}
        <div class="banner" role="alert">
          <strong>Audio backend unavailable.</strong>
          <span>{snap.backend.error ?? 'PipeWire or PulseAudio was not found.'} Sounds cannot play until this is fixed.</span>
        </div>
      {/if}

      <section class="panel library" aria-label="Sound library">
        <div class="scroll-area">
          {#if snap.sounds.length === 0}
            <div class="empty">
              <p class="empty-title">Your library is empty</p>
              <p class="empty-sub">Add a folder or pick audio files (MP3, WAV, FLAC, OGG, Opus, MKA, M4A, AAC). Files are copied into bubu's offline library.</p>
              <div class="empty-actions">
                <button class="btn accent" onclick={chooseFiles} disabled={importBusy || libraryBusy}>
                  <svg class="btn-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <path d="M14 3H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9z"></path>
                    <path d="M14 3v6h6"></path>
                    <path d="M12 12v6M9 15h6"></path>
                  </svg>
                  ADD FILES
                </button>
                <button class="btn" onclick={chooseFolder} disabled={importBusy || libraryBusy}>
                  <svg class="btn-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"></path>
                    <path d="M12 11v5M9.5 13.5h5"></path>
                  </svg>
                  ADD FOLDER
                </button>
              </div>
              <p class="empty-drop">…or drop audio files anywhere on this window</p>
            </div>
          {:else}
            <div class="sounds {view}">
              {#each snap.sounds as sound (sound.id)}
                <SoundItem
                  {sound}
                  {view}
                  playing={playingIds.has(sound.id)}
                  binding={bindingSound === sound.id}
                  onplay={() => play(sound)}
                  onbind={() => toggleBindSound(sound)}
                  onclear={() => clearSoundKey(sound)}
                  onstop={() => stopSound(sound)}
                  onremove={() => removeSound(sound)}
                />
              {/each}
            </div>
          {/if}
        </div>
      </section>

      <footer class="panel status">
        {#if bindingAny}
          <span class="status-item capture-hint">
            Press any key to bind{bindingSound !== null
              ? ` “${snap.sounds.find((s) => s.id === bindingSound)?.name ?? ''}”`
              : ' STOP ALL'} — click the button again to cancel
          </span>
        {:else}
          <span class="status-item backend" title="Active audio backend">
            <i class={{ dot: true, ok: snap.backend.available }} aria-hidden="true"></i>
            Backend: {snap.backend.available ? snap.backend.label : 'unavailable'}
          </span>
          <span class="status-item keys" title="Active global hotkey backend">
            <i
              class={{ dot: true, ok: snap.hotkeys.status === 'evdev' || snap.hotkeys.status === 'x11' }}
              aria-hidden="true"
            ></i>
            Hotkeys: {snap.hotkeys.status}
          </span>
        {/if}
      </footer>
    </main>

    <aside
      id="settings-panel"
      class="sidebar panel"
      aria-label="Settings and applications"
      aria-hidden={!settingsOpen}
      inert={!settingsOpen}
    >
      <div class="sidebar-scroll">
          <SettingsPanel
            settings={snap.settings}
            bindingStop={bindingStop}
            {apps}
            backendAvailable={snap.backend.available}
            backendBusy={backendBusy}
            backendPending={snap.settings.backend !== snap.backend.preference}
            appsBusy={appsBusy}
            flatpak={snap.flatpak}
            onpatch={patchSettings}
            onvolumes={changeVolumes}
            onbindstop={toggleBindStop}
            onclearstop={clearStopKey}
            onexport={exportDebug}
            onbackend={selectBackend}
            onbackendrestart={openBackendRestartDialog}
            onattach={attach}
            onrefreshapps={() => void refreshApps()}
          />
      </div>
    </aside>
  </div>

  {#if dragOver}
    <div class="drop-overlay" aria-hidden="true">
      <div class="drop-card">
        <strong>Drop audio files to add them</strong>
        <span>{AUDIO_EXTENSIONS.join(' · ')}</span>
      </div>
    </div>
  {/if}

  {#if backendDialog}
    <div class="modal-backdrop">
      <div
        class="restart-dialog"
        role="alertdialog"
        aria-modal="true"
        aria-labelledby="restart-title"
        aria-describedby="restart-desc"
        tabindex="-1"
        onkeydown={onBackendDialogKeyDown}
      >
        <div class="restart-icon" aria-hidden="true">
          <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round">
            <path d="M20.5 12a8.5 8.5 0 1 1-2.5-6"></path>
            <path d="M20.5 4v5h-5"></path>
          </svg>
        </div>
        <h2 id="restart-title">Restart bubu?</h2>
        <p id="restart-desc">
          Switch the audio backend to <strong>{BACKEND_LABELS[backendDialog.to]}</strong>?
          bubu needs to restart to apply this change. Any playing sounds will stop.
        </p>
        <div class="restart-actions">
          <button class="btn" bind:this={laterBtnEl} onclick={closeBackendDialog} disabled={restarting}>
            LATER
          </button>
          <button class="btn accent" bind:this={restartBtnEl} onclick={confirmRestart} disabled={restarting}>
            {restarting ? 'RESTARTING…' : 'RESTART NOW'}
          </button>
        </div>
      </div>
    </div>
  {/if}

  {#if toasts.length > 0}
    <div class="toasts" role="status" aria-live="polite">
      {#each toasts as t (t.id)}
        <div
          class={{ toast: true, error: t.kind === 'error' }}
          in:fly={{ y: 6, duration: motionMs(180), opacity: 0 }}
          out:fade={{ duration: motionMs(130) }}
        >
          {t.text}
        </div>
      {/each}
    </div>
  {/if}
{/if}

<style>
  .boot {
    height: 100%;
    display: grid;
    place-content: center;
    justify-items: center;
    gap: 12px;
    color: var(--muted);
    letter-spacing: 0.06em;
  }

  .boot img {
    width: 72px;
    height: 72px;
    border-radius: 16px;
  }

  .shell {
    --sidebar-w: 330px;
    display: grid;
    grid-template-columns: minmax(0, 1fr) 0px;
    column-gap: 0;
    row-gap: 10px;
    height: 100vh;
    padding: 12px;
    overflow: hidden;
    /* The grid change is applied once; only the sidebar's transform/opacity
       animate, avoiding layout recalculation on every frame. */
  }

  .shell.settings-open {
    grid-template-columns: minmax(0, 1fr) var(--sidebar-w);
    column-gap: 10px;
  }

  .main {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
    min-height: 0;
  }

  .topbar {
    position: relative;
    z-index: 20;
    display: flex;
    flex-direction: column;
    gap: 11px;
    padding: 12px 14px;
    flex: none;
  }

  .topbar-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    min-width: 0;
  }

  .topbar-tools {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: none;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }

  .brand img {
    width: 44px;
    height: 44px;
    border-radius: 11px;
    flex: none;
  }

  .brand-text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .brand h1 {
    margin: 0;
    font-size: 25px;
    line-height: 1.05;
    font-weight: 800;
    letter-spacing: 0.1em;
    text-transform: uppercase;
  }

  .brand-text span {
    margin-top: 3px;
    font-size: 11.5px;
    color: var(--faint);
    letter-spacing: 0.02em;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .theme-menu-wrap {
    position: relative;
  }

  .theme-menu {
    position: absolute;
    top: calc(100% + 6px);
    right: 0;
    z-index: 40;
    min-width: 174px;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 5px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--panel-2);
    box-shadow: var(--shadow);
    transform-origin: top right;
    opacity: 0;
    transform: translateY(-4px) scale(var(--scale-medium, 0.97));
    pointer-events: none;
    transition:
      opacity var(--dropdown-close-dur, 150ms) var(--ease-smooth-out),
      transform var(--dropdown-close-dur, 150ms) var(--ease-smooth-out);
  }

  .theme-menu.open {
    opacity: 1;
    transform: none;
    pointer-events: auto;
    transition:
      opacity var(--dropdown-open-dur, 220ms) var(--ease-smooth-out),
      transform var(--dropdown-open-dur, 220ms) var(--ease-smooth-out);
  }

  .theme-option {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 7px 9px;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--text);
    font-size: 12.5px;
    text-align: left;
    transition:
      background-color 0.1s ease,
      color 0.1s ease;
  }

  .theme-option:hover,
  .theme-option:focus-visible {
    background: var(--lime-dim);
    color: var(--lime);
  }

  .theme-option.active {
    color: var(--lime);
    font-weight: 650;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .banner {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 10px 13px;
    border: 1px solid color-mix(in srgb, var(--gold) 55%, transparent);
    border-radius: var(--radius);
    background: var(--gold-dim);
    color: var(--text);
    font-size: 12.5px;
  }

  .banner strong {
    color: var(--gold);
  }

  .library {
    display: flex;
    flex: 1;
    min-height: 0;
    overflow: hidden;
  }

  /* Always-visible, draggable scrollbar for large libraries. */
  .scroll-area {
    flex: 1;
    min-height: 0;
    overflow-x: hidden;
    overflow-y: scroll;
    overscroll-behavior: contain;
    padding: 10px;
  }

  .sounds.grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(285px, 1fr));
    gap: 10px;
    align-content: start;
    animation: grid-in var(--duration-fast) var(--ease-smooth-out);
  }

  .sounds.list {
    display: flex;
    flex-direction: column;
    gap: 8px;
    animation: list-in var(--duration-fast) var(--ease-smooth-out);
  }

  .empty {
    height: 100%;
    min-height: 260px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    text-align: center;
    gap: 8px;
    padding: 24px;
    border: 1px dashed var(--border);
    border-radius: 10px;
  }

  .empty-title {
    margin: 0;
    font-size: 17px;
    font-weight: 700;
    letter-spacing: 0.02em;
  }

  .empty-sub {
    margin: 0;
    max-width: 440px;
    color: var(--muted);
    font-size: 13px;
    line-height: 1.5;
  }

  .empty-actions {
    display: flex;
    gap: 8px;
    margin-top: 6px;
  }

  .empty-drop {
    margin: 4px 0 0;
    font-size: 11.5px;
    color: var(--faint);
  }

  .status {
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 14px;
    font-size: 11.5px;
    color: var(--muted);
    min-height: 34px;
  }

  .status-item {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }

  .status-item.backend,
  .status-item.keys {
    color: var(--faint);
    font-size: 11px;
  }

  .status-item.backend {
    color: var(--muted);
  }

  .status-item.capture-hint {
    color: var(--gold);
    font-weight: 600;
    letter-spacing: 0.02em;
  }

  .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--gold);
    flex: none;
  }

  .dot.ok {
    background: var(--lime);
  }

  /* Sidebar panel is the grid item and spans the full window height. */
  .sidebar {
    display: flex;
    flex-direction: column;
    width: var(--sidebar-w);
    min-width: var(--sidebar-w);
    min-height: 0;
    height: 100%;
    overflow: hidden;
    opacity: 0;
    transform: translateX(10px);
    visibility: hidden;
    transition:
      opacity var(--duration-quick) var(--ease-out),
      transform var(--duration-quick) var(--ease-out),
      visibility 0s linear var(--duration-quick);
  }

  .shell.settings-open .sidebar {
    opacity: 1;
    transform: none;
    visibility: visible;
    transition:
      opacity var(--duration-fast) var(--ease-out),
      transform var(--duration-fast) var(--ease-smooth-out),
      visibility 0s;
  }

  /* Settings + Applications share one always-visible scrollbar that spans the
     full panel height; transparent track shows the panel background. */
  .sidebar-scroll {
    flex: 1;
    min-height: 0;
    width: 100%;
    overflow-x: hidden;
    overflow-y: scroll;
    overscroll-behavior: contain;
  }

  .drop-overlay {
    position: fixed;
    inset: 0;
    z-index: 50;
    display: grid;
    place-items: center;
    background: color-mix(in srgb, var(--bg) 78%, transparent);
    pointer-events: none;
    animation: drop-in var(--duration-quick) var(--ease-out);
  }

  .drop-card {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    padding: 28px 42px;
    border: 2px dashed var(--lime);
    border-radius: 16px;
    background: var(--panel);
    box-shadow: var(--shadow);
  }

  .drop-card strong {
    font-size: 17px;
  }

  .drop-card span {
    font-family: var(--mono);
    font-size: 11px;
    color: var(--muted);
  }

  .toasts {
    position: fixed;
    right: 16px;
    bottom: 58px;
    z-index: 90;
    display: flex;
    flex-direction: column;
    gap: 8px;
    max-width: min(420px, calc(100vw - 32px));
  }

  .toast {
    padding: 9px 13px;
    border-radius: 8px;
    border: 1px solid color-mix(in srgb, var(--lime) 55%, transparent);
    background: var(--panel-2);
    box-shadow: var(--shadow);
    font-size: 12.5px;
    line-height: 1.4;
    overflow-wrap: anywhere;
  }

  .toast.error {
    border-color: color-mix(in srgb, var(--gold) 65%, transparent);
    color: var(--gold);
  }

  .modal-backdrop {
    position: fixed;
    inset: 0;
    z-index: 80;
    display: grid;
    place-items: center;
    padding: 24px;
    background: color-mix(in srgb, var(--bg) 72%, transparent);
    animation: modal-fade var(--duration-quick) var(--ease-out);
  }

  .restart-dialog {
    width: min(420px, 100%);
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
    padding: 22px 22px 18px;
    border: 1px solid var(--border);
    border-radius: 14px;
    background: var(--panel);
    box-shadow: var(--shadow);
    animation: modal-in var(--duration-fast) var(--ease-smooth-out);
  }

  .restart-icon {
    display: grid;
    place-items: center;
    width: 38px;
    height: 38px;
    border-radius: 10px;
    border: 1px solid color-mix(in srgb, var(--lime) 45%, transparent);
    background: var(--lime-dim);
    color: var(--lime);
  }

  .restart-dialog h2 {
    margin: 2px 0 0;
    font-size: 18px;
    line-height: 1.2;
    letter-spacing: 0.01em;
  }

  .restart-dialog p {
    margin: 0;
    color: var(--muted);
    font-size: 13px;
    line-height: 1.5;
  }

  .restart-dialog p strong {
    color: var(--text);
  }

  .restart-actions {
    display: flex;
    justify-content: flex-end;
    align-self: stretch;
    gap: 8px;
    margin-top: 6px;
  }

  .restart-actions .btn {
    min-width: 104px;
  }

  .capturing :global(.btn:not(.capturing)):not(.danger) {
    opacity: 0.65;
  }

  /* One-shot opacity/transform animations only: no continuous loops and no
     layout-thrashing keyframes. The global reduced-motion rule disables them. */
  @keyframes grid-in {
    from {
      opacity: 0.85;
      transform: translateY(2px);
    }
    to {
      opacity: 1;
      transform: translateY(0);
    }
  }

  @keyframes list-in {
    from {
      opacity: 0.85;
      transform: translateY(2px);
    }
    to {
      opacity: 1;
      transform: translateY(0);
    }
  }

  @keyframes drop-in {
    from {
      opacity: 0;
    }
    to {
      opacity: 1;
    }
  }

  @keyframes modal-fade {
    from {
      opacity: 0;
    }
    to {
      opacity: 1;
    }
  }

  @keyframes modal-in {
    from {
      opacity: 0;
      transform: translateY(8px) scale(0.97);
    }
    to {
      opacity: 1;
      transform: translateY(0) scale(1);
    }
  }

  @media (max-width: 980px) {
    .shell {
      --sidebar-w: 280px;
    }
  }
</style>
