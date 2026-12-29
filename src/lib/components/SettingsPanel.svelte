<script lang="ts">
  import type { AppInfo, BackendPref, Settings } from '../api';
  import AppsPanel from './AppsPanel.svelte';
  import BackendSelect from './BackendSelect.svelte';

  let {
    settings,
    bindingStop,
    apps,
    backendAvailable,
    backendBusy,
    backendPending,
    appsBusy,
    flatpak,
    onpatch,
    onvolumes,
    onbindstop,
    onclearstop,
    onexport,
    onbackend,
    onbackendrestart,
    onattach,
    onrefreshapps,
  }: {
    settings: Settings;
    bindingStop: boolean;
    apps: AppInfo[];
    backendAvailable: boolean;
    backendBusy: boolean;
    backendPending: boolean;
    appsBusy: string | null;
    flatpak: boolean;
    onpatch: (patch: Partial<Settings>) => void;
    onvolumes: (local: number, remote: number) => void;
    onbindstop: () => void;
    onclearstop: () => void;
    onexport: () => void;
    onbackend: (backend: BackendPref) => void | Promise<void>;
    onbackendrestart: () => void;
    onattach: (app: AppInfo, attach: boolean) => void;
    onrefreshapps: () => void;
  } = $props();

  function num(e: Event): number {
    return Number((e.currentTarget as HTMLInputElement).value);
  }

  function checked(e: Event): boolean {
    return (e.currentTarget as HTMLInputElement).checked;
  }
</script>

<!-- One scroll container (the sidebar) holds both settings and applications;
     the gear button in the top bar shows/hides it. -->
<section class="settings" aria-label="Settings">
  <div class="head"><span>SETTINGS</span></div>

  <div class="body">
    <div class="group">
      <label class="slider-row" for="local-vol">
        <span class="label-line">
          <span>Local Volume</span>
          <span class="value">{settings.local_volume}%</span>
        </span>
        <input
          id="local-vol"
          type="range"
          min="0"
          max="100"
          step="1"
          value={settings.local_volume}
          style={`--pct: ${settings.local_volume}%`}
          oninput={(e) => onvolumes(num(e), settings.remote_volume)}
          onchange={(e) => onpatch({ local_volume: num(e) })}
        />
      </label>

      <label class="slider-row" for="remote-vol">
        <span class="label-line">
          <span>Remote Volume</span>
          <span class="value">{settings.remote_volume}%</span>
        </span>
        <input
          id="remote-vol"
          type="range"
          min="0"
          max="100"
          step="1"
          value={settings.remote_volume}
          style={`--pct: ${settings.remote_volume}%`}
          oninput={(e) => onvolumes(settings.local_volume, num(e))}
          onchange={(e) => onpatch({ remote_volume: num(e) })}
        />
      </label>
    </div>

    <div class="group checks">
      <label class="check">
        <input type="checkbox" checked={settings.allow_overlap} onchange={(e) => onpatch({ allow_overlap: checked(e) })} />
        <span class="box" aria-hidden="true"></span>
        <span>Allow Sound Overlapping</span>
      </label>
      <label class="check" title="Let more than one playback app feed the virtual mic at the same time">
        <input
          type="checkbox"
          checked={settings.allow_multiple_output_apps}
          onchange={(e) => onpatch({ allow_multiple_output_apps: checked(e) })}
        />
        <span class="box" aria-hidden="true"></span>
        <span>Allow multiple output apps</span>
      </label>
      <label class="check" title="The virtual microphone carries your real microphone plus bubu sounds">
        <input
          type="checkbox"
          checked={settings.mic_passthrough}
          onchange={(e) => onpatch({ mic_passthrough: checked(e) })}
        />
        <span class="box" aria-hidden="true"></span>
        <span>Microphone in virtual mic</span>
      </label>
    </div>

    <div class="group stack">
      <div class="stop-key">
        <button
          class={{ btn: true, grow: true, capturing: bindingStop }}
          onclick={onbindstop}
          title={bindingStop ? 'Click again to cancel' : 'Click, then press any key'}
        >
          {#if bindingStop}
            PRESS A KEY…
          {:else}
            STOP HOTKEY
          {/if}
        </button>
        {#if settings.stop_hotkey}
          <span class="chip accent">{settings.stop_hotkey.label}</span>
          <button class="btn small danger clear-key" onclick={onclearstop} aria-label="Clear stop hotkey">×</button>
        {/if}
      </div>

      <BackendSelect
        value={settings.backend}
        onChange={onbackend}
        disabled={backendBusy}
        pending={backendPending}
        {flatpak}
        onRestart={onbackendrestart}
      />
    </div>

    <div class="group checks">
      <label class="check">
        <input
          type="checkbox"
          checked={settings.minimize_to_tray}
          onchange={(e) => onpatch({ minimize_to_tray: checked(e) })}
        />
        <span class="box" aria-hidden="true"></span>
        <span>Minimize to tray</span>
      </label>
      <label class="check" title="GPU accelerated WebKitGTK compositing. Applies on next start.">
        <input
          type="checkbox"
          checked={settings.hardware_acceleration}
          onchange={(e) => onpatch({ hardware_acceleration: checked(e) })}
        />
        <span class="box" aria-hidden="true"></span>
        <span>Hardware acceleration <em>(restart)</em></span>
      </label>
      <label class="check" title="Enables exporting a text debug report">
        <input
          type="checkbox"
          checked={settings.debug_export}
          onchange={(e) => onpatch({ debug_export: checked(e) })}
        />
        <span class="box" aria-hidden="true"></span>
        <span>Debug (allow text export)</span>
      </label>
      {#if settings.debug_export}
        <button class="btn small" onclick={onexport}>EXPORT DEBUG INFO</button>
      {/if}
    </div>
  </div>

  <AppsPanel
    {apps}
    {backendAvailable}
    busyId={appsBusy}
    {onattach}
    onrefresh={onrefreshapps}
  />
</section>

<style>
  .settings {
    flex: none;
    display: flex;
    flex-direction: column;
  }

  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 9px 14px;
    border-bottom: 1px solid var(--border-soft);
    color: var(--lime);
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.14em;
  }

  .body {
    display: flex;
    flex-direction: column;
  }

  .group {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 14px;
    border-bottom: 1px solid var(--border-soft);
  }

  .group:last-child {
    border-bottom: 0;
  }

  .group.stack {
    gap: 7px;
  }

  .slider-row {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .label-line {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    font-size: 13px;
  }

  .value {
    font-family: var(--mono);
    font-size: 11px;
    color: var(--lime);
  }

  input[type='range'] {
    -webkit-appearance: none;
    appearance: none;
    width: 100%;
    height: 5px;
    margin: 4px 0;
    border-radius: 3px;
    background: linear-gradient(
      to right,
      var(--lime) var(--pct, 0%),
      color-mix(in srgb, var(--lime) 22%, var(--border)) var(--pct, 0%)
    );
    accent-color: var(--lime);
    outline-offset: 6px;
  }

  input[type='range']::-webkit-slider-thumb {
    -webkit-appearance: none;
    appearance: none;
    width: 14px;
    height: 14px;
    border-radius: 50%;
    background: var(--lime);
    border: 2px solid var(--panel);
    box-shadow: 0 0 0 1px var(--lime);
  }

  .checks {
    gap: 8px;
  }

  .check {
    display: flex;
    align-items: center;
    gap: 9px;
    position: relative;
    font-size: 13px;
    cursor: pointer;
  }

  .check input {
    position: absolute;
    opacity: 0;
    width: 1px;
    height: 1px;
  }

  .check .box {
    flex: none;
    width: 15px;
    height: 15px;
    border-radius: 4px;
    border: 1.5px solid var(--border);
    display: grid;
    place-items: center;
    transition:
      border-color var(--duration-quick) ease,
      background-color var(--duration-quick) ease,
      transform var(--press-release) var(--ease-smooth-out);
  }

  .check:active .box {
    transform: scale(0.92);
    transition-duration: var(--press-dur);
  }

  .check input:checked + .box {
    border-color: var(--lime);
    background: var(--lime);
  }

  .check input:checked + .box::after {
    content: '';
    width: 7px;
    height: 4px;
    border-left: 2px solid var(--panel);
    border-bottom: 2px solid var(--panel);
    transform: rotate(-45deg) translateY(-1px);
    animation: check-pop var(--duration-quick) var(--ease-smooth-out);
  }

  @keyframes check-pop {
    from {
      opacity: 0.3;
      transform: rotate(-45deg) translateY(-1px) scale(0.5);
    }
    to {
      opacity: 1;
      transform: rotate(-45deg) translateY(-1px) scale(1);
    }
  }

  .check input:focus-visible + .box {
    outline: 2px solid var(--lime);
    outline-offset: 2px;
  }

  .check em {
    font-style: normal;
    color: var(--faint);
    font-size: 11px;
  }

  .stop-key {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .grow {
    flex: 1;
    min-width: 0;
  }

  .clear-key {
    padding: 5px 8px;
    font-size: 13px;
    letter-spacing: 0;
  }

  input[type='range']::-webkit-slider-thumb {
    transition: transform var(--press-release) var(--ease-smooth-out);
  }

  input[type='range']:active::-webkit-slider-thumb {
    transform: scale(1.12);
    transition-duration: var(--press-dur);
  }
</style>
