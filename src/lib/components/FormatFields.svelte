<script lang="ts">
  import type {
    Preset, Format, ImageCodec, ProResProfile, GifLoopMode, VideoCodec, AudioCodec,
  } from "$lib/types";

  // The `min`/`max` attributes on a number input only gate the stepper
  // and form validation — a typed or pasted value sails straight past
  // them. Without clamping, a stray "-1" width or a CRF of 500 was
  // written into the preset and handed to ffmpeg's filter graph
  // verbatim. `parseInt` also yields NaN for junk, which serialises to
  // `null` and silently wipes the field.
  //
  // `clampInt` keeps the field REQUIRED (falls back when unparseable);
  // `clampIntOrNull` keeps the "empty means auto/no limit" semantics
  // that width, height, fps and target-size rely on.
  function clampInt(raw: string, min: number, max: number, fallback: number): number {
    const n = parseInt(raw, 10);
    if (!Number.isFinite(n)) return fallback;
    return Math.min(max, Math.max(min, n));
  }

  function clampIntOrNull(raw: string, min: number, max: number): number | null {
    if (raw === "") return null;
    const n = parseInt(raw, 10);
    if (!Number.isFinite(n)) return null;
    return Math.min(max, Math.max(min, n));
  }

  // Clamping used to run on every keystroke, and because the box renders
  // from the clamped state, a partial entry outside the range was
  // rewritten under the cursor: typing "1" into a width field (min 2)
  // became "2", so "1920" came out as "2920", and a palette field (min 8)
  // could never be typed as 16 or 64. Clearing a required field with
  // Backspace snapped it straight back to the fallback. These helpers
  // run on `change` instead — blur or Enter on a number input — so the
  // user finishes typing before anything is clamped.
  //
  // The result is written back into the box explicitly: Svelte only
  // re-renders `value` when the stored number changes, so a "1" clamped
  // to an already-stored 2 would otherwise stay on screen as "1".
  function commitInt(
    e: Event, min: number, max: number, fallback: number, apply: (v: number) => void,
  ) {
    const el = e.currentTarget as HTMLInputElement;
    const v = clampInt(el.value, min, max, fallback);
    apply(v);
    el.value = String(v);
  }

  function commitIntOrNull(
    e: Event, min: number, max: number, apply: (v: number | null) => void,
  ) {
    const el = e.currentTarget as HTMLInputElement;
    const v = clampIntOrNull(el.value, min, max);
    apply(v);
    el.value = v == null ? "" : String(v);
  }
  import { getPlatform } from "$lib/api";
  let { preset }: { preset: Preset } = $props();

  // Platform check, fetched once and cached. Drives whether the NVENC
  // checkbox renders — Mac silently falls back to libx264 regardless
  // of the toggle's value, so showing the checkbox there would be
  // honestly misleading. Defaults to "windows" until the async call
  // resolves so first-paint on Windows isn't a flash of missing UI.
  let platform = $state<"windows" | "macos" | "linux">("windows");
  $effect(() => {
    getPlatform().then((p) => { platform = p; });
  });

  // Per-codec quality field metadata: label, range, default, and
  // whether the field is a quality slider or a compression-level dial
  // (PNG is lossless — its "quality" is really speed-vs-size). Pulled
  // out so the template stays declarative and adding a new codec
  // means adding one row here, not surgery on three Svelte blocks.
  const IMG_QUALITY: Record<
    ImageCodec,
    { label: string; min: number; max: number; default: number; hint: string }
  > = {
    png:  { label: "Compression level (0–9)", min: 0,  max: 9,   default: 6,  hint: "0 = fastest / largest, 9 = slowest / smallest. PNG is lossless either way." },
    jpeg: { label: "Quality (1–100)",         min: 1,  max: 100, default: 85, hint: "Higher = better quality, larger file. 85 is the standard 'web-quality' default." },
    webp: { label: "Quality (0–100)",         min: 0,  max: 100, default: 80, hint: "Higher = better. Lossy. 80 is a sensible default for web-shareable images." },
    avif: { label: "CRF (0–63, lower=better)", min: 0,  max: 63,  default: 24, hint: "Lower = better quality, larger file. 24 is a good middle ground." },
  };

  // Every video codec has its own CRF scale. Mirrors `crf_scale` in
  // encoder.rs; the defaults look about the same as each other.
  const CRF: Record<VideoCodec | "vp9", { max: number; default: number }> = {
    h264: { max: 51, default: 23 },
    hevc: { max: 51, default: 26 },
    av1:  { max: 63, default: 35 },
    vp9:  { max: 63, default: 31 },
  };
  const scaleOf = (p: Preset) => CRF[p.format === "webm" ? "vp9" : (p.video_codec ?? "h264")];
  const crf = $derived(scaleOf(preset));

  // Change format or codec and bring the quality along: an untouched
  // default becomes the new codec's default, anything else only has to fit
  // its range.
  function switchScale(change: () => void) {
    const before = scaleOf(preset);
    change();
    const after = scaleOf(preset);
    if (preset.crf === before.default) preset.crf = after.default;
    else if (preset.crf != null) preset.crf = Math.min(after.max, preset.crf);
  }

  // Default the codec to PNG when format flips to image and no codec
  // is set yet; saves the user one click on a fresh preset.
  $effect(() => {
    if (preset.format === "image" && !preset.image_codec) {
      preset.image_codec = "png";
      if (preset.image_quality == null) {
        preset.image_quality = IMG_QUALITY.png.default;
      }
    }
  });
</script>

{#snippet speedSelect()}
  <select
    value={String(preset.speed ?? 1)}
    onchange={(e) => {
      const v = parseFloat((e.currentTarget as HTMLSelectElement).value);
      preset.speed = !Number.isFinite(v) || v === 1 ? null : v;
    }}
  >
    <option value="0.5">0.5× (slow motion)</option>
    <option value="1">1× (normal)</option>
    <option value="1.5">1.5×</option>
    <option value="2">2×</option>
    <option value="3">3×</option>
    <option value="4">4×</option>
    <option value="6">6×</option>
    <option value="8">8×</option>
  </select>
{/snippet}

{#snippet audioBitrate(placeholder: string)}
  <div>
    <label>Audio bitrate</label>
    <input
      type="text"
      value={preset.audio_bitrate ?? ""}
      oninput={(e) => {
        const v = (e.currentTarget as HTMLInputElement).value;
        preset.audio_bitrate = v === "" ? null : v;
      }}
      {placeholder}
    />
  </div>
{/snippet}

<div class="grid">
  <div>
    <label>Format</label>
    <select
      value={preset.format}
      onchange={(e) => {
        const v = (e.currentTarget as HTMLSelectElement).value as Format;
        switchScale(() => (preset.format = v));
      }}
    >
      <option value="gif">GIF</option>
      <option value="mp4">MP4</option>
      <option value="webm">WebM</option>
      <option value="prores">ProRes (.mov)</option>
      <option value="image">Image</option>
      <option value="audio">Audio</option>
    </select>
  </div>
  <div>
    <label>Suffix</label>
    <input type="text" bind:value={preset.suffix} placeholder="_720p" />
  </div>
  {#if preset.format !== "audio"}
    <div>
      <label>Width (px)</label>
      <input
        type="number"
        value={preset.width ?? ""}
        onchange={(e) => commitIntOrNull(e, 2, 16384, (v) => (preset.width = v))}
        placeholder="auto"
      />
    </div>
    <div>
      <label>Height (px)</label>
      <input
        type="number"
        value={preset.height ?? ""}
        onchange={(e) => commitIntOrNull(e, 2, 16384, (v) => (preset.height = v))}
        placeholder="auto"
      />
    </div>
    {#if preset.width && preset.height}
      <div class="full">
        <label class="inline" title="When off, the size is a limit: the picture keeps its own shape, portrait clips use the size turned on its side, and small ones aren't enlarged.">
          <input
            type="checkbox"
            checked={preset.pad ?? true}
            onchange={(e) => {
              preset.pad = (e.currentTarget as HTMLInputElement).checked;
            }}
          />
          Fill the exact size with black bars
        </label>
      </div>
    {/if}
    {#if preset.format === "gif"}
      <!-- GIF frame timing, shown BOTH ways: fps and ms-per-frame are the
           same stored value (ms = 1000 / fps) rendered from two angles, so
           "what do 100 fps vs 5 fps get you" is never opaque. Editing
           either updates the other. The ms field commits on change (not
           per keystroke) so the round-tripped value doesn't fight the
           user mid-typing. -->
      <div>
        <label>FPS</label>
        <input
          type="number"
          min="1"
          max="100"
          value={preset.fps ?? ""}
          onchange={(e) => commitIntOrNull(e, 1, 100, (v) => (preset.fps = v))}
          placeholder="keep source"
        />
        <span class="hint">
          {preset.fps ? `= ${Math.round(1000 / preset.fps)} ms per frame` : "matches the source clip"}
        </span>
      </div>
      <div>
        <label title="How long each frame stays on screen — the same value as FPS, expressed as time. The GIF format stores time in whole 10 ms steps, so 10 ms (100 fps) is the fastest a GIF can express — and most players clamp anything under 20 ms to a slow 100 ms. 20 ms = 50 fps is the fastest speed that plays reliably everywhere; for faster motion use an MP4 preset.">
          Frame duration (ms)
        </label>
        <input
          type="number"
          min="10"
          max="1000"
          step="10"
          value={preset.fps ? Math.round(1000 / preset.fps) : ""}
          onchange={(e) => {
            const v = (e.currentTarget as HTMLInputElement).value;
            const ms = clampIntOrNull(v, 10, 1000);
            preset.fps = ms == null ? null : Math.max(1, Math.round(1000 / ms));
          }}
          placeholder="keep source"
        />
        <span class="hint" class:hint-warn={preset.fps != null && preset.fps > 50}>
          {#if preset.fps != null && preset.fps > 50}
            under 20 ms most players clamp to a slow 100 ms — 20 ms (50 fps) is the fastest reliable GIF speed
          {:else}
            GIF timing runs in 10 ms steps
          {/if}
        </span>
      </div>
      <div>
        <!-- Playback speed ≠ frame timing: 2× drops every other frame so
             the same motion plays in half the time, while the fps/ms
             fields above still control how the surviving frames tick.
             Stored as `speed` on the preset; the encoder clamps 0.1–10. -->
        <label title="Retimes the clip: 2× plays the same motion twice as fast by dropping frames (output duration halves). Frame timing above still applies to the result. Works best with FPS set — without it, retimed output lands on 30 fps.">
          Playback speed
        </label>
        {@render speedSelect()}
        {#if (preset.speed ?? 1) !== 1}
          <span class="hint">
            {preset.speed}× — same motion in {preset.speed! > 1 ? "less" : "more"} time; frames are {preset.speed! > 1 ? "dropped" : "duplicated"} to fit
          </span>
        {/if}
      </div>
    {:else if preset.format !== "image"}
      <!-- FPS is meaningless on still-image output; hide it instead of
           leaving a confusing always-empty field on image presets. -->
      <div>
        <label>FPS</label>
        <input
          type="number"
          value={preset.fps ?? ""}
          onchange={(e) => commitIntOrNull(e, 1, 240, (v) => (preset.fps = v))}
          placeholder="keep source"
        />
      </div>
    {/if}
    <div>
      <label>Crop</label>
      <select
        value={preset.crop ?? ""}
        onchange={(e) => {
          const v = (e.currentTarget as HTMLSelectElement).value;
          preset.crop = (v === "" ? null : v) as any;
        }}
      >
        <option value="">None</option>
        <option value="16:9">16:9 (horizontal)</option>
        <option value="9:16">9:16 (vertical)</option>
        <option value="1:1">1:1 (square)</option>
        <option value="4:3">4:3</option>
      </select>
    </div>
    {#if preset.format !== "image" && preset.format !== "prores"}
      <!-- Target-size logic is video-specific (computes bitrate or
           re-encodes at smaller widths). For images, file size is
           driven by codec quality which is set explicitly below.
           ProRes has no bitrate dial at all — size falls out of the
           profile and the resolution — so the field would be a lie. -->
      <div class="full">
        <label title="A ceiling, not a goal: clips that already fit keep their normal quality and size. When a clip would go over, MP4 and WebM bitrate is held down to fit and GIF width is scaled down until it does.">
          Target max size (MB) — auto-adjusts quality / width
        </label>
        <input
          type="number"
          min="1"
          step="1"
          value={preset.target_max_mb ?? ""}
          onchange={(e) => commitIntOrNull(e, 1, 100000, (v) => (preset.target_max_mb = v))}
          placeholder="no limit"
        />
      </div>
    {/if}
    <div class="full">
      <label class="inline">
        <input
          type="checkbox"
          checked={preset.grayscale ?? false}
          onchange={(e) => {
            preset.grayscale = (e.currentTarget as HTMLInputElement).checked;
          }}
        />
        Greyscale (desaturate output)
      </label>
    </div>
    {#if preset.format !== "image"}
      <!-- Frame-number burn-in is meaningless on a still — there's only
           one frame, and "1" stamped on every output is noise. -->
      <div class="full">
        <label class="inline" title="Burns the frame number in the top-left corner using Consolas.">
          <input
            type="checkbox"
            checked={preset.timecode ?? false}
            onchange={(e) => {
              preset.timecode = (e.currentTarget as HTMLInputElement).checked;
            }}
          />
          Burn-in frame number (timecode)
        </label>
      </div>
    {/if}
  {/if}
</div>

{#if preset.format === "image"}
  <h4 class="subhead">Image options</h4>
  <div class="grid">
    <div>
      <label>Codec</label>
      <select
        value={preset.image_codec ?? "png"}
        onchange={(e) => {
          const v = (e.currentTarget as HTMLSelectElement).value as ImageCodec;
          // Clamp the existing quality value into the new codec's
          // range so changing codec doesn't leave an out-of-range
          // number sitting in state. If the previous value would
          // have been the previous codec's default, also reset to
          // the new codec's default (heuristic: probably the user
          // hadn't customised yet).
          const prev = preset.image_codec ?? "png";
          const wasDefault = preset.image_quality === IMG_QUALITY[prev].default;
          preset.image_codec = v;
          if (wasDefault || preset.image_quality == null) {
            preset.image_quality = IMG_QUALITY[v].default;
          } else {
            const q = preset.image_quality;
            preset.image_quality = Math.max(IMG_QUALITY[v].min, Math.min(IMG_QUALITY[v].max, q));
          }
        }}
      >
        <option value="png">PNG (lossless)</option>
        <option value="jpeg">JPEG</option>
        <option value="webp">WebP</option>
        <option value="avif">AVIF</option>
      </select>
    </div>
    {#if preset.image_codec}
      {@const q = IMG_QUALITY[preset.image_codec]}
      <div>
        <label title={q.hint}>{q.label}</label>
        <input
          type="number"
          min={q.min}
          max={q.max}
          step="1"
          value={preset.image_quality ?? q.default}
          onchange={(e) => commitInt(e, q.min, q.max, q.default, (v) => (preset.image_quality = v))}
        />
      </div>
    {/if}
    <div class="full">
      <label class="inline" title="Removes EXIF, GPS coordinates, camera serial number, and other embedded metadata. Recommended for any image you plan to share publicly.">
        <input
          type="checkbox"
          checked={preset.strip_metadata ?? false}
          onchange={(e) => {
            preset.strip_metadata = (e.currentTarget as HTMLInputElement).checked;
          }}
        />
        Strip EXIF / GPS / metadata
      </label>
    </div>
  </div>
{:else if preset.format === "gif"}
  <h4 class="subhead">GIF options</h4>
  <div class="grid">
    <div>
      <label>Palette colors (max 256)</label>
      <input
        type="number"
        min="8"
        max="256"
        value={preset.palette_colors ?? 128}
        onchange={(e) => commitInt(e, 8, 256, 128, (v) => (preset.palette_colors = v))}
      />
    </div>
    <div>
      <label>Dither</label>
      <select bind:value={preset.dither}>
        <option value="bayer">Bayer (ordered, small)</option>
        <option value="sierra24a">Sierra 2-4A (quality)</option>
        <option value="floydsteinberg">Floyd–Steinberg</option>
        <option value="sierra2">Sierra 2</option>
        <option value="none">None</option>
      </select>
    </div>
    {#if preset.dither === "bayer"}
      <div>
        <label>Bayer scale (1–5)</label>
        <input
          type="number"
          min="1"
          max="5"
          value={preset.bayer_scale ?? 3}
          onchange={(e) => commitInt(e, 1, 5, 3, (v) => (preset.bayer_scale = v))}
        />
      </div>
    {/if}
    <div>
      <label title="Ping-pong appends a reversed copy of the clip (plays forward, then backward, forever) — roughly doubles the file size.">
        Loop
      </label>
      <select
        value={preset.loop_mode ?? "forever"}
        onchange={(e) => {
          preset.loop_mode = (e.currentTarget as HTMLSelectElement).value as GifLoopMode;
        }}
      >
        <option value="forever">Loop forever</option>
        <option value="once">Play once</option>
        <option value="pingpong">Ping-pong (forward + backward)</option>
      </select>
    </div>
  </div>
{:else if preset.format === "prores"}
  <h4 class="subhead">ProRes options</h4>
  <div class="grid">
    <div class="full">
      <label title="Higher tiers mean bigger files, not more settings — ProRes has no bitrate or CRF dial. Only the 4444 tiers carry an alpha channel.">
        Profile
      </label>
      <select
        value={preset.prores_profile ?? "hq"}
        onchange={(e) => {
          preset.prores_profile = (e.currentTarget as HTMLSelectElement)
            .value as ProResProfile;
        }}
      >
        <option value="proxy">Proxy — offline / review</option>
        <option value="lt">LT — light delivery</option>
        <option value="422">422 — standard</option>
        <option value="hq">422 HQ — house intermediate</option>
        <option value="4444">4444 — full chroma + alpha</option>
        <option value="4444xq">4444 XQ — highest bitrate + alpha</option>
      </select>
    </div>
    <p class="note full">
      {#if preset.prores_profile === "4444" || preset.prores_profile === "4444xq"}
        Alpha is kept automatically when the source has it — an RGBA render
        encodes as <code>yuva444p10le</code>, an opaque one as
        <code>yuv444p10le</code> so it doesn't carry an empty alpha plane.
      {:else}
        4:2:2, no alpha channel. Pick a 4444 tier if the source is an RGBA
        render and you need the matte to survive.
      {/if}
      Audio is written as uncompressed PCM.
    </p>
  </div>
{:else if preset.format === "audio"}
  <h4 class="subhead">Audio options</h4>
  <div class="grid">
    <div>
      <label>Codec</label>
      <select
        value={preset.audio_codec ?? "mp3"}
        onchange={(e) => {
          preset.audio_codec = (e.currentTarget as HTMLSelectElement).value as AudioCodec;
        }}
      >
        <option value="mp3">MP3</option>
        <option value="m4a">M4A (AAC)</option>
        <option value="wav">WAV (uncompressed)</option>
        <option value="flac">FLAC (lossless)</option>
      </select>
    </div>
    {#if preset.audio_codec !== "wav" && preset.audio_codec !== "flac"}
      {@render audioBitrate("192k")}
    {/if}
    <div>
      <label title="Voices and music keep their pitch.">Playback speed</label>
      {@render speedSelect()}
    </div>
    <p class="note full">
      Works on audio files and on videos with sound. Title and artist are kept.
    </p>
  </div>
{:else}
  <h4 class="subhead">{preset.format === "webm" ? "WebM" : "MP4"} options</h4>
  <div class="grid">
    {#if preset.format === "mp4"}
      <div class="full">
        <label>Video codec</label>
        <select
          value={preset.video_codec ?? "h264"}
          onchange={(e) => {
            const v = (e.currentTarget as HTMLSelectElement).value as VideoCodec;
            switchScale(() => (preset.video_codec = v));
          }}
        >
          <option value="h264">H.264 — plays everywhere</option>
          <option value="hevc">HEVC (H.265) — smaller files, newer players</option>
          <option value="av1">AV1 — smallest files, slowest to make</option>
        </select>
      </div>
    {/if}
    <div>
      <label title="Each codec has its own scale, so the same number means something different in each. {crf.default} is a good starting point here.">
        CRF (0–{crf.max}, lower = better)
      </label>
      <input
        type="number"
        min="0"
        max={crf.max}
        value={preset.crf ?? crf.default}
        onchange={(e) => commitInt(e, 0, crf.max, crf.default, (v) => (preset.crf = v))}
      />
    </div>
    <div>
      <label>Encoder preset</label>
      <select bind:value={preset.preset_speed}>
        <option value="ultrafast">ultrafast</option>
        <option value="superfast">superfast</option>
        <option value="veryfast">veryfast</option>
        <option value="faster">faster</option>
        <option value="fast">fast</option>
        <option value="medium">medium</option>
        <option value="slow">slow</option>
        <option value="slower">slower</option>
        <option value="veryslow">veryslow</option>
      </select>
    </div>
    <div>
      <label>Video bitrate</label>
      <input
        type="text"
        value={preset.video_bitrate ?? ""}
        oninput={(e) => {
          const v = (e.currentTarget as HTMLInputElement).value;
          preset.video_bitrate = v === "" ? null : v;
        }}
        placeholder="e.g. 2M (overrides CRF)"
      />
    </div>
    {@render audioBitrate("128k")}
    {#if preset.format === "webm"}
      <p class="note full">Transparency is kept when the source has it.</p>
    {:else if platform === "windows"}
      <div class="full">
        <label class="inline">
          <input
            type="checkbox"
            checked={preset.use_cuda ?? false}
            onchange={(e) => {
              preset.use_cuda = (e.currentTarget as HTMLInputElement).checked;
            }}
          />
          Use the NVIDIA GPU (NVENC) if available
        </label>
      </div>
    {/if}
  </div>
{/if}

<style>
  .grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px 12px;
    margin-bottom: 8px;
  }
  .grid .full { grid-column: 1 / -1; }
  /* One-line derived-value readout under a field (e.g. "≈ 25 fps"). */
  .hint {
    display: block;
    margin-top: 3px;
    font-size: var(--fs-11, 11px);
    color: var(--c-text-4, #9a9a9a);
    letter-spacing: 0.02em;
  }
  /* The clamp-zone warning (≤ 20 ms/frame) — amber, matching the other
     "this will surprise you" lines in Settings. */
  .hint-warn {
    color: var(--c-warning, #d97706);
    font-weight: 500;
  }
  .subhead {
    font-family: var(--font-display);
    font-size: var(--fs-14);
    font-weight: 600;
    margin: 10px 0 4px;
    color: var(--c-text);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  label.inline {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: var(--fs-13, 13px);
    color: var(--c-text);
    margin: 0;
  }
  /* Explanatory blurb under the ProRes profile picker — the tiers
     don't explain themselves and the alpha rule is the whole reason
     the format exists here. */
  .note {
    font-size: var(--fs-12, 12px);
    color: var(--c-text-2);
    line-height: 1.45;
    margin: 0;
  }
  .note code {
    font-family: var(--font-mono, monospace);
    font-size: 0.95em;
  }
</style>
