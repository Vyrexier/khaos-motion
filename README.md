# Khaos Motion

A free, open source motion graphics editor in the spirit of After Effects and Alight Motion: layers, a timeline, keyframes and a real value graph. Built in Rust, drawn on the GPU.

Status: **early, in active development**. Works today: GPU compositor (wgpu, Direct3D 12 on Windows), keyframes and a value graph, video and sound playback, MP4 export with audio through FFmpeg, groups, nulls and parenting, snapping and align, markers, beat detection and Convert audio to keyframes. Next: time remapping and effects.

## Support

Khaos Motion is free. If it helps you, you can support development here: **https://ezdn.app/kaicode**

## Install (Windows)

Download `khaos-motion-setup.exe` from [Releases](https://github.com/Vyrexier/khaos-motion/releases) and run it. It installs for your user only (no administrator rights), with a desktop icon and a Start menu entry if you want them.

The shortcuts open the launcher: it checks for a new version first. If there is one, it shows what changed and asks **Update** or **Keep version**; otherwise Khaos Motion opens right away. Settings › About › Check for updates does the same. Uninstall from Windows' Apps & features; your projects and settings stay.

## Making a release

1. Set the version in `Cargo.toml` (`[workspace.package] version`)
2. Run `scripts\package.ps1`: it writes `dist\khaos-motion-<version>-windows-x64.zip` (app + FFmpeg + licenses) and `dist\khaos-motion-setup.exe`
3. On GitHub, draft a new Release with the tag `v<version>`, write the change log in its text (Markdown: `## headings` and `- items`), attach both files and publish

The setup reads the latest Release: the tag is the version, the text is the change log it shows, and the `…-windows-x64.zip` is what it installs.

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

Additional terms under section 7 of the GPL (`ADDITIONAL-TERMS.md`):

- **Credit:** any version you share must keep "Based on Khaos Motion by KHAOS CLIP — https://github.com/Vyrexier/khaos-motion" in its source and on its About screen
- **Name and logo:** not covered by the license; a changed version uses its own name and icon (`TRADEMARKS.md`)
- **Your work is yours:** videos and projects made with Khaos Motion can be used for anything, commercial work included, with no credit needed

Bundled parts keep their own licenses: FFmpeg (LGPL, `third_party/ffmpeg/LICENSE.txt`), the fonts (SIL Open Font License, `assets/fonts/`), and the Rust crates (MIT / Apache-2.0).

Plugins: we intend plugins that only talk to the app through the Luau plugin API to be free to choose their own license, including paid plugins. The exact exception text will be added to `LICENSE` with the plugin API.

## Layout

| Path | What |
|---|---|
| `crates/km_core` | Data model, keyframes and easing, `.kmo` files, settings, RAM budget. No UI |
| `crates/km_engine` | Shared engine (desktop + mobile): GPU compositor and effects, video, sound, fonts, 3D models |
| `crates/km_mobile` | Android app (touch UI on the same engine); `cargo run -p km_mobile` shows it in a phone-sized window |
| `scripts/android.ps1` | Builds the Android APK (`-Phone` for arm64, `-Run` installs and starts it) |
| `crates/km_app` | The app: theme, Home, Editor (dock panels, viewer, timeline, value graph), Settings |
| `crates/km_setup` | Khaos Motion Setup: installer, launcher that checks for updates, updater, uninstaller |
| `scripts/package.ps1` | Builds the release zip and the setup |
| `assets/` | Logo and fonts (Bricolage Grotesque, Geist Mono, Noto Sans Thai, SIL OFL; licenses beside them) |

## Where things are saved

- Settings: `%APPDATA%\KhaosMotion\settings.toml`
- Autosaves: `%LOCALAPPDATA%\KhaosMotion\Autosave\`
- Projects: `.kmo` files wherever you save them (a zip holding `project.json`)
