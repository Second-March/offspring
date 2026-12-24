<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { goto } from "$app/navigation";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { convertFileSrc } from "@tauri-apps/api/core";
  import * as api from "$lib/api";
  import type { MediaInfo, SquareFill, SpeedInterp } from "$lib/types";
  import Neaticon from "$lib/components/Neaticon.svelte";
  import Segmented from "$lib/components/Segmented.svelte";

  const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));
  const baseName = (p: string) => p.split(/[\\/]/).pop() || p;

  // ---- Files and preview ----------------------------------------
  // The preview shows the first file; every change applies to all.
  let files = $state<string[]>([]);
  const firstFile = $derived(files[0] ?? "");
  let info = $state<MediaInfo | null>(null);
  const srcW = $derived(info?.width ?? 0);
  const srcH = $derived(info?.height ?? 0);
  const isImage = $derived(info?.is_image ?? false);
  const isVideo = $derived(!!info && !info.is_image);

  // `still` is anything an <img> can show. A video the webview can't play
  // gets a still straight away and a playable copy when it's ready.
  let videoSrc = $state("");
  let still = $state("");
  let previewError = $state<string | null>(null);
  let preparing = $state<number | null>(null);

  onMount(async () => {
    const w = getCurrentWindow();
    try {
      // Explorer keeps the foreground when it launches us; a moment of
      // always-on-top is what brings the window in front of it.
      await api.afterFirstPaint();
      await w.show();
      await w.unminimize();
      await w.setAlwaysOnTop(true);
      await w.setFocus();
      await w.setAlwaysOnTop(false);
    } catch {
      // Cosmetic only.
    }

    files = (await api.getPendingJob()).files;
    info = firstFile ? await api.mediaInfo(firstFile).catch(() => null) : null;
    if (!info) {
      previewError = "This file couldn't be read.";
      return;
    }
    cropW = info.width;
    cropH = info.height;
    if (info.is_image) {
      still = convertFileSrc(firstFile);
    } else if (/\.gif$/i.test(firstFile)) {
      // <video> can't play a GIF, <img> can't be scrubbed.
      still = convertFileSrc(firstFile);
      void usePreviewClip();
    } else {
      videoSrc = convertFileSrc(firstFile);
    }
  });

  let triedStill = false;
  /** The webview couldn't show the original: ask ffmpeg for a frame. */
  async function useExtractedStill() {
    if (triedStill) {
      if (!videoSrc) previewError = "No preview for this file. The changes still work.";
      return;
    }
    triedStill = true;
    try {
      still = convertFileSrc(await api.extractPreviewFrame(firstFile, isImage ? 0 : 1));
    } catch {
      previewError = "No preview for this file. The changes still work.";
    }
  }

  let triedClip = false;
  async function usePreviewClip() {
    if (triedClip) return;
    triedClip = true;
    preparing = 0;
    const stop = await api.onPreviewProgress((p) => (preparing = p));
    try {
      videoSrc = convertFileSrc(await api.makePreviewClip(firstFile));
    } catch {
      // Closed or superseded; the still stays.
    } finally {
      stop();
      preparing = null;
    }
  }

  function onVideoError() {
    videoSrc = "";
    void useExtractedStill();
    void usePreviewClip();
  }

  function onVideoReady() {
    // A codec Windows doesn't have (HEVC, usually) can load with sound and
    // no picture instead of raising an error.
    if (videoEl && videoEl.videoWidth === 0) onVideoError();
  }

  // ---- Timeline, in frames --------------------------------------
  let videoEl = $state<HTMLVideoElement | null>(null);
  let time = $state(0);
  let duration = $state(0);
  let paused = $state(true);
  const fps = $derived(info?.fps || 30);
  const total = $derived(info?.frames || Math.round(duration * fps) || 0);
  const last = $derived(Math.max(0, total - 1));
  const frame = $derived(clamp(Math.floor(time * fps + 0.01), 0, last));

  /** First and last frame to keep. `outF` follows the end until moved. */
  let inF = $state(0);
  let outMoved = $state<number | null>(null);
  const outF = $derived(outMoved ?? last);
  let cutOn = $state(false);
  let cutFrom = $state(0);
  let cutTo = $state(0);
  const cutValid = $derived(cutOn && cutTo >= cutFrom && cutFrom <= outF && cutTo >= inF);
  const trimmed = $derived(inF > 0 || outF < last || cutValid);
  const kept = $derived(
    outF - inF + 1 - (cutValid ? Math.min(cutTo, outF) - Math.max(cutFrom, inF) + 1 : 0),
  );

  function seek(f: number) {
    // The middle of the frame, so rounding can't show its neighbour.
    if (videoEl) videoEl.currentTime = (clamp(f, 0, last) + 0.5) / fps;
  }
  function setIn(f: number) {
    inF = clamp(Math.round(f) || 0, 0, outF);
  }
  function setOut(f: number) {
    const v = clamp(Math.round(f) || 0, inF, last);
    outMoved = v === last ? null : v;
  }
  function toggleCut(on: boolean) {
    cutOn = on;
    if (!on) return;
    // Start with something to grab, clear of both ends.
    const length = outF - inF;
    cutFrom = inF + Math.round(length * 0.4);
    cutTo = inF + Math.round(length * 0.6);
  }

  type Marker = "play" | "in" | "out" | "cutFrom" | "cutTo";
  let track = $state<HTMLDivElement | null>(null);
  let dragging = $state<Marker | null>(null);
  const pct = (f: number) => (total > 0 ? (f / total) * 100 : 0);

  function dragTo(e: PointerEvent) {
    if (!dragging || !track || total === 0) return;
    const r = track.getBoundingClientRect();
    const f = clamp(Math.floor(((e.clientX - r.left) / r.width) * total), 0, last);
    if (dragging === "in") setIn(f);
    else if (dragging === "out") setOut(f);
    else if (dragging === "cutFrom") cutFrom = clamp(f, 0, cutTo);
    else if (dragging === "cutTo") cutTo = clamp(f, cutFrom, last);
    // Show the frame being chosen, not the one the playhead was on.
    seek(f);
  }
  function startDrag(e: PointerEvent, which: Marker) {
    e.preventDefault();
    e.stopPropagation();
    videoEl?.pause();
    dragging = which;
    track?.setPointerCapture(e.pointerId);
    dragTo(e);
  }

  function togglePlay() {
    if (!videoEl) return;
    if (!paused) return videoEl.pause();
    if (frame < inF || frame >= outF) seek(inF);
    void videoEl.play().catch(() => {});
  }
  // Play only what will be kept.
  $effect(() => {
    if (paused || !videoEl) return;
    if (frame > outF) {
      seek(inF);
    } else if (cutValid && frame >= cutFrom && frame <= cutTo) {
      seek(cutTo + 1);
    }
  });

  function onKey(e: KeyboardEvent) {
    if (e.target instanceof Element && e.target.closest("input, select, button, textarea")) return;
    if (e.key === "Escape") return cancel();
    if (!videoSrc || total === 0) return;
    const step = e.shiftKey ? 10 : 1;
    if (e.key === " ") togglePlay();
    else if (e.key === "ArrowLeft") seek(frame - step);
    else if (e.key === "ArrowRight") seek(frame + step);
    else if (e.key === "i") setIn(frame);
    else if (e.key === "o") setOut(frame);
    else return;
    e.preventDefault();
  }

  // ---- Save a frame ---------------------------------------------
  let stillFormat = $state<"png" | "jpeg">("png");
  let saving = $state(false);
  let savedNote = $state("");
  let noteTimer: ReturnType<typeof setTimeout> | undefined;
  async function saveFrame() {
    saving = true;
    clearTimeout(noteTimer);
    try {
      savedNote = `Saved ${await api.saveFrame(firstFile, frame, stillFormat)}`;
    } catch (err) {
      savedNote = String(err);
    } finally {
      saving = false;
      noteTimer = setTimeout(() => (savedNote = ""), 4000);
    }
  }
  onDestroy(() => clearTimeout(noteTimer));

  // ---- Crop rectangle, always in SOURCE pixels ------------------
  let cropX = $state(0);
  let cropY = $state(0);
  let cropW = $state(0);
  let cropH = $state(0);
  let aspectMode = $state<"free" | "original" | "16:9" | "9:16" | "1:1" | "4:3" | "4:5">("free");
  const cropActive = $derived(
    cropW > 0 && cropH > 0 && (cropX !== 0 || cropY !== 0 || cropW !== srcW || cropH !== srcH),
  );

  function targetAspect(): number | null {
    if (aspectMode === "free") return null;
    if (aspectMode === "original") return srcW > 0 && srcH > 0 ? srcW / srcH : null;
    const [a, b] = aspectMode.split(":").map(Number);
    return a / b;
  }

  // The stage is the area the preview is letterboxed into.
  let stageEl = $state<HTMLDivElement | null>(null);
  let stageW = $state(0);
  let stageH = $state(0);
  const fitScale = $derived(
    srcW <= 0 || srcH <= 0 || stageW <= 0 || stageH <= 0
      ? 1
      : Math.min(stageW / srcW, stageH / srcH),
  );
  const fitW = $derived(srcW * fitScale);
  const fitH = $derived(srcH * fitScale);

  // Snap the rect to a newly chosen aspect, as large as fits inside the
  // frame around its current centre.
  function onAspectChange() {
    const target = targetAspect();
    if (target == null || cropW <= 0 || cropH <= 0) return;
    const cx = cropX + cropW / 2;
    const cy = cropY + cropH / 2;
    const w = Math.round(Math.min(srcW, srcH * target));
    const h = Math.round(Math.min(srcH, srcW / target));
    cropW = w;
    cropH = h;
    cropX = clamp(Math.round(cx - w / 2), 0, srcW - w);
    cropY = clamp(Math.round(cy - h / 2), 0, srcH - h);
  }

  type CropDrag =
    | { kind: "move"; startX: number; startY: number; origX: number; origY: number }
    | { kind: "resize"; handle: string; x: number; y: number; w: number; h: number };
  let cropDrag = $state<CropDrag | null>(null);
  const MIN_CROP = 16;

  function pointerToSource(e: PointerEvent): { x: number; y: number } {
    const r = stageEl!.getBoundingClientRect();
    return {
      x: (e.clientX - r.left - (stageW - fitW) / 2) / fitScale,
      y: (e.clientY - r.top - (stageH - fitH) / 2) / fitScale,
    };
  }
  function startMove(e: PointerEvent) {
    e.preventDefault();
    const p = pointerToSource(e);
    cropDrag = { kind: "move", startX: p.x, startY: p.y, origX: cropX, origY: cropY };
    stageEl?.setPointerCapture(e.pointerId);
  }
  function startResize(e: PointerEvent, handle: string) {
    e.preventDefault();
    e.stopPropagation();
    cropDrag = { kind: "resize", handle, x: cropX, y: cropY, w: cropW, h: cropH };
    stageEl?.setPointerCapture(e.pointerId);
  }
  function moveCrop(e: PointerEvent) {
    if (!cropDrag) return;
    const p = pointerToSource(e);
    if (cropDrag.kind === "move") {
      cropX = clamp(Math.round(cropDrag.origX + p.x - cropDrag.startX), 0, srcW - cropW);
      cropY = clamp(Math.round(cropDrag.origY + p.y - cropDrag.startY), 0, srcH - cropH);
      return;
    }
    const { handle, x, y, w, h } = cropDrag;
    const [west, east, north, south] = ["w", "e", "n", "s"].map((d) => handle.includes(d));
    const right = x + w;
    const bottom = y + h;
    // The side opposite the handle stays put; this is the room it has.
    const roomW = west ? right : srcW - x;
    const roomH = north ? bottom : srcH - y;
    let nw = east ? p.x - x : west ? right - p.x : w;
    let nh = south ? p.y - y : north ? bottom - p.y : h;
    const aspect = targetAspect();
    if (aspect != null) {
      if ((west || east) && (north || south)) nw = Math.max(nw, nh * aspect);
      else if (north || south) nw = nh * aspect;
      nw = clamp(nw, MIN_CROP * Math.max(1, aspect), Math.min(roomW, roomH * aspect));
      nh = nw / aspect;
    } else {
      nw = clamp(nw, MIN_CROP, roomW);
      nh = clamp(nh, MIN_CROP, roomH);
    }
    cropW = Math.round(nw);
    cropH = Math.round(nh);
    cropX = clamp(Math.round(west ? right - nw : x), 0, srcW - cropW);
    cropY = clamp(Math.round(north ? bottom - nh : y), 0, srcH - cropH);
  }
  function resetCrop() {
    aspectMode = "free";
    [cropX, cropY, cropW, cropH] = [0, 0, srcW, srcH];
  }
  function setW(v: number) {
    cropW = clamp(Math.round(v), MIN_CROP, srcW - cropX);
    const aspect = targetAspect();
    if (aspect != null) cropH = clamp(Math.round(cropW / aspect), MIN_CROP, srcH - cropY);
  }
  function setH(v: number) {
    cropH = clamp(Math.round(v), MIN_CROP, srcH - cropY);
    const aspect = targetAspect();
    if (aspect != null) cropW = clamp(Math.round(cropH * aspect), MIN_CROP, srcW - cropX);
  }

  /** Number boxes commit on blur or Enter, then show what was accepted. */
  function commit(e: Event, set: (v: number) => void, get: () => number) {
    const el = e.currentTarget as HTMLInputElement;
    const v = parseFloat(el.value);
    if (Number.isFinite(v)) set(v);
    el.value = String(get());
  }

  // ---- Everything else ------------------------------------------
  let rotate = $state<0 | 90 | 180 | 270>(0);
  let flipH = $state(false);
  let flipV = $state(false);
  let look = $state<"none" | "grey" | "invert">("none");
  let square = $state<"off" | SquareFill>("off");
  let speed = $state(1);
  let interp = $state<SpeedInterp>("drop");
  let reverse = $state(false);
  let removeAudio = $state(false);
  let overwrite = $state(false);
  const speedActive = $derived(isVideo && Math.abs(speed - 1) > 0.001);

  const turn = (by: number) => (rotate = ((rotate + by + 360) % 360) as typeof rotate);

  const squareOptions = $derived([
    { value: "off", label: "Off" },
    { value: "black", label: "Black" },
    { value: "white", label: "White" },
    // JPEG and video have no transparency to offer.
    ...(isImage && !/\.(jpe?g|avif|hei[cf])$/i.test(firstFile)
      ? [{ value: "transparent", label: "Clear" }]
      : []),
  ]);

  const outSeconds = $derived(kept / fps / (speedActive ? speed : 1));
  const valid = $derived(
    !!info &&
      kept > 0 === isVideo &&
      (cropActive || rotate !== 0 || flipH || flipV || look !== "none" || square !== "off" ||
        (isVideo && (trimmed || speedActive || reverse || removeAudio))),
  );

  let starting = $state(false);
  let startError = $state("");
  async function apply() {
    if (!valid || starting) return;
    starting = true;
    try {
      // A preview copy still being made would only compete for the CPU.
      await api.cancelEncode();
      await api.prepareModify({
        crop_rect: cropActive ? [cropX, cropY, cropW, cropH] : null,
        flip_h: flipH,
        flip_v: flipV,
        rotate,
        grayscale: look === "grey",
        invert: look === "invert",
        square: square === "off" ? null : square,
        trim_start: isVideo ? inF : 0,
        // Counted from the end, so clips of other lengths lose the same
        // number of frames.
        trim_end: isVideo ? last - outF : 0,
        cut: isVideo && cutValid ? [cutFrom, cutTo] : null,
        speed: speedActive ? speed : null,
        interp,
        reverse: isVideo && reverse,
        remove_audio: isVideo && removeAudio,
        overwrite,
      });
      await api.becomeToast();
      await goto("/progress/");
    } catch (err) {
      startError = String(err);
      starting = false;
    }
  }

  function cancel() {
    void getCurrentWindow().close();
  }
</script>

<svelte:window onkeydown={onKey} />

<main class="shell">
  <section class="view">
    <div
      class="stage"
      role="presentation"
      bind:this={stageEl}
      bind:clientWidth={stageW}
      bind:clientHeight={stageH}
      onpointermove={moveCrop}
      onpointerup={() => (cropDrag = null)}
      onpointercancel={() => (cropDrag = null)}
    >
      {#if info && (videoSrc || still)}
        <div class="picture" style="width: {fitW}px; height: {fitH}px;">
          {#if videoSrc}
            <!-- svelte-ignore a11y_media_has_caption -->
            <video
              bind:this={videoEl}
              bind:duration
              bind:currentTime={time}
              bind:paused
              class={look}
              src={videoSrc}
              muted
              preload="auto"
              onerror={onVideoError}
              onloadedmetadata={onVideoReady}
            ></video>
          {:else}
            <img class={look} src={still} alt="" onerror={useExtractedStill} />
          {/if}
          <div
            class="crop"
            role="presentation"
            style="left: {cropX * fitScale}px; top: {cropY * fitScale}px; width: {cropW * fitScale}px; height: {cropH * fitScale}px;"
            onpointerdown={startMove}
          >
            {#each ["nw", "n", "ne", "e", "se", "s", "sw", "w"] as h (h)}
              <div class="handle {h}" role="presentation" onpointerdown={(e) => startResize(e, h)}></div>
            {/each}
          </div>
        </div>
      {:else if !previewError}
        <p class="muted">Loading preview…</p>
      {/if}
      {#if previewError}<p class="muted">{previewError}</p>{/if}
      {#if preparing != null}
        <span class="chip">Preparing a preview you can scrub… {Math.round(preparing * 100)}%</span>
      {/if}
    </div>

    {#if isVideo}
      <div class="transport" class:off={!videoSrc || total === 0}>
        <button class="play" onclick={togglePlay} aria-label={paused ? "Play" : "Pause"} title="Space">
          <svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
            {#if paused}<path d="M4.5 2.8v10.4a.6.6 0 0 0 .92.5l8.1-5.2a.6.6 0 0 0 0-1L5.42 2.3a.6.6 0 0 0-.92.5Z" />
            {:else}<rect x="3.5" y="2.5" width="3.2" height="11" rx="1" /><rect x="9.3" y="2.5" width="3.2" height="11" rx="1" />{/if}
          </svg>
        </button>
        <div
          class="track"
          role="presentation"
          bind:this={track}
          onpointerdown={(e) => startDrag(e, "play")}
          onpointermove={dragTo}
          onpointerup={() => (dragging = null)}
          onpointercancel={() => (dragging = null)}
        >
          <div class="kept" style="left: {pct(inF)}%; right: {100 - pct(outF + 1)}%;"></div>
          {#if cutOn}
            <div class="hole" style="left: {pct(cutFrom)}%; right: {100 - pct(cutTo + 1)}%;">
              <div class="grip" role="presentation" style="left: -4px" onpointerdown={(e) => startDrag(e, "cutFrom")}></div>
              <div class="grip" role="presentation" style="right: -4px" onpointerdown={(e) => startDrag(e, "cutTo")}></div>
            </div>
          {/if}
          <div class="end in" role="presentation" title="Start (I)" style="left: {pct(inF)}%;" onpointerdown={(e) => startDrag(e, "in")}></div>
          <div class="end out" role="presentation" title="End (O)" style="left: {pct(outF + 1)}%;" onpointerdown={(e) => startDrag(e, "out")}></div>
          <div class="head" style="left: {pct(frame + 0.5)}%;"></div>
        </div>
        <span class="count">{frame} / {last}</span>
      </div>
      <div class="under">
        <span class="muted">
          {#if savedNote}
            {savedNote}
          {:else if trimmed || speedActive}
            Result: {kept} frames, {outSeconds.toFixed(2)} s
          {:else if videoSrc && total > 0}
            Space plays, arrows step one frame, I and O set the start and end.
          {/if}
        </span>
        <div class="still">
          <select bind:value={stillFormat} aria-label="Still format">
            <option value="png">PNG</option>
            <option value="jpeg">JPEG</option>
          </select>
          <button onclick={saveFrame} disabled={saving || total === 0}>
            {saving ? "Saving…" : "Save this frame"}
          </button>
        </div>
      </div>
    {/if}
  </section>

  <aside class="panel">
    <div class="groups">
      {#if files.length > 1}
        <p class="note">
          Changes apply to all {files.length} files. The preview shows {baseName(firstFile)}.
        </p>
      {/if}

      {#if isVideo}
        <section>
          <h4>
            Trim
            {#if trimmed}
              <button class="ghost link" onclick={() => { inF = 0; outMoved = null; cutOn = false; }}>Reset</button>
            {/if}
          </h4>
          <div class="fields">
            <label class="unit wide">
              <span>First frame</span>
              <input type="number" value={inF} onchange={(e) => commit(e, setIn, () => inF)} />
            </label>
            <label class="unit wide">
              <span>Last frame</span>
              <input type="number" value={outF} onchange={(e) => commit(e, setOut, () => outF)} />
            </label>
          </div>
          {#if files.length > 1 && (inF > 0 || outF < last)}
            <p class="note">
              Every clip loses {inF} frame{inF === 1 ? "" : "s"} from its start and {last - outF} from its end.
            </p>
          {/if}
          <label class="check">
            <input type="checkbox" checked={cutOn} onchange={(e) => toggleCut(e.currentTarget.checked)} />
            Cut out a section
          </label>
          {#if cutOn}
            <div class="fields">
              <label class="unit wide">
                <span>From</span>
                <input type="number" value={cutFrom} onchange={(e) => commit(e, (v) => (cutFrom = clamp(Math.round(v), 0, cutTo)), () => cutFrom)} />
              </label>
              <label class="unit wide">
                <span>To</span>
                <input type="number" value={cutTo} onchange={(e) => commit(e, (v) => (cutTo = clamp(Math.round(v), cutFrom, last)), () => cutTo)} />
              </label>
            </div>
          {/if}
        </section>

      {/if}

      <section>
        <h4>Crop {#if cropActive}<button class="ghost link" onclick={resetCrop}>Reset</button>{/if}</h4>
        <select bind:value={aspectMode} onchange={onAspectChange} aria-label="Crop shape">
          <option value="free">Any shape</option>
          <option value="original">Same as original</option>
          <option value="16:9">16:9</option>
          <option value="9:16">9:16</option>
          <option value="1:1">1:1</option>
          <option value="4:5">4:5</option>
          <option value="4:3">4:3</option>
        </select>
        <div class="fields">
          {#each [
            { label: "W", get: () => cropW, set: setW },
            { label: "H", get: () => cropH, set: setH },
            { label: "X", get: () => cropX, set: (v: number) => (cropX = clamp(Math.round(v), 0, srcW - cropW)) },
            { label: "Y", get: () => cropY, set: (v: number) => (cropY = clamp(Math.round(v), 0, srcH - cropH)) },
          ] as f (f.label)}
            <label class="unit">
              <span>{f.label}</span>
              <input type="number" value={f.get()} onchange={(e) => commit(e, f.set, f.get)} />
            </label>
          {/each}
        </div>
      </section>

      <section>
        <h4>Turn and flip</h4>
        <div class="turns">
          <button onclick={() => turn(-90)} title="Turn left" aria-label="Turn left"><Neaticon name="arrow-rotate-left-2" /></button>
          <button onclick={() => turn(90)} title="Turn right" aria-label="Turn right"><span class="mirror"><Neaticon name="arrow-rotate-left-2" /></span></button>
          <button class:on={flipH} aria-pressed={flipH} onclick={() => (flipH = !flipH)} title="Mirror left to right" aria-label="Mirror left to right">
            <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" aria-hidden="true"><path d="M8 2v12" stroke-dasharray="1.6 1.6" /><path d="M6 4.5v7H2z" /><path d="M10 4.5v7h4z" fill="currentColor" /></svg>
          </button>
          <button class:on={flipV} aria-pressed={flipV} onclick={() => (flipV = !flipV)} title="Mirror top to bottom" aria-label="Mirror top to bottom">
            <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" aria-hidden="true"><path d="M2 8h12" stroke-dasharray="1.6 1.6" /><path d="M4.5 6h7V2z" /><path d="M4.5 10h7v4z" fill="currentColor" /></svg>
          </button>
          <span class="muted">{rotate ? `${rotate}°` : ""}</span>
        </div>
      </section>

      {#if isVideo}
        <section>
          <h4>Speed</h4>
          <label class="unit">
            <span>×</span>
            <input type="number" value={speed} onchange={(e) => commit(e, (v) => (speed = clamp(v, 0.1, 10)), () => speed)} />
          </label>
          {#if speedActive}
            <select bind:value={interp} aria-label="New frames" title="How frames are made up when the speed changes. Smooth motion looks best and takes much longer.">
              <option value="drop">Repeat or drop frames</option>
              <option value="blend">Blend frames together</option>
              <option value="motion">Smooth motion (slow)</option>
            </select>
          {/if}
          <label class="check"><input type="checkbox" bind:checked={reverse} /> Play backwards</label>
          {#if info?.has_audio}
            <label class="check"><input type="checkbox" bind:checked={removeAudio} /> Remove sound</label>
          {/if}
        </section>
      {/if}

      <section>
        <h4>Colour</h4>
        <Segmented
          label="Colour"
          bind:value={look}
          options={[
            { value: "none", label: "Original" },
            { value: "grey", label: "Greyscale" },
            { value: "invert", label: "Invert" },
          ]}
        />
      </section>

      <section>
        <h4 title="Adds a margin to the short sides instead of cropping the long ones.">Pad to a square</h4>
        <Segmented label="Pad to a square" bind:value={square} options={squareOptions} />
      </section>
    </div>

    <footer>
      <label class="check" class:danger={overwrite} title="The original can't be brought back.">
        <input type="checkbox" bind:checked={overwrite} /> Overwrite {files.length > 1 ? "the originals" : "the original"}
      </label>
      {#if startError}<p class="note danger">{startError}</p>{/if}
      <div class="buttons">
        <button class="ghost" onclick={cancel}>Cancel</button>
        <button class="primary" class:destructive={overwrite} onclick={apply} disabled={!valid || starting}>
          {overwrite ? "Overwrite" : "Save"}{files.length > 1 ? ` ${files.length} files` : overwrite ? "" : " a copy"}
        </button>
      </div>
    </footer>
  </aside>
</main>

<style>
  .shell {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 256px;
    height: 100vh;
    background: var(--c-surface);
  }
  .view { display: flex; flex-direction: column; min-height: 0; padding: 14px; gap: 10px; }

  /* ---- Preview ---- */
  .stage {
    position: relative;
    flex: 1;
    min-height: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--c-surface-2);
    border-radius: var(--r-lg);
    overflow: hidden;
    touch-action: none;
  }
  .picture { position: relative; flex: none; overflow: hidden; }
  .picture video, .picture img { display: block; width: 100%; height: 100%; }
  .picture .grey { filter: grayscale(1); }
  .picture .invert { filter: invert(1); }
  .crop {
    position: absolute;
    cursor: move;
    outline: 1px solid rgba(255, 255, 255, 0.95);
    /* One huge shadow darkens everything outside the rectangle; the
       picture clips it. */
    box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.35), 0 0 0 9999px rgba(12, 12, 14, 0.55);
  }
  .handle { position: absolute; width: 22px; height: 22px; margin: -11px; }
  .handle::after {
    content: "";
    position: absolute;
    inset: 6px;
    background: #fff;
    border-radius: 2px;
    box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.35);
  }
  /* Pulled in at the edges so a full-frame crop still shows its handles. */
  .handle.nw, .handle.w, .handle.sw { left: 5px; }
  .handle.ne, .handle.e, .handle.se { left: calc(100% - 5px); }
  .handle.n, .handle.s { left: 50%; cursor: ns-resize; }
  .handle.nw, .handle.n, .handle.ne { top: 5px; }
  .handle.sw, .handle.s, .handle.se { top: calc(100% - 5px); }
  .handle.w, .handle.e { top: 50%; cursor: ew-resize; }
  .handle.nw, .handle.se { cursor: nwse-resize; }
  .handle.ne, .handle.sw { cursor: nesw-resize; }
  .chip {
    position: absolute;
    bottom: 10px;
    padding: 4px 10px;
    border-radius: var(--r-pill);
    background: rgba(12, 12, 14, 0.72);
    color: #fff;
    font-size: var(--fs-12);
    font-variant-numeric: tabular-nums;
  }

  /* ---- Timeline ---- */
  .transport { display: flex; align-items: center; gap: 12px; }
  .transport.off { opacity: 0.45; pointer-events: none; }
  .play { width: 32px; padding: 0; flex: none; }
  .play svg { width: 13px; height: 13px; }
  .track {
    position: relative;
    flex: 1;
    height: 32px;
    border-radius: var(--r-md);
    background: var(--c-surface-3);
    cursor: pointer;
    touch-action: none;
  }
  .kept {
    position: absolute;
    top: 0;
    bottom: 0;
    background: var(--c-primary-tint);
    box-shadow: inset 0 2px 0 var(--c-primary), inset 0 -2px 0 var(--c-primary);
  }
  .end {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 10px;
    background: var(--c-primary);
    cursor: ew-resize;
  }
  .end::after {
    content: "";
    position: absolute;
    inset: 11px 4px;
    background: rgba(255, 255, 255, 0.85);
    border-radius: 1px;
  }
  .end.in { margin-left: -2px; border-radius: var(--r-md) 0 0 var(--r-md); }
  .end.out { margin-left: -8px; border-radius: 0 var(--r-md) var(--r-md) 0; }
  .hole {
    position: absolute;
    top: 0;
    bottom: 0;
    background: repeating-linear-gradient(-45deg, var(--c-surface-3) 0 5px, #dcdcdc 5px 10px);
  }
  .grip { position: absolute; top: 6px; bottom: 6px; width: 8px; border-radius: 3px; background: var(--c-warning); cursor: ew-resize; }
  .head {
    position: absolute;
    top: -4px;
    bottom: -4px;
    width: 2px;
    margin-left: -1px;
    background: var(--c-text);
    border-radius: 1px;
    pointer-events: none;
  }
  .count {
    min-width: 76px;
    text-align: right;
    font-size: var(--fs-12);
    font-variant-numeric: tabular-nums;
    color: var(--c-text-2);
  }
  .under { display: flex; align-items: center; gap: 12px; font-size: var(--fs-12); }
  .under .muted { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .still { display: flex; gap: 6px; }
  .still select { width: 78px; }

  /* ---- Options ---- */
  .panel {
    display: flex;
    flex-direction: column;
    min-height: 0;
    border-left: 1px solid var(--c-border);
  }
  .groups { flex: 1; min-height: 0; overflow-y: auto; padding: 14px 14px 4px; display: flex; flex-direction: column; gap: 16px; }
  .groups section { display: flex; flex-direction: column; gap: 7px; }
  h4 { display: flex; align-items: center; justify-content: space-between; min-height: 20px; font-size: var(--fs-13); }
  .link { min-height: 0; padding: 1px 8px; font-size: var(--fs-12); font-family: var(--font-sans); }
  .fields { display: grid; grid-template-columns: 1fr 1fr; gap: 6px; }
  .unit { position: relative; margin: 0; }
  .unit > span {
    position: absolute;
    left: 9px;
    top: 0;
    line-height: var(--tap-min);
    font-size: var(--fs-12);
    font-weight: 400;
    color: var(--c-text-4);
    pointer-events: none;
  }
  .unit input { padding-left: 26px; text-align: right; font-variant-numeric: tabular-nums; }
  .unit.wide { display: flex; flex-direction: column; gap: 3px; }
  .unit.wide > span { position: static; line-height: 1.3; color: var(--c-text-3); }
  .unit.wide input { padding-left: 10px; }
  .check {
    display: flex;
    align-items: center;
    gap: 7px;
    margin: 0;
    font-size: var(--fs-13);
    font-weight: 400;
    color: var(--c-text-2);
  }
  .note { font-size: var(--fs-12); color: var(--c-text-3); line-height: 1.4; }
  .danger { color: var(--c-danger); }
  .turns { display: flex; align-items: center; gap: 6px; font-size: var(--fs-12); }
  .turns button { width: 36px; padding: 0; border-radius: var(--r-md); }
  .turns button.on { background: var(--c-primary-tint); border-color: var(--c-primary); color: var(--c-primary-press); }
  .turns svg { width: 15px; height: 15px; }
  .turns .muted { margin-left: 4px; }
  .mirror { display: inline-flex; transform: scaleX(-1); }

  footer { padding: 12px 14px 14px; border-top: 1px solid var(--c-border); display: flex; flex-direction: column; gap: 10px; }
  .buttons { display: flex; justify-content: flex-end; gap: 6px; }
  .buttons .primary { flex: 1; }
  .primary.destructive { background: var(--c-danger); border-color: var(--c-danger); box-shadow: none; }
</style>
