<script lang="ts">
  import { onMount, tick } from 'svelte';
  import type { BackendPref } from '../api';

  type BackendOption = { id: BackendPref; label: string; description: string };

  const OPTIONS: BackendOption[] = [
    { id: 'auto', label: 'Auto', description: 'Prefer PipeWire, fall back to PulseAudio' },
    { id: 'pipewire', label: 'PipeWire', description: 'Native low-latency PipeWire engine' },
    { id: 'pulseaudio', label: 'PulseAudio', description: 'PulseAudio engine via pactl / libpulse' },
  ];
  const FLATPAK_OPTIONS: BackendOption[] = [
    { id: 'auto', label: 'Auto', description: 'PulseAudio via the Flatpak sandbox' },
    { id: 'pulseaudio', label: 'PulseAudio', description: 'PulseAudio engine via pactl / libpulse' },
  ];

  let {
    value,
    onChange,
    disabled = false,
    pending = false,
    flatpak = false,
    onRestart,
  }: {
    value: BackendPref;
    onChange: (value: BackendPref) => void | Promise<void>;
    disabled?: boolean;
    pending?: boolean;
    flatpak?: boolean;
    onRestart?: () => void;
  } = $props();

  let open = $state(false);
  let wrap = $state<HTMLDivElement>();
  let trigger = $state<HTMLButtonElement>();
  let menu = $state<HTMLDivElement>();

  const options = $derived(flatpak ? FLATPAK_OPTIONS : OPTIONS);
  const current = $derived(options.find((option) => option.id === value) ?? options[0]);

  function focusOption(index: 'active' | 'first' | 'last' = 'active') {
    void tick().then(() => {
      const options = Array.from(menu?.querySelectorAll<HTMLButtonElement>('.backend-option') ?? []);
      if (options.length === 0) return;
      const target =
        index === 'first'
          ? options[0]
          : index === 'last'
            ? options[options.length - 1]
            : (menu?.querySelector<HTMLButtonElement>('.backend-option.active') ?? options[0]);
      target?.focus();
    });
  }

  function close(restoreFocus = false) {
    if (!open) return;
    open = false;
    if (restoreFocus) void tick().then(() => trigger?.focus());
  }

  function openMenu(index: 'active' | 'first' | 'last' = 'active') {
    if (disabled) return;
    open = true;
    focusOption(index);
  }

  function toggle() {
    if (disabled) return;
    if (open) close(true);
    else openMenu();
  }

  function select(id: BackendPref) {
    const changed = id !== value;
    open = false;
    void tick().then(() => trigger?.focus());
    if (changed) void onChange(id);
  }

  function onTriggerKeyDown(event: KeyboardEvent) {
    if (disabled) return;
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      openMenu(event.key === 'ArrowUp' ? 'last' : 'first');
    } else if (event.key === 'Escape') {
      close(true);
    }
  }

  function onMenuKeyDown(event: KeyboardEvent) {
    if (!open) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      close(true);
      return;
    }
    if (event.key === 'Tab') {
      // Let focus leave the menu normally, but reset the menu state.
      close(false);
      return;
    }
    const options = Array.from(menu?.querySelectorAll<HTMLButtonElement>('.backend-option') ?? []);
    if (options.length === 0) return;
    const index = options.indexOf(document.activeElement as HTMLButtonElement);
    let next: number | null = null;
    if (event.key === 'ArrowDown') next = (index + 1) % options.length;
    else if (event.key === 'ArrowUp') next = (index - 1 + options.length) % options.length;
    else if (event.key === 'Home') next = 0;
    else if (event.key === 'End') next = options.length - 1;
    if (next !== null) {
      event.preventDefault();
      options[next]?.focus();
    }
  }

  $effect(() => {
    if (disabled && open) open = false;
  });

  onMount(() => {
    const onPointerDown = (event: PointerEvent) => {
      if (!open) return;
      if (wrap && event.target instanceof Node && wrap.contains(event.target)) return;
      close(false);
    };
    document.addEventListener('pointerdown', onPointerDown, true);
    return () => document.removeEventListener('pointerdown', onPointerDown, true);
  });
</script>

<div class="backend-select" bind:this={wrap}>
  <div class="backend-row">
    <span class="backend-title">Audio backend</span>
    <div class="backend-control">
      <button
        bind:this={trigger}
        id="backend-trigger"
        type="button"
        class={{ trigger: true, open, pending }}
        onclick={toggle}
        onkeydown={onTriggerKeyDown}
        disabled={disabled}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls="backend-menu"
        title="Choose the audio backend (restart required)"
      >
        <svg class="backend-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" aria-hidden="true">
          <path d="M4 10v4M8 7v10M12 4v16M16 7v10M20 10v4"></path>
        </svg>
        <span class="trigger-label">{current.label}</span>
        <svg class="chevron" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="m6 9 6 6 6-6"></path>
        </svg>
      </button>

      <div
        id="backend-menu"
        bind:this={menu}
        class={{ menu: true, open }}
        role="menu"
        aria-label="Audio backend"
        aria-hidden={!open}
        inert={!open}
        onkeydown={onMenuKeyDown}
      >
        {#each options as option (option.id)}
          <button
            type="button"
            class={{ 'backend-option': true, active: value === option.id }}
            role="menuitemradio"
            aria-checked={value === option.id}
            onclick={() => select(option.id)}
          >
            <span class="option-text">
              <span class="option-name">{option.label}</span>
              <span class="option-desc">{option.description}</span>
            </span>
            {#if value === option.id}
              <svg class="option-check" viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <path d="M20 6 9 17l-5-5"></path>
              </svg>
            {/if}
          </button>
        {/each}
      </div>
    </div>
  </div>
  {#if pending}
    <button type="button" class="pending-note" onclick={() => onRestart?.()} title="Restart bubu to apply this backend">
      <i aria-hidden="true"></i>
      <span>Restart bubu to apply {current.label}</span>
      <svg viewBox="0 0 24 24" width="11" height="11" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M20.5 12a8.5 8.5 0 1 1-2.5-6"></path>
        <path d="M20.5 4v5h-5"></path>
      </svg>
    </button>
  {/if}
</div>

<style>
  .backend-select {
    display: flex;
    flex-direction: column;
    gap: 5px;
    font-size: 13px;
  }

  .backend-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }

  .backend-title {
    color: var(--text);
  }

  .backend-control {
    position: relative;
    flex: none;
  }

  .trigger {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 124px;
    padding: 5px 7px 5px 8px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--field);
    color: var(--text);
    font-size: 12px;
    font-weight: 650;
    letter-spacing: 0.01em;
    transition:
      border-color var(--press-hover-out) ease,
      background-color var(--press-hover-out) ease,
      color var(--press-hover-out) ease,
      transform var(--press-release) var(--ease-smooth-out);
  }

  .trigger:hover:not(:disabled),
  .trigger.open {
    border-color: var(--lime);
    color: var(--lime);
    background: color-mix(in srgb, var(--lime-dim) 65%, var(--field));
    transition-duration: var(--press-hover-in), var(--press-hover-in), var(--press-hover-in), var(--press-release);
  }

  .trigger:active:not(:disabled) {
    transform: translateY(1px) scale(var(--press-scale));
    transition-duration: var(--press-hover-in), var(--press-hover-in), var(--press-hover-in), var(--press-dur);
  }

  .trigger.pending {
    border-color: color-mix(in srgb, var(--gold) 55%, var(--border));
  }

  .backend-icon {
    width: 14px;
    height: 14px;
    color: var(--lime);
    flex: none;
  }

  .trigger-label {
    flex: 1;
    text-align: left;
  }

  .chevron {
    width: 13px;
    height: 13px;
    color: var(--faint);
    flex: none;
    transition: transform var(--duration-quick) var(--ease-smooth-out);
  }

  .trigger.open .chevron {
    transform: rotate(180deg);
  }

  .menu {
    position: absolute;
    top: calc(100% + 6px);
    right: 0;
    z-index: 60;
    width: 236px;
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

  .menu.open {
    opacity: 1;
    transform: none;
    pointer-events: auto;
    transition:
      opacity var(--dropdown-open-dur, 220ms) var(--ease-smooth-out),
      transform var(--dropdown-open-dur, 220ms) var(--ease-smooth-out);
  }

  .backend-option {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    width: 100%;
    padding: 7px 8px;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: var(--text);
    text-align: left;
    transition:
      background-color var(--duration-quick) ease,
      color var(--duration-quick) ease;
  }

  .backend-option:hover,
  .backend-option:focus-visible {
    background: var(--lime-dim);
    color: var(--lime);
  }

  .backend-option.active .option-name {
    color: var(--lime);
    font-weight: 700;
  }

  .option-text {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }

  .option-name {
    font-size: 12.5px;
    font-weight: 600;
  }

  .option-desc {
    font-size: 10.5px;
    line-height: 1.25;
    color: var(--faint);
    white-space: normal;
  }

  .option-check {
    flex: none;
    color: var(--lime);
  }

  .pending-note {
    display: inline-flex;
    align-items: center;
    align-self: flex-start;
    gap: 5px;
    margin: 0;
    padding: 2px 4px 2px 0;
    border: 0;
    border-radius: 4px;
    background: transparent;
    color: var(--gold);
    font-size: 10.5px;
    letter-spacing: 0.01em;
    transition:
      color var(--duration-quick) ease,
      background-color var(--duration-quick) ease;
  }

  .pending-note:hover {
    color: var(--gold);
    background: var(--gold-dim);
  }

  .pending-note i {
    width: 5px;
    height: 5px;
    border-radius: 50%;
    background: var(--gold);
    flex: none;
  }
</style>
