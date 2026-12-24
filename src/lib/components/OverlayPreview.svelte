<script lang="ts">
  /** What the Overlay tool will draw, on a stand-in frame. Sizes follow the
   *  proportions in `overlay_filters` (ffmpeg.rs): everything is a fraction
   *  of the frame's height, border included. */
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { colorToHex } from "$lib/settingsUtils";
  import type { OverlaySlot, OverlayTool } from "$lib/types";

  let { overlay }: { overlay: OverlayTool } = $props();

  const text = (slot: OverlaySlot) =>
    slot === "filename" ? "SH010_v03"
    : slot === "timecode" ? "42"
    : slot === "custom" ? overlay.custom_text.trim()
    : slot === "custom2" ? overlay.custom_text_2.trim()
    : "";
  const corners = $derived(
    overlay.metadata
      ? [
          { at: "tl", text: text(overlay.top_left) },
          { at: "tr", text: text(overlay.top_right) },
          { at: "bl", text: text(overlay.bottom_left) },
          { at: "br", text: text(overlay.bottom_right) },
        ].filter((c) => c.text)
      : [],
  );
  const guides = $derived(
    overlay.guides
      ? [
          { on: overlay.show_16_9, ratio: 16 / 9, label: "16:9", color: overlay.color_16_9 },
          { on: overlay.show_9_16, ratio: 9 / 16, label: "9:16", color: overlay.color_9_16 },
          { on: overlay.show_4_5, ratio: 4 / 5, label: "4:5", color: overlay.color_4_5 },
        ].filter((g) => g.on)
      : [],
  );
  const border = $derived(overlay.metadata && overlay.border);
  const watermark = $derived(
    overlay.watermark_enabled && overlay.watermark_path ? convertFileSrc(overlay.watermark_path) : "",
  );
</script>

<div
  class="frame"
  class:border
  style="--size: {4 * (overlay.metadata_font_scale / 100)}cqh; --text: {colorToHex(overlay.color)}; --alpha: {overlay.opacity / 100};"
>
  <div class="image">
    <div class="sun"></div>
    <div class="hill back"></div>
    <div class="hill"></div>
    {#each guides as g (g.label)}
      <div
        class="guide"
        style="aspect-ratio: {g.ratio}; {g.ratio >= 16 / 9 ? 'width: 100%' : 'height: 100%'}; color: {colorToHex(g.color)}; opacity: {overlay.guides_opacity / 100};"
      ><span>{g.label}</span></div>
    {/each}
    {#if watermark}
      <img src={watermark} alt="" style="opacity: {overlay.watermark_opacity / 100};" />
    {/if}
  </div>
  {#each corners as c (c.at)}
    <span class="corner {c.at}">{c.text}</span>
  {/each}
</div>

<style>
  .frame {
    position: relative;
    container-type: size;
    width: 100%;
    max-width: 520px;
    aspect-ratio: 16 / 9;
    margin: 4px auto 0;
    border-radius: var(--r-md);
    overflow: hidden;
    background: #000;
  }
  /* A strip of a tenth of the image's height on every side. */
  .frame.border { aspect-ratio: calc((16 / 9 + 0.2) / 1.2); }
  .image { position: absolute; inset: 0; overflow: hidden; background: linear-gradient(#5b7ea6, #c9b6a4 62%); }
  .frame.border .image { inset: calc(100cqh / 12); }
  .sun { position: absolute; left: 62%; top: 26%; width: 11%; aspect-ratio: 1; border-radius: 50%; background: #f3dcb8; }
  .hill { position: absolute; left: -10%; bottom: -46%; width: 80%; height: 80%; border-radius: 50%; background: #3e4a45; }
  .hill.back { left: 38%; bottom: -52%; width: 90%; background: #65736a; }
  .guide {
    position: absolute;
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    max-width: 100%;
    max-height: 100%;
    border: 2px solid currentColor;
  }
  .guide span {
    position: absolute;
    top: 4px;
    right: 4px;
    padding: 0 3px;
    background: rgba(0, 0, 0, 0.45);
    font: 10px/1.4 var(--font-mono);
  }
  img { position: absolute; inset: 0; width: 100%; height: 100%; }
  .corner {
    position: absolute;
    max-width: 60%;
    overflow: hidden;
    white-space: nowrap;
    padding: 0.2em 0.35em;
    background: rgba(0, 0, 0, calc(var(--alpha) * 0.55));
    color: color-mix(in srgb, var(--text) calc(var(--alpha) * 100%), transparent);
    font-family: var(--font-mono);
    font-size: max(7px, var(--size));
    line-height: 1.1;
  }
  .tl, .tr { top: 2.4cqh; }
  .bl, .br { bottom: 2.4cqh; }
  .tl, .bl { left: 1.6cqh; }
  .tr, .br { right: 1.6cqh; }
  .border .tl, .border .bl { left: calc(100cqh / 12 + 1.6cqh); }
  .border .tr, .border .br { right: calc(100cqh / 12 + 1.6cqh); }
</style>
