<script lang="ts">
  import type { AppInfo } from '../api';

  let {
    apps,
    backendAvailable,
    busyId,
    onattach,
    onrefresh,
  }: {
    apps: AppInfo[];
    backendAvailable: boolean;
    busyId: string | null;
    onattach: (app: AppInfo, attach: boolean) => void;
    onrefresh: () => void;
  } = $props();

  let recordings = $derived(apps.filter((a) => a.kind === 'recording'));
  let playback = $derived(apps.filter((a) => a.kind === 'playback'));
</script>

<!-- Lives inside SettingsPanel so applications are part of the settings pane.
     Scrolling is handled by the sidebar, not by a nested list. -->
<section class="apps" aria-label="Applications">
  <div class="head">
    <span>APPLICATIONS</span>
    <button class="icon-btn small" onclick={onrefresh} aria-label="Refresh applications" title="Refresh">
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M20 11a8 8 0 0 0-14.8-3.4L3 10M3 5v5h5M4 13a8 8 0 0 0 14.8 3.4L21 14M21 19v-5h-5"></path>
      </svg>
    </button>
  </div>

  {#if !backendAvailable}
    <p class="empty">Connect an audio backend to see applications.</p>
  {:else}
    <div class="lists">
      <div class="group">
        <h3>Microphone users <span class="count">{recordings.length}</span></h3>
        {#if recordings.length === 0}
          <p class="empty">No app is recording right now.</p>
        {:else}
          {#each recordings as app (app.id)}
            {@render row(app)}
          {/each}
        {/if}
      </div>

      <div class="group">
        <h3>Audio output <span class="count">{playback.length}</span></h3>
        {#if playback.length === 0}
          <p class="empty">No app is playing audio right now.</p>
        {:else}
          {#each playback as app (app.id)}
            {@render row(app)}
          {/each}
        {/if}
      </div>
    </div>
    <p class="hint">Attach a mic user to feed it the virtual mic; attach an output app to mix it in.</p>
  {/if}
</section>

{#snippet row(app: AppInfo)}
  <div class={{ app: true, attached: app.attached }}>
    <div class="info">
      <span class={{ dot: true, on: app.attached }} aria-hidden="true"></span>
      <div class="text">
        <span class="name" title={app.name}>{app.name}</span>
        {#if app.binary}
          <span class="sub">{app.binary}{app.pid ? ` · ${app.pid}` : ''}</span>
        {/if}
      </div>
    </div>
    <button
      class={{ btn: true, small: true, accent: app.attached, danger: !app.attached }}
      disabled={busyId === app.id}
      onclick={() => onattach(app, !app.attached)}
      aria-label={app.attached ? `Detach ${app.name}` : `Attach ${app.name}`}
    >
      {busyId === app.id ? '…' : app.attached ? 'DETACH' : 'ATTACH'}
    </button>
  </div>
{/snippet}

<style>
  .apps {
    flex: none;
    border-top: 1px solid var(--border-soft);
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

  .lists {
    padding: 4px 0;
  }

  .group {
    padding: 6px 12px 4px;
  }

  .group + .group {
    border-top: 1px solid var(--border-soft);
    margin-top: 2px;
  }

  h3 {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0 2px 4px;
    font-size: 10.5px;
    font-weight: 700;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--faint);
  }

  .count {
    padding: 0 5px;
    border-radius: 8px;
    background: var(--panel-2);
    color: var(--muted);
    font-family: var(--mono);
    font-size: 10px;
  }

  .empty {
    margin: 2px 2px 4px;
    font-size: 12px;
    color: var(--faint);
  }

  .app {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 4px;
    border-radius: 7px;
  }

  .app:hover {
    background: var(--panel-2);
  }

  .app.attached {
    background: color-mix(in srgb, var(--lime) 8%, transparent);
  }

  .info {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .dot {
    flex: none;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--border);
  }

  .dot.on {
    background: var(--lime);
  }

  .text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .name {
    font-size: 12.5px;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .sub {
    font-family: var(--mono);
    font-size: 10px;
    color: var(--faint);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .hint {
    margin: 0;
    padding: 6px 14px 10px;
    border-top: 1px solid var(--border-soft);
    font-size: 10.5px;
    line-height: 1.4;
    color: var(--faint);
  }
</style>
