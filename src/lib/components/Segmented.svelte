<script lang="ts" generics="T extends string">
  /** A row of options where exactly one is picked. Radio buttons
   *  underneath, so arrow keys and screen readers work as expected. */
  let {
    options,
    value = $bindable(),
    label,
  }: { options: { value: string; label: string }[]; value: T; label: string } = $props();
  const name = $props.id();
</script>

<div class="segmented" role="radiogroup" aria-label={label}>
  {#each options as o (o.value)}
    <label class:on={value === o.value}>
      <input type="radio" {name} checked={value === o.value} onchange={() => (value = o.value as T)} />
      {o.label}
    </label>
  {/each}
</div>

<style>
  .segmented {
    display: flex;
    padding: 2px;
    border-radius: var(--r-lg);
    background: var(--c-surface-3);
  }
  label {
    flex: 1;
    margin: 0;
    padding: 5px 4px;
    border-radius: var(--r-md);
    text-align: center;
    font-size: var(--fs-12);
    color: var(--c-text-2);
    cursor: pointer;
    transition: background var(--dur-fast) var(--ease-standard);
  }
  label:hover { color: var(--c-text); }
  label.on { background: var(--c-surface); color: var(--c-text); box-shadow: var(--shadow-whisper); }
  label:focus-within { box-shadow: var(--shadow-focus); }
  input { position: absolute; opacity: 0; pointer-events: none; }
</style>
