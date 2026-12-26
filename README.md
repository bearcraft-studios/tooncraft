<p align="center">
  <img src="assets/app-icon/tooncraft-512.png" alt="ToonCraft's app icon: a narwhal" width="128">
</p>

<h1 align="center">ToonCraft</h1>

<p align="center">
  <b>An open-source 2D animation app for Android tablets, Windows, Linux and macOS, with its own Rust engine and GPU renderer: a Kotlin/Jetpack Compose UI on Android, the same interface in egui on the desktop.</b><br>
  Frame-by-frame drawing with onion skin, keyframes and motion paths, symbols, bones, a camera, effects, sound and movie export, written from scratch.
</p>

<p align="center">
  <a href="https://github.com/bearcraft-studios/tooncraft/releases"><img src="https://raw.githubusercontent.com/Kunzisoft/Github-badge/main/get-it-on-github.png" alt="Get it on GitHub" height="60"></a>
  <a href="https://apps.obtainium.imranr.dev/redirect?r=obtainium://add/https://github.com/bearcraft-studios/tooncraft"><img src="https://raw.githubusercontent.com/ImranR98/Obtainium/main/assets/graphics/badge_obtainium.png" alt="Get it on Obtainium" height="60"></a>
  <a href="https://discord.gg/AbYsjXU8rj"><img src="docs/images/discord-badge.svg" alt="Join us on Discord" height="60"></a>
</p>

<p align="center">
  <a href="https://discord.gg/AbYsjXU8rj"><img alt="Discord: join the community" src="https://img.shields.io/badge/Discord-join%20the%20community-5865F2?style=flat&logo=discord&logoColor=white"></a>
  <img alt="Rust engine" src="https://img.shields.io/badge/engine-Rust-lightblue?style=flat&logo=rust&logoColor=white">
  <img alt="GPU renderer: wgpu" src="https://img.shields.io/badge/renderer-wgpu-lightblue?style=flat">
  <img alt="Kotlin and Jetpack Compose" src="https://img.shields.io/badge/UI-Kotlin%20%C2%B7%20Jetpack%20Compose-blue?style=flat">
  <img alt="Minimum: Android 9 (API 28)" src="https://img.shields.io/badge/min-Android%209%20%28API%2028%29-blue?style=flat">
  <img alt="Target: Android 16 (API 36)" src="https://img.shields.io/badge/target-Android%2016%20%28API%2036%29-blue?style=flat">
  <img alt="License: MIT OR Apache-2.0" src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue?style=flat">
  <img alt="Desktop: Windows, Linux and macOS" src="https://img.shields.io/badge/desktop-Windows%20%C2%B7%20Linux%20%C2%B7%20macOS-blue?style=flat">
  <img alt="Status: beta" src="https://img.shields.io/badge/status-beta-lightblue?style=flat">
</p>

<p align="center">
  <sub>From <a href="https://github.com/bearcraft-studios/tooncraft/releases">Releases</a>: Android tablets and phones take the <code>arm64.apk</code> (the <code>legacy-armeabi-v7a.apk</code> is only for older 32-bit devices), or Obtainium, for updates; Windows the <code>windows-x64</code> <code>.msi</code> installer or portable <code>.zip</code> (the <code>windows-arm64</code> ones are only for ARM laptops, such as Snapdragon ones: any other PC says the app can't run); Linux the <code>.AppImage</code>, the <code>.deb</code> or the <code>.tar.gz</code> (<code>aarch64</code> for ARM boards and laptops); Macs the <code>macos-universal.dmg</code> (<a href="#installing">how</a>).</sub>
</p>

<p align="center">
  <a href="#drawing">Drawing</a> ·
  <a href="#the-timeline">Timeline</a> ·
  <a href="#symbols-and-bones">Symbols &amp; bones</a> ·
  <a href="#effects-and-transform">Effects &amp; transform</a> ·
  <a href="#export">Export</a> ·
  <a href="#planned-features">Planned features</a> ·
  <a href="#building-instructions">Building</a>
</p>

<br>

<p align="center">
  <img src="docs/images/demo.webp" alt="Hop animated in ToonCraft from a new project, at a person's pace: the project named Hop at 12 frames a second; a pencil tried in the brush library, then the Tapered Round brush picked and its size set; a dark green picked on the colour square; hills sketched in pieces, one drawn astray and undone; a sun outlined and filled, the grass and the sky filled; a row added and the background held for eight frames; the onion skin turned on and a blob drawn a frame at a time with Add Drawing between, the frames before and after shown faintly, one smile drawn too low, undone and drawn again; the eight frames filled orange one after another; the frames flipped through and the timeline scrubbed; then the loop played with the timeline folded" width="100%">
  <br>
  <sub><b>Hop</b>, animated from a new project on a Lenovo Legion Tab: the brush library, the colour picker, a background held for eight frames, a blob drawn a frame at a time over the onion skin, a colour pass with the fill, then played back. About 1:18; the <a href="docs/images/demo.mp4">full video</a> (MP4, 1:57) shows every menu at close to real speed. Every stroke is a pen stroke with pressure, eased in and out, and every tap shows as a dot, played by the <a href="tools/showcase">demo script</a>.</sub>
</p>

<br>

<p align="center">
  <img src="docs/images/canvas.jpg" alt="Frame 3 of Hop on the canvas: an orange blob with a dark outline rising over green hills under a pale blue sky and an orange sun; the tools down the left, the size and opacity sliders along the top, the colour, layers and properties buttons and undo and redo down the right, and the bar with the frame, onion skin, loop and playback buttons under the page" width="100%">
  <br>
  <sub>The canvas: the tools down the left, size and opacity along the top, the timeline folded to the bar under the page.</sub>
</p>

<br>

ToonCraft is for making cartoons: sketch a walk cycle frame by frame, slide a character across the
screen with keyframes, bend an arm with bones, drop in a soundtrack and export the result as a movie
or a GIF. It's made for tablets with a pen, and works with a finger, on phones (the interface
scales to fit) and on the desktop with a mouse or a pen tablet. The tablet and desktop apps are the
same app over the same engine, so a project moves between them as it is.

It's free and open source, with no account, no ads and nothing sent anywhere: your projects stay on
your device.

<br>

## Drawing

<table>
<tr>
<td width="50%"><img src="docs/images/brushes.jpg" alt="The brush library over Hop: the sets Sketch, Ink, Paint (chosen), Vectors, Pixels, Airbrushes, Watercolors, Fills and Legacy, each with its icon, and the Paint set's brushes with a preview stroke each, Tapered Round chosen"><br><sub>The brush library: 48 brushes of our own in 8 sets, and a Legacy set, each previewed with a stroke.</sub></td>
<td width="50%"><img src="docs/images/editor.jpg" alt="The Brush Editor on Tapered Round's Size tab: Jitter, Pressure Control at 82%, Tilt, Speed and Barrel Roll Control, the tilt switches and the size limits, with the tabs Stroke, Shape, Grain, Scatter, Size, Opacity, Rotation, Dual Brush, Wet Mix, Color Dynamics and General down the left, and two pressure strokes on the drawing pad"><br><sub>The brush editor: stroke and smoothing, shape, grain, scatter, size, opacity and rotation with pressure, tilt, speed and barrel roll, dual brush, wet mix and colour dynamics, tried out on the drawing pad.</sub></td>
</tr>
</table>

- Pixel layers, vector layers and editable paths and shapes, text layers (right-to-left scripts and
  colour emoji too), groups, blend modes, masks and locked transparency.
- Fill with gap closing, smudge and liquify, select (freehand, rectangle, ellipse, soft edges),
  transform, bend with perspective, warp and mesh (laid over a drawing by itself, pushed with a
  brush), and use drawing guides, a ruler and symmetry.

<br>

## Brush files

Brushes come in from a file manager (open with ToonCraft, or share to it), from the brush
library's **+ › Import** or from the Library's **+ › Import from Files**, each file as a new brush
collection.

| File Type | Parsing Method | Plugin Engine Support |
|---|---|---|
| `.tsbrush`, `.tsbrushes` (ToonCraft's own) | read as they are, every setting kept; edited in the brush editor | not needed |
| `.brush`, `.brushset` | shape and grain pictures, size, spacing, jitter, rotation, stamp count, pressure, tilt and speed controls, grain, colour jitter, blend modes, wet mix and the dual brush made into ToonCraft brushes, some only roughly | not yet |
| `.abr` (Photoshop, versions 6, 7 and 10) | sampled tips and patterns as shapes and grains; spacing, flips, the dual brush, scatter, size, flow and opacity dynamics, texture, colour dynamics and smoothing as the import maps them | not yet |
| `.gbr`, `.gih`, `.vbr` (GIMP) | the picture as the shape (a pipe's first brush, a generated brush drawn as it falls off), the spacing exactly | not yet |
| `.kpp`, `.bundle` (Krita) | the tip, spacing, size, angle, scatter, opacity and flow with their pressure controls, the texture and the masking brush made into ToonCraft brushes | not yet |
| `.sut`, `.sutg` (Clip Studio Paint) | tips and textures from the pictures' thumbnails (nothing in the file decrypted), spacing, angle, size, opacity, flow, pressure and the texture | not yet |

<sub>A brush made from another app's file keeps its look as closely as ToonCraft's engine allows. Plugins can add brush engines of their own (<a href="docs/plugins.md">docs/plugins.md</a>); none for these files yet. Plugins are off until you turn them on in Settings › Plugins.</sub>

<br>

## Layers and colour

<table>
<tr>
<td width="50%"><img src="docs/images/layers.jpg" alt="The Drawing Layers and Properties panels over Hop: the drawing's layer with its thumbnail, then the layer's Effects, Blending (opacity and blend mode) and Transform (position, rotation and scale) cards"><br><sub>Each drawing's layers, and the Properties panel: effects, blending and the transform, for a layer or a whole row.</sub></td>
<td width="50%"><img src="docs/images/colour.jpg" alt="The colour popover on its Wheel tab: a hue ring round a triangle, the current and previous colours, the recent colours and the Basic palette, with the Classic, Wheel, Values, Pick and Palettes tabs"><br><sub>Colour: classic, wheel, values, the pipette and palettes you import and share; gradient fills on paths.</sub></td>
</tr>
</table>

<br>

## The timeline

<p align="center">
  <img src="docs/images/timeline.jpg" alt="The timeline open under Hop at frame 4: the blob's row with its eight drawings, each with its picture, the background's drawing held across them, and the Background row; on the canvas the onion skin shows the frames before in red and after in green; the bar with the frame buttons, onion skin, loop and playback, and Add Drawing, Duplicate and Extend" width="100%">
  <br>
  <sub>The timeline: a row of drawings for the blob, the background held under it, and the onion skin showing the frames before (red) and after (green).</sub>
</p>

- Draw frame by frame on a timeline of rows. Drag a drawing's ends to hold it for more frames or
  fewer, and see the drawings before and after the current one with onion skin.
- Animate with keyframes: position, scale, rotation, opacity and more, each eased by a curve of its
  own, along motion paths you can shape, with layers turning along their path if you like.
- Move a camera through the scene, key it like a layer, and give layers parallax.
- Play it back as you work, looped, at the frame rate you choose.
- Add sound rows: import sounds or record your own, split them and set their volume; they play in
  step with the frames and go into your movies.
- Put videos, pictures and picture sequences into the timeline to trace over or animate, and
  import layered `.psd` files as projects.

<br>

## Symbols and bones

<table>
<tr>
<td width="50%"><img src="docs/images/library.jpg" alt="The Library sheet: a Characters folder and the Blob clip, made from the blob's row with Create Symbol, under the Animation Clips, Videos and Audio Clips tabs"><br><sub>Symbols: rows made into clips you place as often as you like, each playing on its own timeline, with markers to pick which part plays; kept in the Library, in folders.</sub></td>
<td width="50%"><img src="docs/images/bones.jpg" alt="Bones on the blob's row: two bones laid inside the blob with the bone tool, and the Bones effect's Bone card with its name, strength and constraints (rotation limits, independent rotation, IK target, ignored by IK, IK stretching)"><br><sub>Bones: lay them, bind layers to them, pose them frame by frame and let IK chains reach for their targets; pixel and vector drawings bend with them.</sub></td>
</tr>
</table>

<br>

## Effects and transform

<table>
<tr>
<td width="50%"><img src="docs/images/effects.jpg" alt="A Drop Shadow on the blob's row: the shadow on the canvas, and its card with blur radius, colour, offset and global space, under the row's list of effects"><br><sub>Effects on rows, layers and groups, all of them keyable: Gaussian blur, drop shadow, stroke, adjustments, sharpness, pixelate, halftone, chroma key, turbulent displace, perspective, warp and mesh, and modifiers that add noise, spin or parallax.</sub></td>
<td width="50%"><img src="docs/images/transform.jpg" alt="The transform tool on the blob, turned: its box with corner and side handles and the rotation handle, and the snapping, scaling, filter and flip buttons along the top"><br><sub>Transform: move, turn, scale and flip, with snapping, perspective, warp and mesh. Selection: freehand, rectangle and ellipse, added or taken away, with soft edges.</sub></td>
</tr>
</table>

<br>

## Export

<p align="center">
  <img src="docs/images/export.jpg" alt="The Export page for Hop: Video (MP4 or MOV), GIF, Image, Image Sequence, PSD and Project down the left; the name, range, resolution, FPS and codec settings; and a preview of frame 3 with its frame slider" width="100%">
  <br>
  <sub>Export: MP4 and MOV movies (MOV can keep transparency), animated GIFs, PNG, JPEG, TIFF, BMP and TGA pictures and sequences, layered PSDs (one frame, a sequence, or a frame animation), and the project file to back up your work or carry it to another device.</sub>
</p>

<br>

## Planned features

ToonCraft is in beta, on Android tablets and phones and on the desktop (Windows, Linux and macOS):
things move fast, and some corners are still rough. Tell us what you find (see
[Help and feedback](#help-and-feedback)).

| Area | Status |
|---|---|
| Drawing: brushes with shape and grain, pressure and tilt, smoothing, wet paint and dual brushes; the brush library (48 brushes in 8 sets, and a Legacy set) and the brush editor; brush files from other apps | ✅ |
| Layers: pixel, vector, path and text layers, groups, blend modes, masks, locked transparency, merges | ✅ |
| Tools: fill with gap closing, eraser, smudge, liquify, selection (freehand, rectangle, ellipse, soft edges), transform with perspective, warp and mesh, drawing guides, a ruler and symmetry | ✅ |
| Colour: classic, wheel, values, the pipette and palettes you import and share; gradient fills on paths | ✅ |
| The timeline: frame-by-frame drawings, retiming, onion skin, playback and loops, scenes, row markers | ✅ |
| Keyframes with easing curves, motion paths, the camera and parallax | ✅ |
| Symbols (clips) and the Library, with folders and imports | ✅ |
| Bones: rigs, binding, posing and IK chains, bending pixel and vector drawings | ✅ |
| Effects on layers and groups, keyable: blur, drop shadow, stroke, adjustments, noise, halftone, pixelate, chroma key and more | ✅ |
| Sound rows (imported or recorded), videos, pictures and picture sequences in the timeline; layered PSDs imported as projects | ✅ |
| Export: MP4 and MOV (MOV keeping transparency), GIF, PNG, JPEG, TIFF, BMP and TGA pictures and sequences, PSD (a frame, a sequence, a frame animation), the project file | ✅ |
| Projects: folders, sorting and search, imports, autosave every 30 seconds and backup reminders | ✅ |
| Settings: dark and light themes, a left-handed layout, the interface size, keyboard shortcuts, the pressure curve, the pen's side button | ✅ |
| Plugins: `.tooncraft-plugin` files you import in Settings › Plugins, each off until you turn it on; commands, menu rows, panels, settings, filters, brushes, keys and the interface's colours. Some come with the app (an accent colour, keyboard shortcuts, colour tools, stamp brushes, smart bones that drive meshes, paths, layers and mouth shapes as they turn, and more). How to write one: [docs/plugins.md](docs/plugins.md) | ✅ |
| Brush engines in plugins: other apps' brush files drawn by a plugin as that app draws them | 🚧 |
| Desktop: Windows, Linux and macOS, the same interface with a mouse, a pen tablet and keyboard shortcuts; an installer, an AppImage, a .deb and a .dmg | 🚧 beta |

<sub>✅ works today · 🚧 in progress · ⬜ not started · 🚫 not planned</sub>

<br>

## Installing

Get the latest version from the **[Releases page](https://github.com/bearcraft-studios/tooncraft/releases/latest)**.
No GitHub account is needed: pick the file for your device under Assets.

| Your device | The file to pick | Notes |
|---|---|---|
| Android tablet or phone | `tooncraft-<version>-android-arm64.apk` | Almost every device from the last several years. Android 9 or newer. |
| Older 32-bit Android device | `tooncraft-<version>-android-legacy-armeabi-v7a.apk` | Only if the arm64 one won't install. |
| Windows PC | `tooncraft-<version>-windows-x64.msi` | The installer. Or `…-windows-x64-portable.zip` to run without installing. |
| Windows on an ARM laptop | `tooncraft-<version>-windows-arm64.msi` | Or `…-windows-arm64-portable.zip`. Only for ARM laptops: any other PC says the app can't run. |
| Linux PC | `tooncraft-<version>-linux-x86_64.AppImage` | Runs on any distro. Or the `.deb` for Debian-based distros, or the `.tar.gz`. |
| Linux on ARM | `tooncraft-<version>-linux-aarch64.AppImage` | ARM boards and laptops. Also as `.deb` and `.tar.gz`. |
| Mac | `tooncraft-<version>-macos-universal.dmg` | Apple silicon and Intel Macs, macOS 11 or newer. Test builds from Actions give the same signed `.dmg`. |

`SHA256SUMS.txt` lists every file's checksum, if you'd like to check your download.

* **Android:** open the APK and allow installing from your browser or file manager when Android
  asks. Later versions install over the earlier one and keep your projects.
  [Obtainium](https://github.com/ImranR98/Obtainium) (the badge above) keeps it up to date from the
  releases.
* **Windows:** the app isn't code-signed yet, so Windows may warn about an unknown publisher the
  first time: choose *More info*, then *Run anyway*.
* **Linux:** make the AppImage runnable (`chmod +x tooncraft-*.AppImage`), then run it; it adds
  itself to your app menu. The `.deb` installs with `sudo apt install ./tooncraft-*.deb`. The app
  needs Vulkan, and `ffmpeg` installed to make and import movies and to read most sound formats
  (WAV and AIFF work without it).
* **Mac:** open the `.dmg` and drag ToonCraft into Applications. If macOS says it can't check the
  app, open it once from *System Settings › Privacy & Security › Open Anyway*. Movies and
  sounds are made and read by macOS itself; `ffmpeg` (`brew install ffmpeg`) is only needed for kinds
  macOS doesn't read.

<br>

## Help and feedback

- **Chat with us and other animators** on [Discord](https://discord.gg/AbYsjXU8rj): questions,
  ideas, and what you've made.
- **Found a bug?** [Open an issue](https://github.com/bearcraft-studios/tooncraft/issues/new). Say
  what you did, what you expected and what happened instead, and which device you use; a
  screenshot helps.
- **After a crash or a freeze,** open the app's **Help › Share Log** (on the projects screen, or in
  the editor's menu) and attach the file it gives you, `tooncraft-log.txt`, to your report. It shows
  what led up to the problem, and the names of your folders and files are left out of it.

<br>

## Building Instructions
*One Gradle command builds the Android app: it compiles the Rust engine with [cargo-ndk](https://github.com/bbqsrc/cargo-ndk) and generates the Kotlin bindings.*

* Clone this repository
* enter `android` and run `./gradlew :app:assembleDebug -Ptooncraft.abis=arm64-v8a`, or open that folder in Android Studio and press Run.
* the desktop app: `cargo run --release -p tooncraft-desktop` from the repository's root; its packages as the release workflow builds them, from `packaging/`.

Build time dependencies:

<details>
  <summary>required tools</summary>

  ```
      rustup (Rust 1.95 or newer), with the aarch64-linux-android target for Android
      cargo install cargo-ndk --version "^4" --locked
      Android SDK (API 37) and NDK 29.0.14206865
      JDK 17
      on Linux, ALSA's headers (libasound2-dev)
  ```
</details>

`cargo test --workspace` runs the engine's, the renderer's and the app's tests on the desktop.

| Path | What |
|---|---|
| `crates/engine` | the animation and drawing model: projects, layers, brushes, keyframes, bones, effects, file formats (no GPU) |
| `crates/gpu` | the renderer (wgpu) |
| `crates/core` | the app itself, shared by both interfaces: state, tools, gestures, undo, the timeline, the Library, exports, plugins; with the Android app's UniFFI bindings |
| `android` | the Android app (Kotlin and Jetpack Compose, over the core through UniFFI) |
| `desktop` | the desktop app (egui) for Windows, Linux and macOS |
| `packaging` | the Windows installer and the Linux and Mac packages, as the release workflow builds them |
| `plugins`, `sdk` | the plugins that come with the app, and the SDK to write your own |
| `tools/showcase` | the scripts that made the demo above |

More in [docs/architecture.md](docs/architecture.md).

<br>

## License

[MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE), at your option. What you make with ToonCraft is
yours.

- **Third-party material:** the Inter font and the libraries the apps are built with are listed in
  [NOTICE](NOTICE).
- **Every asset** (icons, brush shapes and grains, palettes, fonts), with its author, source and
  licence, is in [ATTRIBUTION.md](ATTRIBUTION.md).
- **Icons** drawn using vector outlines ([`tools/icons/draw_icons.py`](tools/icons/draw_icons.py),
  to the [style guide](docs/icons/STYLE_GUIDE.md)).
- **The app icon**, the narwhal, was drawn for ToonCraft by **drones14s**
  ([Instagram](https://www.instagram.com/drones14s/), [TikTok](https://www.tiktok.com/@drones.14s)).
- **The demo animation**, *Hop*, is our own, made in the app.

<br>

## Misc info for myself

Try to use [semantic commit](https://kapeli.com/cheat_sheets/Semantic_Commits.docset/Contents/Resources/Documents/index)
messages. Use `feat:` / `fix:` / `chore:` / `docs:` / etc.
