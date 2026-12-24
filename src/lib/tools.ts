/** Static catalog of the right-click tools shown on the Tools tab. Kept
 *  in-page (rather than fetched from Rust) because it's small, stable, and
 *  the enabled/config state already lives under `settings.tools`.
 *
 *  `text` is trusted house copy rendered via `{@html}` so it can carry
 *  `<code>` / `<strong>` — never put user-supplied strings in here. */

export type ToolId =
  | "modify"
  | "merge"
  | "compare"
  | "overlay"
  | "grayscale"
  | "invert"
  | "make_square";

export interface ToolMeta {
  id: ToolId;
  name: string;
  /** Which files it works on, shown beside the name. */
  worksOn: string;
  /** Overlay has a live preview instead. */
  media?: { src: string; kind: "video" | "image"; alt: string };
  text: string[];
}

export const TOOLS: ToolMeta[] = [
  {
    id: "modify",
    name: "Modify",
    worksOn: "Videos, GIFs and images",
    media: { src: "/examples/modify_low_modified.mp4", kind: "video", alt: "Modify example" },
    text: [
      "One window for changing a clip or an image: crop, trim to the frame, cut out a section, turn, flip, change speed, play backwards, greyscale, invert, pad to a square, or save a single frame as a still.",
      "Saves a copy as <code>name_modified</code> in the same format, or replaces the original if you ask it to. Pick several files to change them all at once.",
    ],
  },
  {
    id: "merge",
    name: "Merge",
    worksOn: "Two or more videos or GIFs",
    media: { src: "/examples/merge_low.mp4", kind: "video", alt: "Merge example" },
    text: [
      "Joins the selected clips end to end, in filename order (<code>shot2</code> before <code>shot10</code>). The first clip decides the size and frame rate. Clips without sound stay silent for their part.",
    ],
  },
  {
    id: "compare",
    name: "Compare",
    worksOn: "Two or more videos or images",
    media: { src: "/examples/compare_low.mp4", kind: "video", alt: "Compare example" },
    text: [
      "Puts two files side by side in one video or image. With three or more, you choose a grid layout first.",
    ],
  },
  {
    id: "overlay",
    name: "Overlay",
    worksOn: "Videos, GIFs and images",
    text: [
      "Burns the filename, frame number, your own text, framing guides or a watermark into a copy of each file. What you set here is what every Overlay click uses.",
    ],
  },
  {
    id: "grayscale",
    name: "Greyscale",
    worksOn: "Videos, GIFs and images",
    media: { src: "/examples/greyscale_low.mp4", kind: "video", alt: "Greyscale example" },
    text: [
      "A one-click greyscale copy, handy for judging movement without colour. Modify can do this too; this entry skips the window.",
    ],
  },
  {
    id: "invert",
    name: "Invert",
    worksOn: "Images",
    media: { src: "/examples/invert_low.mp4", kind: "video", alt: "Invert example" },
    text: [
      "A one-click colour-inverted copy, for turning a black-on-white mask into white-on-black. Transparency is left alone. Modify can do this too; this entry skips the window.",
    ],
  },
  {
    id: "make_square",
    name: "Make Square",
    worksOn: "Images",
    media: { src: "/examples/make_square_example.png", kind: "image", alt: "Make Square example" },
    text: [
      "Pads the short side until the image is square, which saves a trip to an editor for textures. Images that are already square are skipped. Modify can do this too; this entry skips the window.",
    ],
  },
];
