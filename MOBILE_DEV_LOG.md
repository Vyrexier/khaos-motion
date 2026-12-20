# Khaos Motion Mobile — Development Log

Branch: `feat/mobile-v3`  
Target device tested: Android arm64-v8a (`Vulkan · Mali-G57 MC2`) via ADB + built-in MCP (`port 47820`)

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
