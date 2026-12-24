<script lang="ts">
  import { onMount, tick } from "svelte";
  import { getCurrentWindow, LogicalSize } from "@tauri-apps/api/window";
  import * as api from "$lib/api";
  import { windowDrag } from "$lib/windowDrag";
  import Neaticon from "$lib/components/Neaticon.svelte";
  import type { ProgressEvent, Preset } from "$lib/types";

  let ev = $state<ProgressEvent | null>(null);
  let finished = $state(false);
  let errored = $state(false);
  let errorMsg = $state<string | null>(null);
  let totalDone = $state(0);
  // What the encoder last said it was doing. Progress ticks carry no
  // message, so this keeps the line from flickering back to a default.
  let status = $state("Starting…");
  let lastOutput = $state("");
  // What went wrong (or came out differently than asked), per file.
  let problems = $state<{ file: string; message: string; failed: boolean }[]>([]);
  const failures = $derived(problems.filter((p) => p.failed).length);

  // Step the mount lifecycle goes through. Surfaced in the UI while the
  // window is still in its pre-progress state so a stall is visibly
  // localized instead of just showing "Preparing…" forever.
  let phase = $state<string>("mount");

  // When the failure is "<ffmpeg binary> not found…" we offer the user an
  // inline one-click download path so they don't have to hunt for the
  // Settings tab after a failed right-click conversion.
  //
  // The binary name is platform-dependent — `ffmpeg.exe` on Windows,
  // `ffmpeg` on macOS (ffmpeg.rs::FFMPEG_FILENAME) — so the match has to
  // treat the extension as optional. Matching the Windows spelling only
  // meant this recovery path never fired on macOS.
  const FFMPEG_MISSING_RE = /\bffmpeg(\.exe)? not found\b/i;
  let dl = $state<{
    active: boolean;
    phase: string;
    percent: number | null;
    message: string | null;
    done: boolean;
  }>({ active: false, phase: "", percent: null, message: null, done: false });
  const ffmpegMissing = $derived(
    errored && !!errorMsg && FFMPEG_MISSING_RE.test(errorMsg),
  );

  // The window starts at the height of one progress line. Fit it to the
  // content whenever there is more to show: an error to read, the FFmpeg
  // download.
  const WIDTH = 340;
  const MIN_HEIGHT = 64;
  let body = $state<HTMLElement | null>(null);
  $effect(() => {
    // Everything that changes the height.
    void [finished, needsReading, problems.length, dl.active, dl.done, dl.message, ffmpegMissing];
    void tick().then(() => {
      const height = Math.max(MIN_HEIGHT, Math.ceil(body?.offsetHeight ?? 0));
      return getCurrentWindow().setSize(new LogicalSize(WIDTH, height));
    }).catch(() => {});
  });

  // Auto-close delay after the finish event. Short enough to feel snappy,
  // long enough to glimpse the "Done" tick. Only for clean runs: a window
  // with an error or a warning in it stays until it's dismissed. It used
  // to go after 3 seconds, taking the only explanation with it.
  const CLOSE_DELAY_MS = 1500;
  const needsReading = $derived(errored || problems.length > 0);
  // Hard safety net: if nothing has happened for this long, give up.
  // Prevents the window from sitting there forever if the backend stalls
  // (e.g. FFmpeg command hung) or if encode-finished was missed somehow.
  const STALL_CLOSE_MS = 10 * 60 * 1000;

  let closeTimer: ReturnType<typeof setTimeout> | null = null;
  let stallTimer: ReturnType<typeof setTimeout> | null = null;
  // `$state` because the template reads it. It happens to render
  // correctly today only because `phase` is assigned in the same batch
  // and drags the re-render along with it; as a plain `let` this is one
  // refactor away from a label that never updates.
  let didStart = $state(false);

  function baseName(path: string): string {
    return path.split(/[\\/]/).pop() || path;
  }

  async function closeWindow() {
    // Try a graceful close first. If that fails — Tauri ACL rejection,
    // a close-requested handler swallowing the request, whatever — fall
    // through to destroy() which is non-interceptable. Surface any error
    // so we don't silently hang on a "Done" screen forever.
    const w = getCurrentWindow();
    try {
      await w.close();
    } catch (err) {
      console.error("[progress] close() failed, trying destroy():", err);
      try {
        await w.destroy();
      } catch (err2) {
        console.error("[progress] destroy() also failed:", err2);
      }
    }
  }

  function closeSoon(delay: number) {
    if (closeTimer) return; // already scheduled
    closeTimer = setTimeout(() => {
      void closeWindow();
    }, delay);
  }

  function armStallTimer() {
    if (stallTimer) clearTimeout(stallTimer);
    stallTimer = setTimeout(() => {
      // Nothing happened for a long time — bail.
      errored = true;
      errorMsg = "Encoding appears to have stalled.";
      finished = true;
      // This window is about to stop reporting on the job, so don't
      // leave it running unseen.
      api.cancelEncode().catch(() => {});
    }, STALL_CLOSE_MS);
  }

  // Only words: this window is gone in a moment. The menu has the link.
  let updateOut = $state(false);

  function finish(total: number) {
    if (finished) return;
    finished = true;
    void api.getUpdateNotice().then((info) => { updateOut = !!info; });
    totalDone = total;
    if (stallTimer) {
      clearTimeout(stallTimer);
      stallTimer = null;
    }
    if (!needsReading) closeSoon(CLOSE_DELAY_MS);
  }

  async function downloadFfmpeg() {
    dl = { active: true, phase: "starting", percent: 0, message: "Starting…", done: false };
    // Prevent the error-close from firing behind the download.
    if (closeTimer) { clearTimeout(closeTimer); closeTimer = null; }
    await api.onFfmpegDownload((e) => {
      dl.phase = e.phase;
      dl.percent = e.percent;
      dl.message = e.message;
      if (e.phase === "done") {
        dl.active = false;
        dl.done = true;
        // FFmpeg is now installed; close the progress window so the user
        // can retry the SendTo invocation. (We don't re-run automatically
        // because that would surprise the user.)
        setTimeout(() => { void closeWindow(); }, 900);
      } else if (e.phase === "error") {
        dl.active = false;
        errorMsg = e.message ?? "FFmpeg download failed";
      } else {
        dl.active = true;
      }
    });
    try {
      await api.downloadFfmpeg();
    } catch (err) {
      dl.active = false;
      errorMsg = String(err);
    }
  }

  onMount(async () => {
    // Outer try/catch so an unexpected throw in the mount chain surfaces
    // to the UI instead of leaving the window frozen at "Preparing…".
    try {
      // Reveal the window once the webview has actually committed the
      // first paint — `onMount` fires the moment the DOM is built, but
      // the pixels are still a frame or two behind. Showing before the
      // paint commits produced a blank-frame flash. `afterFirstPaint()`
      // waits two RAFs which is the standard "next frame is on screen"
      // idiom.
      //
      // The setFocus() call is what activates the app on macOS. Without
      // it, when the picker closes itself right after kicking off the
      // encode, Offspring loses activation and the (already always-on-
      // top) progress window opens beneath whatever's now in front —
      // typically Finder. The trim/modify/compare windows hit the same
      // issue and use the same dance to recover.
      //
      // Unlike those dialogs, we keep alwaysOnTop set to `true` at the
      // end: the progress window is built with `.always_on_top(true)`
      // and is meant to stay above the user's other windows for the
      // entire encode, not just the first frame.
      //
      // Ignored failures: when the route is reached via in-place
      // navigation (Custom / Trim → /progress/) the window is already
      // visible and these calls are mostly no-ops.
      void (async () => {
        try {
          const w = getCurrentWindow();
          await api.afterFirstPaint();
          await w.show();
          await w.setAlwaysOnTop(true);
          await w.setFocus();
        } catch (err) {
          console.warn("[progress] show/focus failed:", err);
        }
      })();

      // OS-level close paths (Alt+F4, title-bar X, taskbar "Close
      // window") fire `tauri://close-requested` before the window
      // actually goes away. We intercept it to signal a cancel for
      // any in-flight encode — otherwise the background thread +
      // ffmpeg child keep running after the window's gone, churning
      // out a corrupted output file silently. Same cancel path as
      // the in-window ✕ button (see close() below).
      //
      // We don't preventDefault — the window should still close, we
      // just want the cancel signal to fire first. cancelEncode is
      // fire-and-forget; the actual ffmpeg kill happens inside ≤1s
      // on the Rust side regardless of whether this promise lands.
      void getCurrentWindow().onCloseRequested(() => {
        if (didStart && !finished) {
          api.cancelEncode().catch(() => {});
        }
      });

      phase = "subscribing";
      // Subscribe first so we don't miss early events.
      await api.onProgress((e) => {
        armStallTimer();
        if (e.stage === "error" || e.stage === "warning") {
          const failed = e.stage === "error";
          if (failed) {
            errored = true;
            errorMsg = e.message ?? errorMsg;
          }
          problems.push({
            file: baseName(e.input),
            message: e.message ?? "Something went wrong.",
            failed,
          });
          return;
        }
        if (e.message && e.stage !== "done") status = e.message;
        if (e.stage === "done" && e.message) lastOutput = baseName(e.message);
        ev = e;
        // Fallback: if the very last file reports a per-file "done", schedule
        // a graceful close even if `encode-finished` never arrives. We give
        // the backend a short grace window to emit the real finished event.
        if (e.stage === "done" && e.file_index === e.total_files) {
          setTimeout(() => {
            if (!finished) finish(e.total_files);
          }, 400);
        }
      });
      await api.onFinished((total) => finish(total));

      // Resolve pending preset + files and kick off.
      phase = "resolving preset";
      let files: string[] = [];
      let preset: Preset | undefined;
      // The Compare grid dialog passes its two choices in the URL. Every
      // other parameter travels with the window's job.
      const search = new URLSearchParams(window.location.search);
      const isCompareGrid = search.get("mode") === "compare-grid";
      const compareGridCols = Math.max(1, parseInt(search.get("cols") ?? "2", 10) || 2);
      const compareGridLayout: "grid" | "mosaic" =
        search.get("layout") === "mosaic" ? "mosaic" : "grid";
      const [job, allPresets] = await Promise.all([api.getPendingJob(), api.listPresets()]);
      files = job.files;
      preset = job.custom_preset ?? allPresets.find((p) => p.id === job.preset_id);

      if (files.length === 0) {
        // Nothing to do — close immediately so we don't leave a blank dialog.
        phase = "no files";
        closeSoon(0);
        return;
      }
      const mode = isCompareGrid ? "compare-grid" : (job.tool ?? "encode");
      // Tools derive their own settings from the inputs, so only a
      // plain encode needs a resolved preset.
      if (mode === "encode" && !preset) {
        errored = true;
        errorMsg = job.preset_id
          ? `The preset "${job.preset_id}" no longer exists. The menu entry is out of date.`
          : "No preset was chosen.";
        finish(0);
        return;
      }
      if (mode === "merge" && files.length < 2) {
        errored = true;
        errorMsg = "Merge needs at least two files. Select two or more and try again.";
        finish(0);
        return;
      }
      if (mode === "compare" && files.length < 2) {
        errored = true;
        errorMsg = "Compare needs at least two files. Select two or more and try again.";
        finish(0);
        return;
      }
      phase = `starting ${mode}`;
      armStallTimer();
      didStart = true;
      if (mode === "modify") {
        await api.encodeModify(files);
      } else if (mode === "merge") {
        // Merge derives its own settings from the first file — no
        // preset is sent through the wire.
        await api.encodeMerge(files);
      } else if (mode === "greyscale") {
        await api.encodeGrayscale(files);
      } else if (mode === "compare-grid") {
        // Compare-grid: cols + layout came in via URL params from the
        // /compare-grid/ dialog. Files were stashed in app state via
        // prepareCompareGridEncode before the dialog's goto() call.
        if (files.length < 2) {
          errored = true;
          errorMsg = "Compare grid needs at least two files.";
          finish(0);
          return;
        }
        await api.encodeCompareGrid(files, compareGridCols, compareGridLayout);
      } else if (mode === "compare") {
        await api.encodeCompare(files);
      } else if (mode === "overlay") {
        await api.encodeOverlay(files);
      } else if (mode === "invert") {
        await api.encodeInvert(files);
      } else if (mode === "make-square") {
        await api.encodeMakeSquare(files);
      } else {
        await api.encode(files, preset!);
      }
      phase = "encoding";
    } catch (err) {
      // Anything that throws — listen(), invoke() failure, serde rejection,
      // FFmpeg-not-found — lands here and surfaces to the user.
      errored = true;
      errorMsg = `${phase} failed: ${String(err)}`;
      finish(0);
    }
  });

  async function close() {
    // If an encode is in flight when the user clicks ✕, signal a
    // cancel to the Rust side BEFORE closing the window. Without
    // this, closing the window leaves the background thread +
    // ffmpeg child process running forever, silently churning out
    // a corrupted output file. The cancel flips a process-wide
    // atomic that `run_with_progress` polls once per second; the
    // ffmpeg child gets killed and the partial output gets deleted
    // via `cleanup_partial_output`.
    //
    // We don't await the encode finishing (cancel is fire-and-
    // forget) — the user wants the window gone NOW, not after a
    // graceful shutdown. The cancel propagates inside ≤1s either
    // way; the window close happens immediately.
    // One failed file doesn't end a batch, so `errored` says nothing
    // about whether there is still something to cancel.
    if (didStart && !finished) {
      try { await api.cancelEncode(); } catch { /* fire-and-forget */ }
    }
    void closeWindow();
  }
</script>

<!-- No system titlebar on this window: the body drags it, and the ✕ is
     the only control a toast needs. -->
<main class="toast" use:windowDrag={{ maximize: false }}>
  <div class="body" bind:this={body}>
    {#if !finished}
      <div class="line">
        <span class="name" title={ev?.input}>{ev ? baseName(ev.input) : "Getting ready…"}</span>
        <button class="x" onclick={close} aria-label="Close" title="Cancel"><Neaticon name="x" /></button>
      </div>
      <div class="line sub">
        <span class="status">
          {ev && ev.total_files > 1 ? `${ev.file_index} of ${ev.total_files} · ` : ""}{didStart ? status : `Preparing… (${phase})`}
        </span>
        <span class="pct">{ev?.percent != null ? Math.round(ev.percent * 100) + "%" : ""}</span>
      </div>
      <div class="bar">
        <div
          class="fill"
          class:indet={ev?.percent == null}
          style={ev?.percent != null ? `width: ${ev.percent * 100}%;` : ""}
        ></div>
      </div>
    {:else}
      <div class="line">
        <span class="mark" class:err={errored} class:warn={!errored && needsReading}>
          {#if needsReading}!{:else}<Neaticon name="check" />{/if}
        </span>
        <span class="name">
          {#if dl.done}
            FFmpeg installed
          {:else if ffmpegMissing}
            FFmpeg is missing
          {:else if errored && totalDone > 1}
            {failures} of {totalDone} files failed
          {:else if errored}
            That didn't work
          {:else if needsReading}
            Done, with a note
          {:else}
            Done
          {/if}
        </span>
        {#if updateOut && !needsReading}<span class="sub">Update available</span>{/if}
        <button class="x" onclick={close} aria-label="Close" title="Close"><Neaticon name="x" /></button>
      </div>
      {#if dl.done}
        <p class="sub indent">Send your files again to convert them.</p>
      {:else if dl.active}
        <div class="line sub indent">
          <span class="status">{dl.phase === "extracting" ? "Unpacking FFmpeg…" : (dl.message ?? "Downloading FFmpeg…")}</span>
          <span class="pct">{dl.percent != null ? Math.round(dl.percent) + "%" : ""}</span>
        </div>
        <div class="bar">
          <div
            class="fill"
            class:indet={dl.percent == null}
            style={dl.percent != null ? `width: ${dl.percent}%;` : ""}
          ></div>
        </div>
      {:else if ffmpegMissing}
        <p class="sub indent">Offspring needs it to convert anything. It's a one-time download of about 160 MB.</p>
        <button class="primary indent" onclick={downloadFfmpeg}>Download FFmpeg</button>
      {:else if needsReading}
        <div class="problems" data-no-drag>
          {#each problems as p}
            <p><strong>{p.file}</strong> {p.message}</p>
          {:else}
            <p>{errorMsg}</p>
          {/each}
        </div>
      {:else}
        <p class="sub indent status">
          {totalDone > 1 ? `${totalDone} files saved` : lastOutput || "Saved"}
        </p>
      {/if}
    {/if}
  </div>
</main>

<style>
  .toast {
    height: 100vh;
    overflow: hidden;
    background: var(--c-surface);
    cursor: default;
    -webkit-user-select: none;
    user-select: none;
  }
  /* Sized by its content; the window is then fitted to it. */
  .body {
    position: relative;
    min-height: 64px;
    padding: 10px 8px 12px 14px;
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 2px;
  }
  .line { display: flex; align-items: center; gap: 8px; min-width: 0; }
  .name {
    flex: 1;
    min-width: 0;
    font-size: var(--fs-13);
    font-weight: 600;
    line-height: 22px;
    color: var(--c-text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .sub { font-size: var(--fs-12); line-height: 18px; color: var(--c-text-3); padding-right: 6px; }
  .status { flex: 1; min-width: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .pct { font-variant-numeric: tabular-nums; }
  .x {
    width: 22px;
    height: 22px;
    min-height: 0;
    padding: 0;
    border: none;
    background: transparent;
    box-shadow: none;
    color: var(--c-text-4);
  }
  .x:hover { background: var(--c-surface-3); color: var(--c-text); }
  .x :global(.neaticon) { width: 12px; height: 12px; }

  /* Along the bottom edge, where it costs no height. */
  .bar {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    height: 3px;
    background: var(--c-surface-3);
    overflow: hidden;
  }
  .fill { height: 100%; background: var(--c-primary); transition: width 200ms ease; }
  .fill.indet { width: 35%; animation: slide 1.2s ease-in-out infinite; }
  @keyframes slide {
    0%   { transform: translateX(-100%); }
    100% { transform: translateX(300%); }
  }

  .mark {
    width: 18px;
    height: 18px;
    flex: none;
    border-radius: 50%;
    background: var(--c-success);
    color: #fff;
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 12px;
    font-weight: 700;
  }
  .mark :global(.neaticon) { width: 11px; height: 11px; }
  .mark.err { background: var(--c-danger); }
  .mark.warn { background: var(--c-warning); }
  .indent { margin-left: 26px; }
  button.primary { align-self: flex-start; margin-top: 6px; }

  /* ffmpeg errors run to many lines: scroll them, and let them be
     selected so they can be pasted into a bug report. */
  .problems {
    max-height: 132px;
    overflow-y: auto;
    margin: 2px 6px 0 26px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: var(--fs-12);
    color: var(--c-text-2);
    cursor: text;
    -webkit-user-select: text;
    user-select: text;
  }
  .problems p { white-space: pre-wrap; overflow-wrap: anywhere; }
</style>
