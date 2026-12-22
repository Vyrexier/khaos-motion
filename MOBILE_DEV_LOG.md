# Khaos Motion Mobile — Development Log

Branch: `feat/mobile-v3`  
Target device tested: Android arm64-v8a (`Vulkan · Mali-G57 MC2`) via ADB + built-in MCP (`port 47820`)

---

## 2026-12-22 — Session 8: Undo, Back, Missing Files, Pre-comp Sound, Updates

- **Undo / redo (`editor/undo.rs`)**: a step back was recorded as a new edit, so it bounced. Steps now run after the frame's own edits are kept, and say what they changed; typing in one field is one step.
- **System Back (`lib.rs` `back`, `ui::told`)**: one press closes the top thing and says so in a tab from the left edge; twice to leave the app or stop an export. MCP tool `back` presses it (adb may not on Xiaomi).
- **Screen stays on** while playing, exporting or driven over MCP. Window flags go through the Java main thread: `set_window_flags` deadlocks with the event loop.
- **Missing files (`Project::relink` / `find_missing`, shared with the PC)**: amber row, layer menu › Replace file, Properties › Find it; the other files beside the picked one are found too. A file that comes back is read again by itself.
- **Pre-comp sound (`km_engine/src/audio.rs`)**: heard in the preview and the export, with the pre-comp layer's timing, levels and mute.
- **Update check (`update.rs`)**: card on Home, row in Settings › About. The version is read from the release's NAME, the news from the bold bullets under "## Latest update".
- **Fix**: Open (hold a layer) also pressed Play under it; a tap beside the pills hit the button there.
- **Fix (`encode_android.rs`)**: exported sound was 43 ms late (the AAC encoder's own delay).

---

## 2026-12-22 — Session 7: One-Tap Hops

- **◀ ▶ beside play (`timeline.rs`, `editor/mod.rs` `hop`)**: the playhead to the previous / next layer edge, keyframe (every kind, effects and mask shapes too) or marker; the picked layers only, else every layer. Shared with the PC's J / K: `Comp::next_stop` in `km_core/src/project.rs`.
- **Work area In / Out** moved from the play row into the Playhead strip (Work start / Work end), in place of its Prev / Next marker. Under 385 pt the row's buttons are 30 pt wide, so it fits a 360 pt phone.
- **Fix (`Layer::shift_time`)**: moving a layer left its mask shape keyframes behind.
- Tested by taps in the desktop preview at 360 and 393 pt; tapped on the Redmi Note 13 5G in Session 8.

---

## 2026-12-21 — Session 6: User Feedback Round (RIFE Speed, Pads, Playhead Tools, Covers, Colours, Effect Pictures, Tune)

### Completed Changes
- **RIFE 3× faster (`km_engine/src/ai.rs`)**: our own multithreaded warp replaces ONNX Runtime's GridSample (it used one core per channel; 56% of the time), and a fast mode runs every block at half the size (scale constants ×2, last block's flow ×2), patched into the model bytes at load. PC CPU per 720p frame: 1.40 s → 0.75 s (same picture) → 0.46 s (fast). `set_rife_mode(fast, npu)`; `rife_benchmark()` times CPU and NNAPI.
- **Only the slow part (`flow.rs`, `ai.rs`, `render.rs`, `km_app/editor.rs`)**: `flow::slow_span` finds where time remap/speed is ≤ 0.95 (widened to whole seconds); optical-flow and RIFE copies cover just that span (`{stem}-{from}-{to}s.mp4`), and the renderer looks up the copy that covers the frame. Layers that aren't slowed say so instead of making a copy.
- **Release APK (`scripts/android.ps1 -Release`)**: 21 MB, signed with the debug key so it installs over earlier builds; the APKs shipped so far were debug builds (opt-level 1).
- **Covers from the project (`lib.rs`)**: no gallery photos; the cover is the frame at the pinned time (More › "Use this frame as the cover") or the middle of the work area.
- **Lighter palette (`ui.rs`, `style()`)**: phone greys lifted a step; the viewer stage is a lighter grey with a shadow and 1 px outline round the frame, so the preview stands apart from the panels.
- **Effect pictures (`lib.rs` `fx_thumbs`, `editor/effects.rs`)**: each effect rendered on a sample scene (sky, sun, card, "Fx") on the GPU, three a frame while the library is open, cached in `fxthumbs/v2`; outline/shadow/motion effects go on the text, the rest on an adjustment layer; sound effects show a speaker. Rows show the picture, name and a short description.
- **Pad (`editor/pad.rs`)**: replaces the panels while open. Move = touchpad (+ Z strip on 3D layers), Rotate = dial (2D) or trackball with a Z ring (3D: sideways turns Y, up/down turns X), Scale = drag up / pinch; Fine ×¼; "Key here". With the Pen tool the pad moves a cursor on the preview: Add point, Curve pulls the handles.
- **Playhead tools (`editor/mod.rs`, `timeline.rs`)**: Marker (selected layer or the comp; amber flags on the ruler), Playhead strip (cut start/end at the playhead, move start/end to it, previous/next marker), Lock (the playhead stays in the middle; dragging the timeline scrubs under it).
- **Tune for this phone (Settings)**: times the preview at Full/Half/Quarter on the sample + Glow (GPU work waited for), picks the sharpest that keeps up with the default fps, sets the RAM cache to an eighth of the phone's RAM, tests AI frames on CPU vs NPU and keeps the faster; the findings stay listed. "Sharper AI frames" toggle.
- **MCP**: a layer's `sound` says whether its sound effects have arrived ("with its sound effects" / "still being made").
- **Music files on the phone (`media.rs`, `media_android.rs`)**: sound-only files were probed with FFprobe (not on Android) and failed with "FFmpeg not found"; now Android's extractor reads their length.
- **RIFE threads**: `RifeWay { npu, threads }`; the tune also tries 4 and 2 CPU threads; our warp splits over the same count.

- **Round 2 of feedback**:
  - Tools in two rows (Settings › Editor › "Tools in two rows"): all 12 tools in view, no scrolling.
  - Playhead and Marker moved from the tool strip to the timeline bar, beside play; the Playhead strip opens above its button and now holds Lock too. Narrow phones (< 450 pt) show the short timecode so they fit.
  - Pad + Snap: the Pad's move goes through the viewer (`EditState::pad_raw` → `snap_spot`, shared with finger drags), so it sticks to the comp's edges and middle with the pink guides; turns stick at 15°, scale at 25%, Z at 0 (`pad::moved` keeps the unsnapped value while the finger is down).
  - Graph editor: the playhead has a knob; dragging it, its line or the seconds row scrubs (`GraphGrab::Head`); a tap on the seconds row jumps there.
  - 3D Custom view in the preview: Camera / Custom switch in the viewer bar when the comp has 3D layers; one finger orbits, two pinch/pan, double tap resets; 3D layers only (like the PC), floor grid, comp frame and the comp camera drawn (`Renderer::render_view`).

### Tested on the Redmi Note 13 5G (release APK, arm64)
- Tune: preview Full 110 ms / Half 26 ms / Quarter 10 ms a frame on the sample + drop shadow (1080×1920); export ≈ 9 fps; RAM 7.4 GB → cache 947 MB; AI frames at 720×1280: CPU every core 1.53 s, 4 threads 1.58 s, 2 threads 1.86 s, NNAPI 4.85 s → CPU every core (the old debug build took ~4.7 s).
- Real RIFE job (×2, 30 new frames) took ~220 s ≈ 7 s a frame: under sustained load the phone throttles (big cores 1.84 → 0.84–1.4 GHz, little 1.75 → 0.65–1.3 GHz), so long jobs run 2–3× slower than the cool-phone test.
- Sound effects: Echo processed in ~2 s and played with the effect (MCP status). Five effects are nearly neutral at defaults (Equalizer, Pitch Shift 0 st, Limiter, Compressor, Noise Reduction).
- Camera: the top visible camera renders; hiding it falls back to the next.
- The release APK must be built with `-Phone -Release` (without `-Phone` it's x86_64: INSTALL_FAILED_NO_MATCHING_ABIS).

---

## 2026-12-21 — Session 5: Sound Level Lines, Optical Flow and RIFE on the Phone

### Completed Changes
- **Sound level lines in layer bars (`editor/timeline.rs` `wave()`)**: layers with sound (video, separated audio) draw white level lines like the PC, one per point, as tall as the loudest peak the point covers (short hits survive zooming out), scaled to the file's loudest peak, following time remap. Sound layers get a taller bar. Uses the peaks the audio player already decoded (`audio_cache`).
- **Frame blending section (`editor/props.rs`)** for video layers: Off / Mix / Optical flow / AI, Frames × 2/4/8, live status.
- **Optical flow without FFmpeg (`km_engine/src/interp.rs`, `flow.rs`)**: block motion on a 3-level grey pyramid measured from the middle moment, neighbour seeds + propagation, per-pixel choice of the best-matching motion (sharp edges), covered/uncovered handling; Android builds the `factor`× copy with the phone's decoder and encoder (max 1920 px). Encoder frame-rate key capped at 60.
- **RIFE on the phone (`km_engine/src/ai.rs`)**: ONNX Runtime 1.31 for Android (`ort` `nnapi`), NNAPI fp16 then CPU; Android `build_rife` (max 1280 px); model download through Android's HTTP (`gallery::fetch` via JNI, registered with `ai::set_fetch`) behind a Download button.
- **Phone MCP**: `add_layer` with `type: "media"` and a `path` on the phone (for tests).

---

## 2026-12-20 — Session 4: Critical Deadlock Crash Fix (Color Picker & Settings) + Clean Liquid-Glass Playhead

### Completed Changes
- **Fixed 10s Freeze & Crash (`RwLock` Deadlock) in Color Picker & Settings (`crates/km_mobile/src/editor/props.rs`, `crates/km_mobile/src/screens/settings.rs`)**:
  - Root cause: calling `Response::has_focus()` *inside* `ctx.data_mut(|d| ...)` re-entered `egui::Context`'s write `RwLock`, causing a 10-second freeze followed by a panic whenever opening `free_color` (Background / Halftone / any custom color) or opening Settings (`custom_mb_box`).
  - Fix: hoisted `has_focus()` calls before `ctx.data_mut(...)` across all 3 sites, and added a headless `egui` render regression test (`free_color_renders_without_panicking`).
- **Liquid-Glass Playhead Polish (`crates/km_mobile/src/editor/timeline.rs`)**:
  - Removed the shadow mesh behind the water-drop bulge per user feedback.
  - Added crisp frosted-glass `< >` drag chevrons centered inside the bulge so it clearly communicates horizontal scrubbing.

---

## 2026-12-20 — Session 3: Liquid-Glass Playhead, Drag-and-Drop Effects, Text/Color Input Polish & Custom Cache

### Completed Changes
- **Mathematical Liquid-Glass Playhead (`crates/km_mobile/src/editor/timeline.rs`)**:
  - Replaced separate teardrop polygon + inner circle/bars + rectangular shadow with **one seamless `egui::Mesh` triangle strip** computed from a smooth Gaussian width profile (`top head -> thin stem -> smooth water-drop bulge -> thin tail to bottom`).
  - Added 5-column per-vertex Liquid Glass Fresnel rim + upper-left specular refraction highlight + feathered contour shadow mesh + spring drag-flow inertia.
- **Text Inputs & Double-Box Bug Fix (`crates/km_mobile/src/ui.rs`, `crates/km_mobile/src/editor/props.rs`)**:
  - Fixed `ui::field_text` vertical alignment using exact font `row_height` and cleared internal active/selection backgrounds so no second mismatched frame ever appears on focus.
  - Replaced `DragValue` inside Color Picker's `R`, `G`, `B` boxes with single-frame numeric `field_text` boxes that highlight only their outer border on focus (zero double-box overlap).
  - Updated `ui::drag_number` active visuals and height (`32pt`) for cleaner inline editing.
- **Drag-and-Drop Effects Directly onto Any Layer (`crates/km_mobile/src/editor/effects.rs`, `mod.rs`, `timeline.rs`, `viewer.rs`)**:
  - Removed the `"Apply to"` dropdown from the Effects panel.
  - Fixed Android touch-release drop failure: `st.dnd.target` is now cleared only while `touching == true`, preserving the highlighted drop target on the release frame (`!touching`).
  - Added `dnd_active` to `busy` in Timeline and Viewer so dragging an effect over layers never triggers layer selection, scrolling, or long-press menus.
  - Added immediate drag-out grip on the left of every effect row + reduced hold-to-lift delay (`0.32s -> 0.18s`, `14pt` thumb tolerance).
- **Custom RAM & Disk Cache Limits + Auto-Save Settings (`crates/km_mobile/src/screens/settings.rs`, `lib.rs`)**:
  - Added preset chips plus editable `Custom` MB input boxes for RAM cache (`64–8192 MB`) and Disk cache (`0–32768 MB`).
  - Settings now auto-save immediately to `mobile_settings.json` whenever any option changes (removed manual Save button).
  - Removed the in-app `.md` log UI (`log_md.rs`) and moved dev logging here (`MOBILE_DEV_LOG.md`).

---

## 2026-12-20 — Session 2: Audio & Beat Tools, Multi-Select, Clean Layer Menu, Covers & Smooth Scrubbing

### Completed Changes
- **UI & Icon Fixes (`ui.rs`, `viewer.rs`)**:
  - Compacted `Auto` preview resolution dropdown (`26pt` height) to fit cleanly inside the `36pt` viewer bar.
  - Redrew `Icon::Sliders` (Properties tab) with split track lines and cleanly spaced open rings so circles never overlap.
- **Smooth Playhead Scrubbing (`viewer.rs`, `timeline.rs`, `mod.rs`)**:
  - Added `EditState::scrubbing` with adaptive resolution (`0.45x`) and ~18 fps decode pacing during active scrub, snapping to exact full-res frame on release.
- **Multi-Select Layers (`timeline.rs`, `mod.rs`, `menu.rs`)**:
  - Added `Multi` toggle pill in Timeline transport bar, per-row selection checkboxes, and quick action bar (`Group · Pre-comp · Copy · Del · Done`).
- **Redesigned Long-Press Layer Menu (`menu.rs`)**:
  - Centered action card with safe margins, real blurred drop shadow, 5-button quick action bar (`Split`, `Copy`, `Hide`, `Lock`, `Delete`), and grouped scrollable commands (`Organize`, `Transform & FX`, `Audio & Beat`).
- **Desktop Audio & Beat Features (`misc.rs`, `timeline.rs`, `props.rs`)**:
  - Added `Separate audio`, `Analyze beats` (drops amber beat markers onto layer bars using `km_core::beat::beats`), and `Audio to keyframes` (creates `"Audio Amplitude"` Null with `Left / Right / Both` sliders displayed in Properties/Timeline/Graph).
- **Project Cover Thumbnails (`ui.rs`, `lib.rs`, `screens/mod.rs`, `screens/projects.rs`)**:
  - Added real project frame cover capture on editor close (`thumbs/<id>.png`) and background random gallery photo cover sampling on Home & Projects screens.

---

## 2026-12-20 — Session 1: Core Motion Features, Effect/Preview Fixes, Real Shadows & HEX/RGB Color Picker

### Completed Changes
- **Renderer & Effect Fixes (`km_engine/src/render.rs`, `fxgpu.rs`)**:
  - Fixed `LayerKind::Text` / `Vector` bounding boxes for `fxgpu::place_on_layer`.
  - Fixed hidden Adjustment Layer without effects rendering a white solid rectangle.
  - Added `xform` WGSL GPU pass (`Fx::Transform`) so `Shake` and `Wiggle` work on Adjustment Layers.
- **Real Soft Shadows & Lively Drag Physics (`ui.rs`, `mod.rs`, `timeline.rs`, `menu.rs`, `expr.rs`, `lib.rs`)**:
  - Replaced all offset dark rectangle shadows with GPU-blurred two-layer `egui::Shadow::as_shape` (`ui::shadow`).
  - Added spring velocity tilt/sway on dragged effect cards, lifted layers, and sliding timeline bars; kept ghost drop-slot instead of hiding lifted layers.
  - Fixed `ui::dropdown` tap-catcher so tapping `Auto` again closes the dropdown.
- **Direct Workcomp & Motion Tooling (`timeline.rs`, `viewer.rs`, `props.rs`, `expr.rs`, `graph.rs`, `effects.rs`, `templates.rs`)**:
  - Direct Layer bar horizontal sliding & In/Out edge trimming without pre-selection.
  - `+ Layer` tool (`Null`, `Adjustment`, `Particles`, `Camera 3D`, `Light 3D`, `3D Cube`, `Solid`), Group/Ungroup, Pre-compose + breadcrumb navigation.
  - Interactive Shape Masks + Mask Pen and purple Motion Path Bezier editing in Preview.
  - Touch-friendly Luau Expression Editor (`wiggle`, `loopOut`, etc.) + full-property Graph Editor.
  - HEX (`#RRGGBB` / `#RGB`) and RGB (`0–255`) inputs in Color Picker.
  - Expanded Animation Presets (4 → 12) and Templates (4 → 10).
