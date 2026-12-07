<script module lang="ts">
  let nextSelectId = 0;
</script>

<script lang="ts">
  import { onDestroy, onMount, tick } from "svelte";
  import ProviderIcon from "$lib/components/ProviderIcon.svelte";

  interface Option {
    value: string;
    label: string;
    displayLabel?: string;
    group?: string;
    searchTerms?: string; // Additional terms to search by (e.g., English name)
    icon?: string; // Flag emoji or icon
    provider?: string; // Provider ID for showing provider logo
  }

  interface Props {
    options: Option[];
    value: string;
    onchange: (value: string) => void;
    placeholder?: string;
    className?: string;
    noResultsText?: string;
    onfocus?: () => void;
    disabled?: boolean;
    placement?: "up" | "down";
    compact?: boolean;
    portal?: boolean;
    searchable?: boolean;
    ariaLabel?: string;
  }

  let {
    options,
    value,
    onchange,
    placeholder = "Select...",
    className = "",
    noResultsText = "No results",
    onfocus,
    disabled = false,
    placement = "down",
    compact = false,
    portal = false,
    searchable = true,
    ariaLabel,
  }: Props = $props();

  const uid = `searchable-select-${++nextSelectId}`;
  const listboxId = `${uid}-listbox`;
  const optionId = (index: number) => `${uid}-option-${index}`;

  let isOpen = $state(false);
  let searchQuery = $state("");
  let highlightedIndex = $state(0);
  let inputElement = $state<HTMLInputElement | null>(null);
  let dropdownElement = $state<HTMLDivElement | null>(null);
  let containerElement = $state<HTMLDivElement | null>(null);

  let selectedOption = $derived(options.find((opt) => opt.value === value));

  function iconMarkup(icon: string | undefined): string | null {
    if (!icon) return null;
    const trimmed = icon.trim();
    if (trimmed.startsWith("<")) return trimmed;
    // Region-indicator flag emoji depend on the host OS emoji font. Windows
    // WebView2 can render these as their fallback letters (for example GB).
    // Draw flags from bundled inline SVG instead, so every packaged build is stable.
    const regionalIndicators = [...trimmed].filter((char) => /\p{Regional_Indicator}/u.test(char));
    if (regionalIndicators.length !== 2) return null;
    const countryCode = regionalIndicators
      .map((char) => String.fromCharCode(char.codePointAt(0)! - 0x1f1e6 + 65))
      .join("")
      .toLowerCase();
    return `<img src="/flags/${countryCode}.svg" alt="" class="language-flag" />`;
  }

  let displayValue = $derived.by(() => {
    if (isOpen && searchable) return searchQuery;
    if (!selectedOption) return "";
    return iconMarkup(selectedOption.icon)
      ? (selectedOption.displayLabel ?? selectedOption.label)
      : `${selectedOption.icon || ""} ${selectedOption.displayLabel ?? selectedOption.label}`.trim();
  });

  let filteredOptions = $derived.by(() => {
    if (!searchable || !searchQuery.trim()) return options;
    const query = searchQuery.toLowerCase().trim();
    return options.filter((opt) => {
      const labelMatch = opt.label.toLowerCase().includes(query);
      const searchMatch = opt.searchTerms?.toLowerCase().includes(query);
      return labelMatch || searchMatch;
    });
  });

  let activeDescendantId = $derived(
    isOpen && filteredOptions[highlightedIndex] ? optionId(highlightedIndex) : undefined,
  );

  $effect(() => {
    if (filteredOptions.length > 0) {
      highlightedIndex = 0;
    }
  });

  $effect(() => {
    if (disabled && isOpen) {
      isOpen = false;
      searchQuery = "";
    }
  });

  async function handleFocus() {
    if (disabled) return;
    isOpen = true;
    searchQuery = "";
    // Start with the currently selected option highlighted and visible
    const selectedIdx = options.findIndex((opt) => opt.value === value);
    highlightedIndex = selectedIdx >= 0 ? selectedIdx : 0;
    if (onfocus) {
      onfocus();
    }
    await tick();
    scrollToHighlighted();
  }

  function handleBlur(e: FocusEvent) {
    if (disabled) return;
    // Delay to allow click on option
    setTimeout(() => {
      if (!containerElement?.contains(document.activeElement) && !dropdownElement?.contains(document.activeElement)) {
        isOpen = false;
        searchQuery = "";
      }
    }, 150);
  }

  function handleInput(e: Event) {
    if (disabled || !searchable) return;
    const target = e.target as HTMLInputElement;
    searchQuery = target.value;
    isOpen = true;
  }

  function handleKeydown(e: KeyboardEvent) {
    if (disabled) return;
    if (!isOpen) {
      if (e.key === "Enter" || e.key === "ArrowDown" || e.key === "ArrowUp") {
        isOpen = true;
        e.preventDefault();
      }
      return;
    }

    switch (e.key) {
      case "ArrowDown":
        e.preventDefault();
        highlightedIndex = Math.min(
          highlightedIndex + 1,
          filteredOptions.length - 1,
        );
        scrollToHighlighted();
        break;
      case "ArrowUp":
        e.preventDefault();
        highlightedIndex = Math.max(highlightedIndex - 1, 0);
        scrollToHighlighted();
        break;
      case "Enter":
        e.preventDefault();
        if (filteredOptions[highlightedIndex]) {
          selectOption(filteredOptions[highlightedIndex]);
        }
        break;
      case "Escape":
        isOpen = false;
        searchQuery = "";
        inputElement?.blur();
        break;
      case "Tab":
        isOpen = false;
        searchQuery = "";
        break;
    }
  }

  function scrollToHighlighted() {
    if (dropdownElement) {
      const highlighted = dropdownElement.querySelector(
        `[data-index="${highlightedIndex}"]`,
      );
      if (highlighted instanceof HTMLElement) {
        const top = highlighted.offsetTop;
        const bottom = top + highlighted.offsetHeight;
        if (top < dropdownElement.scrollTop) dropdownElement.scrollTop = top;
        else if (bottom > dropdownElement.scrollTop + dropdownElement.clientHeight) {
          dropdownElement.scrollTop = bottom - dropdownElement.clientHeight;
        }
      }
    }
  }

  function selectOption(opt: Option) {
    onchange(opt.value);
    isOpen = false;
    searchQuery = "";
    inputElement?.blur();
  }

  // Escape a modal's scroll clipping while keeping the menu anchored to its input.
  function placeMenu(node: HTMLDivElement) {
    if (!portal) return;
    const anchor = containerElement || node.parentElement;
    document.body.appendChild(node);
    function position() {
      if (!anchor?.isConnected) return;
      const bounds = anchor.getBoundingClientRect();
      const gap = 4;
      Object.assign(node.style, {
        position: "fixed", left: `${bounds.left}px`, right: "auto",
        width: `${bounds.width}px`, marginTop: "0", marginBottom: "0",
        top: placement === "down" ? `${bounds.bottom + gap}px` : "auto",
        bottom: placement === "up" ? `${window.innerHeight - bounds.top + gap}px` : "auto",
        maxHeight: `${Math.max(1, Math.min(280, (placement === "down" ? window.innerHeight - bounds.bottom : bounds.top) - gap - 8))}px`,
      });
    }
    position();
    window.addEventListener("scroll", position, true);
    window.addEventListener("resize", position);
    return { destroy() {
      window.removeEventListener("scroll", position, true);
      window.removeEventListener("resize", position);
      node.remove();
    } };
  }

  function handleClickOutside(e: Event) {
    if (containerElement && !containerElement.contains(e.target as Node) && !dropdownElement?.contains(e.target as Node)) {
      isOpen = false;
      searchQuery = "";
    }
  }

  onMount(() => {
    document.addEventListener("pointerdown", handleClickOutside, true);
    document.addEventListener("click", handleClickOutside, true);
  });

  onDestroy(() => {
    document.removeEventListener("pointerdown", handleClickOutside, true);
    document.removeEventListener("click", handleClickOutside, true);
  });
</script>

<div
  class="relative {className}"
  style:z-index={isOpen ? 50 : "auto"}
  bind:this={containerElement}
>
  <div class="relative">
    {#if selectedOption?.provider && !isOpen}
      <div class="absolute start-3 top-1/2 -translate-y-1/2 pointer-events-none z-10">
        <ProviderIcon provider={selectedOption.provider} size="w-5.5 h-5.5" glyph="w-3.5 h-3.5" rounded="rounded-md" />
      </div>
    {/if}
    {#if selectedOption?.icon && !isOpen}
      {#if iconMarkup(selectedOption.icon)}
        <div class="absolute start-3 top-1/2 -translate-y-1/2 pointer-events-none z-10 text-gray-400 flex items-center justify-center">
          {@html iconMarkup(selectedOption.icon)!}
        </div>
      {/if}
    {/if}
    <input
      bind:this={inputElement}
      type="text"
      role="combobox"
      aria-autocomplete="list"
      aria-expanded={isOpen}
      aria-controls={isOpen ? listboxId : undefined}
      aria-activedescendant={activeDescendantId}
      aria-label={ariaLabel ?? placeholder}
      class:compact
      value={displayValue}
      oninput={handleInput}
      onfocus={handleFocus}
      onblur={handleBlur}
      onkeydown={handleKeydown}
      {placeholder}
      readonly={!searchable}
      disabled={disabled}
      class="searchable-select-input w-full disabled:opacity-50 disabled:cursor-not-allowed disabled:bg-white/[0.02] {!searchable ? 'cursor-pointer select-none' : ''}"
      style:padding-inline-start={(selectedOption?.provider || (selectedOption?.icon && iconMarkup(selectedOption.icon))) && !isOpen ? "38px" : ""}
      autocomplete="off"
    />
    <button
      type="button"
      aria-label={ariaLabel ?? placeholder}
      aria-expanded={isOpen}
      aria-controls={isOpen ? listboxId : undefined}
      {disabled}
      onpointerdown={(event) => event.preventDefault()}
      onclick={() => {
        if (isOpen) {
          isOpen = false;
          searchQuery = "";
          inputElement?.blur();
        } else {
          inputElement?.focus();
        }
      }}
      class="absolute end-1 top-1/2 -translate-y-1/2 flex h-9 w-9 items-center justify-center text-gray-400 transition-transform duration-200 {isOpen
        ? 'rotate-180'
        : ''}"
    >
      <svg
        aria-hidden="true"
        class="w-4 h-4"
        fill="none"
        stroke="currentColor"
        viewBox="0 0 24 24"
      >
        <path
          stroke-linecap="round"
          stroke-linejoin="round"
          stroke-width="2"
          d="M19 9l-7 7-7-7"
        />
      </svg>
    </button>
  </div>

  {#if isOpen}
    <div
      bind:this={dropdownElement}
      use:placeMenu
      id={listboxId}
      role="listbox"
      aria-label={ariaLabel ?? placeholder}
      class="searchable-select-dropdown"
      class:opens-up={placement === "up"}
      style="background: var(--control-menu-bg, var(--surface)); backdrop-filter: none; -webkit-backdrop-filter: none"
    >
      {#if filteredOptions.length === 0}
        <div class="px-4 py-3 text-gray-500 text-sm text-center" role="status">
          {noResultsText}
        </div>
      {:else}
        {#each filteredOptions as option, index}
          {#if option.group && (index === 0 || filteredOptions[index - 1].group !== option.group)}
            <div class="px-4 py-2 text-[10px] font-semibold uppercase tracking-wide text-gray-500 border-t border-white/10" role="presentation">{option.group}</div>
          {/if}
          <button
            type="button"
            id={optionId(index)}
            role="option"
            aria-selected={option.value === value}
            tabindex="-1"
            data-index={index}
            onclick={() => selectOption(option)}
            onmouseenter={() => (highlightedIndex = index)}
            class="searchable-select-option w-full text-start
              {index === highlightedIndex
              ? 'highlighted text-white'
              : 'text-gray-300'}
              {option.value === value ? 'selected' : ''}"
          >
            {#if option.provider}
              <span class="me-2 shrink-0">
                <ProviderIcon provider={option.provider} size="w-5.5 h-5.5" glyph="w-3.5 h-3.5" rounded="rounded-md" />
              </span>
            {/if}
            {#if option.icon}
              {#if iconMarkup(option.icon)}
                <span class="me-2 flex h-4 w-5 shrink-0 items-center justify-center">{@html iconMarkup(option.icon)!}</span>
              {:else}
                <span class="me-2 flex h-4 w-5 shrink-0 items-center justify-center">{option.icon}</span>
              {/if}
            {/if}
            <span>{option.label}</span>
            {#if option.value === value}
              <svg
                aria-hidden="true"
                class="w-4 h-4 ms-auto shrink-0 text-indigo-400"
                fill="none"
                stroke="currentColor"
                viewBox="0 0 24 24"
              >
                <path
                  stroke-linecap="round"
                  stroke-linejoin="round"
                  stroke-width="2"
                  d="M5 13l4 4L19 7"
                />
              </svg>
            {/if}
          </button>
        {/each}
      {/if}
    </div>
  {/if}
</div>

<style>
  .searchable-select-input {
    appearance: none;
    -webkit-appearance: none;
    background-image: none;
    box-shadow: none;
    background: var(--control-bg) !important;
    border: 1px solid var(--control-border);
    border-radius: 10px;
    padding-block: 11px;
    padding-inline-start: 14px;
    padding-inline-end: 40px;
    color: white;
    transition: border-color 0.12s ease, background-color 0.12s ease;
    font-size: 0.875rem;
  }

  .searchable-select-input.compact {
    padding-top: 7px;
    padding-bottom: 7px;
    font-size: 0.75rem;
    border-radius: 8px;
  }

  :global(.language-flag) {
    display: block;
    flex-shrink: 0;
    width: 1.25rem;
    height: 0.875rem;
    object-fit: cover;
    border-radius: 2px;
  }

  .searchable-select-input:focus {
    outline: none;
    background: var(--control-focus-bg) !important;
    border-color: var(--control-focus-border);
  }

  .searchable-select-input:focus-visible {
    outline: 2px solid var(--control-focus-border);
    outline-offset: 2px;
  }

  .searchable-select-input::placeholder {
    color: rgba(255, 255, 255, 0.4);
  }

  .searchable-select-dropdown {
    position: absolute;
    top: 100%;
    left: 0;
    right: 0;
    margin-top: 4px;
    max-height: 280px;
    overflow-y: auto;
    overflow-x: hidden;
    background: var(--control-menu-bg, var(--surface)) !important;
    backdrop-filter: none;
    -webkit-backdrop-filter: none;
    border: 1px solid rgba(148, 163, 184, 0.25);
    border-radius: 10px;
    box-shadow: none;
    z-index: 9999;
    opacity: 1 !important;
    isolation: isolate;
  }

  .searchable-select-dropdown.opens-up {
    top: auto;
    bottom: 100%;
    margin-top: 0;
    margin-bottom: 4px;
  }

  .searchable-select-option {
    display: flex;
    align-items: center;
    min-height: 42px;
    gap: 8px;
    padding: 10px 14px;
    font-size: 0.875rem;
    transition: background-color 0.08s ease, color 0.08s ease;
    cursor: pointer;
    border: none;
    background: var(--control-menu-bg, var(--surface)) !important;
  }

  .searchable-select-option:hover {
    background: var(--control-option-hover) !important;
  }

  .searchable-select-option.highlighted {
    background: var(--control-option-highlight) !important;
  }

  .searchable-select-option.selected {
    background: var(--control-option-selected) !important;
  }

  :global(.compact-select) .searchable-select-input {
    min-height: 42px;
    padding-block: 10px;
    padding-inline-start: 12px;
    padding-inline-end: 38px;
    font-size: 0.75rem;
  }

  :global(.compact-select) .searchable-select-option {
    min-height: 38px;
    padding: 9px 12px;
    font-size: 0.75rem;
  }

  .searchable-select-option:first-child {
    border-radius: 9px 9px 0 0;
  }

  .searchable-select-option:last-child {
    border-radius: 0 0 9px 9px;
  }

  .searchable-select-option:only-child {
    border-radius: 9px;
  }

  .searchable-select-dropdown::-webkit-scrollbar {
    width: 6px;
  }

  .searchable-select-dropdown::-webkit-scrollbar-track {
    background: transparent;
  }

  .searchable-select-dropdown::-webkit-scrollbar-thumb {
    background: rgba(255, 255, 255, 0.1);
    border-radius: 3px;
  }

  .searchable-select-dropdown::-webkit-scrollbar-thumb:hover {
    background: rgba(255, 255, 255, 0.2);
  }
</style>
