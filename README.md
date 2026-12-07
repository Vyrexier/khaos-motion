# Khaos Motion

A free, open source motion graphics editor in the spirit of After Effects and Alight Motion: layers, a timeline, keyframes and a real value graph. Built in Rust, drawn on the GPU.

Status: **early, in active development**. Works today: GPU compositor (wgpu, Direct3D 12 on Windows), keyframes and a value graph, video and sound playback, MP4 export with audio through FFmpeg, groups, nulls and parenting, snapping and align, markers, beat detection and Convert audio to keyframes. Next: time remapping and effects.

## Support

Khaos Motion is free. If it helps you, you can support development here: **https://ezdn.app/kaicode**

## Run

Needs Rust (stable) and, on Windows, Visual Studio Build Tools with the C++ workload.

```
cargo run -p km_app --release
```

Open a project directly: `khaos-motion path\to\project.kmo`

Make a demo project to play with: `cargo run -p km_core --example make_demo -- demo.kmo`

Tests: `cargo test`

## FFmpeg

Video decode and export run FFmpeg as a child process. Put an FFmpeg build (the LGPL shared build from BtbN works) in `third_party/ffmpeg/bin`, next to the app in `ffmpeg/`, or point `KHAOS_FFMPEG` at its folder. Export uses NVENC when available, then Media Foundation, then OpenH264.

## License

Khaos Motion is free software: you can use, study, share and change it under the **GNU General Public License v3 or later** (`LICENSE`). If you distribute a changed version, it has to stay open under the same license.

The name and the K logo are not covered by the GPL; see `TRADEMARKS.md`.

Bundled parts keep their own licenses: FFmpeg (LGPL, `third_party/ffmpeg/LICENSE.txt`), the fonts (SIL Open Font License, `assets/fonts/`), and the Rust crates (MIT / Apache-2.0).

Plugins: we intend plugins that only talk to the app through the Luau plugin API to be free to choose their own license, including paid plugins. The exact exception text will be added to `LICENSE` with the plugin API.

## Layout

| Path | What |
|---|---|
| `crates/km_core` | Data model, keyframes and easing, `.kmo` files, settings, RAM budget. No UI |
| `crates/km_app` | The app: theme, Home, Editor (dock panels, viewer, timeline, value graph), Settings |
| `assets/` | Logo and fonts (Bricolage Grotesque, Geist Mono, Noto Sans Thai, SIL OFL; licenses beside them) |

## Where things are saved

- Settings: `%APPDATA%\KhaosMotion\settings.toml`
- Autosaves: `%LOCALAPPDATA%\KhaosMotion\Autosave\`
- Projects: `.kmo` files wherever you save them (a zip holding `project.json`)
