<script lang="ts">
  // The Mac's stand-in for the Windows right-click menu: Finder hands the
  // files over through Services → Offspring…, this window asks what to do
  // with them, then closes itself. Same presets, tools and rules as the
  // menus Windows builds in context_menu.rs and shell-ext.

  import { onMount } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import * as api from "$lib/api";
  import type { Preset, ToolsSettings } from "$lib/types";
  import Neaticon from "$lib/components/Neaticon.svelte";

  let files = $state<string[]>([]);
  let presets = $state<Preset[]>([]);
  let toolSettings = $state<ToolsSettings | undefined>();
  let digits = $state(4);
  let update = $state<string | null>(null);
  let loading = $state(true);
  let busy = $state(false);
  let err = $state<string | null>(null);

  // Offer only what can work on this selection: an entry that could just
  // answer with an error is noise.
  type Kind = "image" | "gif" | "audio" | "video";
  function kindOf(f: string): Kind {
    if (/\.(png|jpe?g|webp|avif|bmp|tiff?|exr|hei[cf])$/i.test(f)) return "image";
    if (/\.gif$/i.test(f)) return "gif";
    if (/\.(mp3|m4a|aac|wav|flac|ogg|opus|wma|aiff?)$/i.test(f)) return "audio";
    return "video";
  }
  const kinds = $derived(new Set(files.map(kindOf)));
  const has = (...k: Kind[]) => k.some((x) => kinds.has(x));
  // A numbered image may be a frame of a render, which video presets take.
  // Only the formats renders come in: IMG_2041.HEIC is just a photo.
  const numbered = $derived(
    files.some((f) => new RegExp(`\\d{${digits},}\\.(png|jpe?g|exr|tiff?|bmp|webp)$`, "i").test(f)),
  );

  const shownPresets = $derived(
    presets.filter((p) => {
      const format: string = p.format;
      if (format === "image") return has("image");
      if (format === "audio") return has("audio", "video");
      return has("video", "gif") || numbered;
    }),
  );

  const TOOLS: { id: api.PickTool; label: string; hint: string; fits: () => boolean }[] = [
    { id: "modify", label: "Modify…", hint: "Crop, turn, trim and more", fits: () => has("video", "gif", "image") },
    { id: "merge", label: "Merge", hint: "Join end to end", fits: () => files.length > 1 && has("video", "gif") },
    { id: "compare", label: "Compare", hint: "Side by side", fits: () => files.length > 1 && has("video", "gif", "image") },
    { id: "overlay", label: "Overlay", hint: "Burn in names and guides", fits: () => has("video", "gif", "image") },
    { id: "grayscale", label: "Greyscale", hint: "", fits: () => has("video", "gif", "image") },
    { id: "invert", label: "Invert", hint: "", fits: () => has("image") },
    { id: "make_square", label: "Make Square", hint: "", fits: () => has("image") },
  ];
  const shownTools = $derived(
    TOOLS.filter((t) => toolSettings?.[t.id]?.enabled !== false && t.fits()),
  );

  onMount(async () => {
    try {
      const [job, all, settings, notice] = await Promise.all([
        api.getPendingJob(),
        api.listPresets(),
        api.getSettings(),
        api.getUpdateNotice(),
      ]);
      update = notice?.latest ?? null;
      files = job.files;
      toolSettings = settings.tools;
      digits = settings.tools?.sequence.min_digits ?? 4;
      presets = all.filter((p) => p.enabled);
      loading = false;
      // Reveal the window after first paint to avoid a blank-frame flash.
      const w = getCurrentWindow();
      await w.show();
      await w.setFocus();
    } catch (e) {
      err = String(e);
      loading = false;
    }
  });

  async function run(start: () => Promise<void>) {
    if (busy) return;
    busy = true;
    try {
      await start();
      await getCurrentWindow().close();
    } catch (e) {
      err = String(e);
      busy = false;
    }
  }

  // Arrow keys walk the entries like a menu; Escape leaves.
  let menu = $state<HTMLElement | null>(null);
  function onKey(e: KeyboardEvent) {
    if (e.key === "Escape") return void getCurrentWindow().close();
    const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
    if (!step || !menu) return;
    e.preventDefault();
    const items = [...menu.querySelectorAll<HTMLButtonElement>("button.item")];
    const at = items.indexOf(document.activeElement as HTMLButtonElement);
    items[(at + step + items.length) % items.length]?.focus();
  }
</script>

<svelte:window onkeydown={onKey} />

<main class="pick">
  <p class="what" title={files.join("\n")}>
    {#if files.length === 1}
      {files[0].split(/[\\/]/).pop()}
    {:else}
      {files.length} files
    {/if}
  </p>

  {#if err}<p class="err">{err}</p>{/if}
  {#if !loading}
    <div class="columns" bind:this={menu}>
      <section>
        <h2>Presets</h2>
        {#each shownPresets as p (p.id)}
          <button class="item" disabled={busy} onclick={() => run(() => api.pickRunPreset(files, p.id))}>
            <span class="fmt-tag {p.format}">{p.format.toUpperCase()}</span>
            <span class="label">{p.name}</span>
          </button>
        {:else}
          <p class="tiny empty">No preset fits {files.length === 1 ? "this file" : "these files"}.</p>
        {/each}
      </section>
      <section>
        <h2>Tools</h2>
        {#each shownTools as t (t.id)}
          <button class="item" disabled={busy} onclick={() => run(() => api.pickRunTool(files, t.id))}>
            <span class="label">{t.label}</span>
            <span class="tiny">{t.hint}</span>
          </button>
        {:else}
          <p class="tiny empty">No tool fits {files.length === 1 ? "this file" : "these files"}.</p>
        {/each}
        {#if update}
          <button class="item update" disabled={busy} onclick={() => run(() => api.openMainWindow())}>
            <Neaticon name="arrows-rotate-2" />
            <span class="label">Update available ({update})</span>
          </button>
        {/if}
        <button class="item settings" disabled={busy} onclick={() => run(() => api.openMainWindow())}>
          <Neaticon name="gear-setting" />
          <span class="label">Offspring settings</span>
        </button>
      </section>
    </div>
  {/if}
</main>

<style>
  .pick { height: 100vh; display: flex; flex-direction: column; background: var(--c-surface); }
  .what {
    padding: 10px 18px;
    border-bottom: 1px solid var(--c-border);
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .err { padding: 10px 18px 0; color: var(--c-danger); font-size: var(--fs-12); }
  .columns { flex: 1; min-height: 0; display: grid; grid-template-columns: 1fr 1fr; }
  section { min-height: 0; overflow-y: auto; padding: 10px 8px; display: flex; flex-direction: column; gap: 1px; }
  section + section { border-left: 1px solid var(--c-border); background: var(--c-surface-2); }
  h2 { padding: 0 10px 6px; font-size: var(--fs-12); font-weight: 500; color: var(--c-text-3); }
  .item {
    flex: none;
    justify-content: flex-start;
    gap: 9px;
    width: 100%;
    padding: 4px 10px;
    border: none;
    border-radius: var(--r-md);
    background: transparent;
    box-shadow: none;
    font-size: var(--fs-13);
    font-weight: 400;
    color: var(--c-text);
  }
  .item:hover { background: var(--c-primary-tint); }
  .item:focus-visible { background: var(--c-primary-tint); box-shadow: inset 0 0 0 1.5px var(--c-primary); }
  .item:active { transform: none; }
  .label { flex: 1; min-width: 0; text-align: left; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .settings { margin-top: auto; color: var(--c-text-3); }
  .update { margin-top: auto; color: var(--c-primary); }
  .update + .settings { margin-top: 0; }
  .empty { padding: 4px 10px; }
</style>
