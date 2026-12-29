<script lang="ts">
  import type { Sound } from '../api';

  let {
    sound,
    view = 'grid',
    playing = false,
    binding = false,
    onplay,
    onbind,
    onclear,
    onstop,
    onremove,
  }: {
    sound: Sound;
    view?: 'grid' | 'list';
    playing?: boolean;
    binding?: boolean;
    onplay: () => void;
    onbind: () => void;
    onclear: () => void;
    onstop: () => void;
    onremove: () => void;
  } = $props();

  function duration(ms: number): string {
    if (!ms) return '--:--';
    const total = Math.round(ms / 1000);
    const m = Math.floor(total / 60);
    const s = total % 60;
    return `${m}:${s.toString().padStart(2, '0')}`;
  }
</script>

<article class={{ sound: true, list: view === 'list', playing }}>
  <div class="sound-head">
    <button class="name" onclick={onplay} title="Play {sound.name}">
      <span class="play-dot" aria-hidden="true"></span>
      <span class="name-text">{sound.name}</span>
    </button>
    <div class="meta">
      <span class="duration">{duration(sound.duration_ms)}</span>
      {#if sound.hotkey}
        <span class="chip accent key" title="Global hotkey: {sound.hotkey.label}">{sound.hotkey.label}</span>
      {/if}
      <button class="remove" onclick={onremove} aria-label="Remove {sound.name}" title="Remove from library">×</button>
    </div>
  </div>
  <div class="sound-foot">
    <span class="state" aria-live="polite">
      {#if binding}PRESS A KEY…{:else if playing}PLAYING{:else if sound.hotkey}BOUND{:else}UNBOUND{/if}
    </span>
    <div class="controls">
      <button
        class={{ 'icon-btn': true, small: true, active: !!sound.hotkey && !binding, capturing: binding }}
        onclick={onbind}
        aria-label={binding ? 'Cancel key binding' : `Bind a key to ${sound.name}`}
        title={binding ? 'Click again to cancel' : 'Bind a global key'}
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <rect x="2.5" y="6" width="19" height="12" rx="2"></rect>
          <path d="M6 10h.01M9 10h.01M12 10h.01M15 10h.01M18 10h.01M8 14h8"></path>
        </svg>
      </button>
      <button
        class="icon-btn small"
        onclick={onclear}
        disabled={!sound.hotkey}
        aria-label="Clear hotkey for {sound.name}"
        title="Clear hotkey"
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <circle cx="12" cy="12" r="9"></circle>
          <path d="m9 9 6 6M15 9l-6 6"></path>
        </svg>
      </button>
      <button class="icon-btn small danger" onclick={onstop} aria-label="Stop {sound.name}" title="Stop">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <rect x="6" y="6" width="12" height="12" rx="2"></rect>
        </svg>
      </button>
    </div>
  </div>
</article>

<style>
  .sound {
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    gap: 14px;
    min-height: 116px;
    padding: 13px 14px 12px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--card);
    transition:
      border-color var(--duration-quick) var(--ease-out),
      background-color var(--duration-quick) var(--ease-out),
      transform var(--duration-quick) var(--ease-smooth-out);
  }

  .sound:hover {
    border-color: color-mix(in srgb, var(--lime) 55%, var(--border));
    transform: translateY(-1px);
  }

  .sound.playing {
    border-color: var(--lime);
    background: color-mix(in srgb, var(--lime) 8%, var(--card));
    box-shadow: 0 0 0 1px color-mix(in srgb, var(--lime) 35%, transparent) inset;
    transform: none;
  }

  .sound-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 8px;
  }

  .name {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    padding: 0;
    border: 0;
    background: none;
    text-align: left;
    font-size: 15px;
    font-weight: 650;
    letter-spacing: 0.01em;
  }

  .name:hover .name-text {
    color: var(--lime);
  }

  .play-dot {
    flex: none;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--border);
    transition: background-color 0.12s ease;
  }

  .sound.playing .play-dot {
    background: var(--lime);
    animation: dot-pop var(--duration-fast) var(--ease-smooth-out);
  }

  .name-text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    transition: color 0.12s ease;
  }

  .meta {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: none;
  }

  .duration {
    font-family: var(--mono);
    font-size: 11px;
    color: var(--faint);
  }

  .remove {
    width: 22px;
    height: 22px;
    padding: 0;
    border: 0;
    border-radius: 5px;
    background: transparent;
    color: var(--faint);
    font-size: 16px;
    line-height: 1;
    opacity: 0;
    transition:
      opacity 0.12s ease,
      color 0.12s ease,
      background-color 0.12s ease;
  }

  .sound:hover .remove,
  .remove:focus-visible {
    opacity: 1;
  }

  .remove:hover {
    color: var(--gold);
    background: var(--gold-dim);
  }

  .sound-foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .state {
    font-family: var(--mono);
    font-size: 10px;
    letter-spacing: 0.08em;
    color: var(--faint);
    white-space: nowrap;
  }

  .sound.playing .state {
    color: var(--lime);
  }

  .controls {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  /* List view: single row */
  .sound.list {
    flex-direction: row;
    align-items: center;
    min-height: 0;
    padding: 10px 14px;
    gap: 12px;
  }

  .sound.list .sound-head {
    flex: 1;
    align-items: center;
    min-width: 0;
  }

  .sound.list .name {
    flex: 1;
    min-width: 0;
  }

  .sound.list .sound-foot {
    flex: none;
    gap: 10px;
  }

  .sound.list .state {
    display: none;
  }

  /* One-shot feedback when playback starts; no continuous pulse loop. */
  @keyframes dot-pop {
    from {
      opacity: 0.4;
      transform: scale(0.6);
    }
    to {
      opacity: 1;
      transform: scale(1);
    }
  }
</style>
