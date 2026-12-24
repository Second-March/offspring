<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import * as api from "$lib/api";
  import Segmented from "$lib/components/Segmented.svelte";

  let files = $state<string[]>([]);
  // Square-ish default: ceil(sqrt(N)). Filled in after files arrive
  // so the suggestion actually reflects this selection.
  let cols = $state(2);
  let layout = $state<"grid" | "mosaic">("grid");
  let encoding = $state(false);

  onMount(async () => {
    // Same window-reveal + foreground dance as the other dialogs (Trim,
    // Modify). Explorer-spawned offspring.exe windows otherwise come
    // up behind the calling Explorer window — toggling always-on-top +
    // set_focus moves the foreground to us; we drop always-on-top
    // immediately so the user can stack other windows over it later.
    const w = getCurrentWindow();
    try {
      await api.afterFirstPaint();
      await w.show();
      await w.unminimize();
      await w.setAlwaysOnTop(true);
      await w.setFocus();
      await w.setAlwaysOnTop(false);
    } catch {
      // Cosmetic only — dialog still works if any of these capabilities
      // is denied in a future config.
    }
    // The encoder sorts the same way, so the numbers in the drawing match.
    const byName = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
    const name = (p: string) => p.split(/[\\/]/).pop() ?? p;
    files = (await api.getPendingJob()).files.sort((a, b) => byName.compare(name(a), name(b)));
    if (files.length >= 3) {
      cols = Math.max(2, Math.ceil(Math.sqrt(files.length)));
    }
  });

  const rows = $derived(files.length > 0 ? Math.ceil(files.length / cols) : 0);
  const valid = $derived(files.length >= 2 && cols >= 1 && cols <= files.length);

  // Height of each file at a width of 1. Read in the background, 16:9 until
  // then, so the drawing below matches the real result.
  let heights = $state<number[]>([]);
  $effect(() => {
    void (async () => {
      for (const [i, f] of files.entries()) {
        const m = await api.mediaInfo(f).catch(() => null);
        heights[i] = m && m.width > 0 ? m.height / m.width : 9 / 16;
      }
    })();
  });
  const heightOf = (i: number) => heights[i] ?? 9 / 16;

  // Same packing as `encode_compare_grid_files`: rows of equal cells shaped
  // like the first file, or each file under whichever column is shortest.
  const cells = $derived.by(() => {
    if (layout === "grid") {
      const h = heightOf(0);
      return files.map((_, i) => ({ x: i % cols, y: Math.floor(i / cols) * h, h }));
    }
    const filled = new Array(cols).fill(0);
    return files.map((_, i) => {
      const x = filled.indexOf(Math.min(...filled));
      const cell = { x, y: filled[x], h: heightOf(i) };
      filled[x] += cell.h;
      return cell;
    });
  });
  const canvasH = $derived(Math.max(0.1, ...cells.map((c) => c.y + c.h)));

  async function startCompareGrid() {
    if (!valid) return;
    encoding = true;
    const c = Math.max(1, Math.min(files.length, Math.floor(cols)));
    // Turn THIS window into the progress toast. Opening a second webview
    // while the first is alive is unreliable on Windows (it can stay
    // blank), and reusing it is instant.
    await api.becomeToast().catch(() => {});
    const url = `/progress/?mode=compare-grid&cols=${c}&layout=${layout}`;
    await goto(url);
  }

  function cancel() {
    void getCurrentWindow().close();
  }
</script>

<main class="shell">
  <!-- The result, drawn to scale. Numbers follow filename order. -->
  <div class="stage">
    <svg viewBox="0 0 {cols * 100} {canvasH * 100}" role="img" aria-label="{files.length} files in {cols} columns">
      <rect width={cols * 100} height={canvasH * 100} fill="#111" />
      {#each cells as c, i (i)}
        <g transform="translate({c.x * 100} {c.y * 100})">
          <rect x="1" y="1" width="98" height={Math.max(0, c.h * 100 - 2)} rx="2" />
          <text x="50" y={c.h * 50} font-size={Math.min(26, c.h * 50)}>{i + 1}</text>
        </g>
      {/each}
    </svg>
  </div>

  <div class="controls">
    <label class="cols">
      Columns
      <span class="stepper">
        <button onclick={() => (cols = Math.max(1, cols - 1))} disabled={cols <= 1} aria-label="Fewer columns">−</button>
        <output>{cols}</output>
        <button onclick={() => (cols = Math.min(files.length, cols + 1))} disabled={cols >= files.length} aria-label="More columns">+</button>
      </span>
    </label>
    <Segmented
      label="Layout"
      bind:value={layout}
      options={[
        { value: "grid", label: "Even grid" },
        { value: "mosaic", label: "Fit each shape" },
      ]}
    />
  </div>

  <footer class="bottom">
    <span class="tiny">{files.length} files, {layout === "grid" ? `${cols} × ${rows}` : `${cols} columns`}</span>
    <button class="ghost" onclick={cancel}>Cancel</button>
    <button class="primary" onclick={startCompareGrid} disabled={encoding || !valid}>
      {encoding ? "Starting…" : "Compare"}
    </button>
  </footer>
</main>

<style>
  .shell { height: 100vh; padding: 14px; display: flex; flex-direction: column; gap: 12px; background: var(--c-surface); }
  .stage {
    flex: 1;
    min-height: 0;
    padding: 12px;
    border-radius: var(--r-lg);
    background: var(--c-surface-2);
  }
  svg { width: 100%; height: 100%; }
  g rect { fill: var(--c-primary-tint); transition: height var(--dur-base) var(--ease-standard); }
  g text { fill: #0D47A1; text-anchor: middle; dominant-baseline: central; font-family: var(--font-display); font-weight: 500; }
  .controls { display: grid; grid-template-columns: auto 1fr; align-items: center; gap: 16px; }
  .cols { display: flex; align-items: center; gap: 8px; margin: 0; }
  .stepper { display: flex; align-items: center; gap: 2px; }
  .stepper button { width: 28px; min-height: 28px; padding: 0; font-size: var(--fs-16); }
  output { min-width: 24px; text-align: center; font-size: var(--fs-14); color: var(--c-text); font-variant-numeric: tabular-nums; }
  .bottom { display: flex; align-items: center; gap: 8px; }
  .bottom .tiny { flex: 1; }
</style>
