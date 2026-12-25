# Writing a plugin

A plugin adds to ToonCraft: commands, rows in its menus, panels, settings, filters, brushes, a brush
engine, keys, the interface's colours, and anything the app can do to a project. It is one
`.craft-plugin` file, the plugin format every Craft app reads (a `.tooncraft-plugin` or
`.procraft-plugin` file is the same format): someone imports it on Settings › Plugins, and it has a
card there with its settings, a switch to turn it on, and Remove. With none on, the app is as it
always was.

A plugin is WebAssembly: one file runs on every platform the app runs on. You build it on your own
computer, in Rust with the SDK in [`sdk/tooncraft-plugin`](../sdk/tooncraft-plugin) (or in any
language that builds a WebAssembly module: see [Other languages](#other-languages)), and share the
file itself. Making one needs no change to the app.

The plugins that come with the app are files of the same kind, built from [`plugins/`](../plugins)
and kept and run exactly as imported ones are: see [The plugins that come with the app](#the-plugins-that-come-with-the-app).

## Contents

1. [The promise: updates don't break plugins](#the-promise-updates-dont-break-plugins)
2. [The file](#the-file)
3. [How a plugin runs](#how-a-plugin-runs)
4. [The API](#the-api)
5. [Commands](#commands)
6. [Doors](#doors): menus, panels, settings, filters, brushes, brush engines, keys, the look
7. [Trust: full access, Restricted mode, safe mode](#trust-full-access-restricted-mode-safe-mode)
8. [Building it](#building-it)
9. [Speed](#speed)
10. [Other languages](#other-languages)
11. [The plugins that come with the app](#the-plugins-that-come-with-the-app)
12. [Add only](#add-only)

## The promise: updates don't break plugins

A plugin built today keeps working on every later ToonCraft:

1. **The interface has a version, and every version stays.** A module imports its functions from
   `craft@1` (`tooncraft@1` and `procraft@1` are its other names, linked to the same functions).
   When an incompatible change is ever needed, it goes into `craft@2`; the app goes on giving
   `craft@1` too, for good.
2. **Nothing is taken away or changes meaning.** Host functions, API methods, their arguments, event
   names, message fields and command names are only ever added. A reply may gain fields; it never
   loses one.
3. **Renames keep the old name.** A command or method that gets a better name answers to both.
4. **New needs are declared.** The manifest says the apps a plugin runs in and the oldest version of
   each (`apps`), and the interface it is built against (`api`). An older app doesn't import it, and
   says it needs a newer ToonCraft; an app it doesn't name says it is made for another app.
5. **It's tested.** The app's tests hold every method the interface describes
   ([`tooncraft-plugin.wit`](tooncraft-plugin.wit)) and every command name it promised
   ([`plugin-commands-1.txt`](plugin-commands-1.txt)) to answering.

Write your plugin to pass over fields it doesn't know (the SDK does), so an app that says more than
you expect never trips it.

## The file

A `.craft-plugin` file is a zip holding:

- `manifest.json`, which says what it is;
- `plugin.wasm`, its code: a WebAssembly module built against `craft@1`;
- optionally `assets/…`, files it reads at run time, and `README.md`, `LICENSE`, `CHANGELOG.md`.

```json
{
  "id": "jane.grid-tools",
  "name": "Grid Tools",
  "version": "1.2.0",
  "apps": { "tooncraft": "0.0.1" },
  "api": 1,
  "author": "Jane Doe",
  "authorUrl": "https://example.com",
  "repo": "jane/tooncraft-grid-tools",
  "description": "Adds a grid filter, and a panel to set its spacing."
}
```

| Field | | Means |
|---|---|---|
| `id` | required | Lowercase letters, digits and `-`, in two or more dotted parts (`author.plugin`), at most 100 characters. It never changes. It can't start with `tooncraft.`. |
| `name` | required | What the Plugins page calls it, at most 60 characters. |
| `version` | required | `MAJOR.MINOR.PATCH`. A newer one replaces an older one on import, keeping what it kept. |
| `apps` | optional | The Craft apps it runs in, each with the oldest version it runs on (`{ "tooncraft": "0.0.1" }`). A file naming none runs where its module's names say: with the neutral names (`craft@1`) in any app, with an app's own older names in that app alone. |
| `minAppVersion` | optional | For a file naming no `apps`: the oldest version of its app it runs on. |
| `api` | required | The interface it is built against: `1` imports from `craft@1`. |
| `author` | required | Who made it, at most 60 characters. |
| `description` | required | One sentence, at most 200 characters. |
| `descriptions` | optional | Apps' own descriptions, by app id (`{ "tooncraft": "…" }`), each shown in its app over `description`: one file for every app, in each app's words. A control's `label` likewise comes with `labels`. |
| `authorUrl`, `fundingUrl` | optional | Web pages of theirs (http or https). |
| `repo` | optional | `owner/name` of its GitHub repository. |
| `settings` | optional | Its settings as `ui.settings` takes them: what its card shows before it first runs. |
| `network` | optional | The domains its `http.request` may reach once the person lets it use the network: host names in lower case, or `*.` and one for it and every name under it (`["api.example.com", "*.example.org"]`), at most 32. Without it, any. Its card shows them on its Network switch (see [The network](#the-network)). |
| `actions` | optional | Rows on its card (`{ "key", "label" }`, at most 32): tapping one sends it the command `<id>:<key>`. |
| `brush_engines` | optional | The brush engines behind its `brush_engine` door (see [Brush engines](#brush-engines)). |
| `controls` | optional | Its card's controls; ToonCraft shows those of type `folder` (`{ "key", "type": "folder", "label" }`): a folder outside the app someone picks for it (see [Folders](#folders)), and of type `feature` or `switch` (`{ "key", "type", "label", "on"? }`): a switch, off unless `on`, kept for it and told as its settings are (`settings.get`, `setting` messages). Other kinds are another app's and are passed over. |

A field the app doesn't know is passed over. Text is checked to show plainly: no control or
invisible characters, nothing that reorders the words around it.

**What import checks.** The file is at most 32 MiB, holds at most 256 entries, each at most 16 MiB
and 64 MiB unpacked in all; every path is plain (letters, digits, `.`, `_`, `-`, folders by `/`,
nothing starting with a dot, never out of the plugin), no two differ only by case, no entry is a
link or a folder posing as a file, none shrinks by more than 100 times from 64 KiB up (a zip bomb),
and each entry's own header names what the zip's list says. The module is checked against the
interface without running it: it may import only the interface's functions, with their exact
types, under one of its names, and export what it must under that name's prefix. A file made for
another app is refused as such. The file format and these checks are the Craft apps' shared plugin
host's, the same in each app. The app writes the list of a kept plugin's files and
their SHA-256 beside them; a kept plugin whose files changed on the disk is passed over.

**Where it is kept.** `<plugin folder>/<id>/<version>/`, with `data/` (the plugin's own files) and
`storage.json` (its settings and what it stores) beside the version: an update keeps them, Remove
deletes them. A file the app keeps here that can't be read just now is never written over, and a
damaged one is put aside (`<name>.damaged`) before a new one takes its place.

## How a plugin runs

### One thread, one message at a time

Each plugin that is on runs on a thread of its own, with a queue of messages. Everything that
reaches it is a message: a command it registered being run, an event, a touch on its panel, a filter
applied, a brush file for its engine, a timer, an answer from the network. It handles one message at
a time, so its code needs no locks, and no plugin ever holds up the interface, the pen or another
plugin.

What one message changes in the project is **one step undo takes back**. A stroke being drawn is
never cut short: a message's first change waits for the pen to lift (the wait doesn't count against
its time).

### The module

Exports (the SDK's `export!` writes them):

| Export | |
|---|---|
| `memory` | Its memory. |
| `craft_alloc(len: i32) -> i32` | Where the app may write `len` bytes (a message). |
| `craft_start() -> i32` | Called once as it's turned on: it registers its commands, menu items, settings and filters, and subscribes to events. 0 means started. |
| `craft_message(at: i32, len: i32) -> i32` | One message, JSON text at `at`. Returns 0. |
| `craft_stop()` | Optional: called before it's turned off. |

(A module importing `tooncraft@1` exports the same with the prefix `tooncraft_`.)

Imports, all from the module `craft@1`:

| Import | |
|---|---|
| `call(method: i32, method_len: i32, args: i32, args_len: i32) -> i32` | Runs an API method with JSON arguments. Returns the length of the JSON reply, or `-(length + 1)` for an error reply. |
| `reply(to: i32) -> i32` | Copies the last reply to `to`. 1 if it did. |
| `read_pixels(layer: i64, x: i32, y: i32, w: i32, h: i32, to: i32) -> i32` | A rectangle of a pixel layer, premultiplied RGBA8, rows from the top. 1 if it did. |
| `write_pixels(layer: i64, x: i32, y: i32, w: i32, h: i32, from: i32) -> i32` | Writes a rectangle of a pixel layer. A locked layer or row refuses. 1 if it did. |
| `read_mask(x: i32, y: i32, w: i32, h: i32, to: i32) -> i32` | A rectangle of the selection, a byte a pixel (0 out, 255 in; 255 everywhere with nothing selected). |
| `write_mask(x: i32, y: i32, w: i32, h: i32, from: i32) -> i32` | Not offered: a selection is made of shapes here; set one with `selection.set_rect`. Answers 0. |
| `log(level: i32, at: i32, len: i32)` | A line in the app's log (0 info, 1 warning, 2 error). |

Most of the API goes through `call` as JSON: the binary interface stays seven functions that never
change, methods can gain optional arguments and reply fields freely, and any language with a JSON
library can write plugins. Pixels, the only large data, have doors of their own. A module importing
anything else is refused.

### Messages

```json
{ "type": "command", "command": "jane.grid-tools:add-grid", "args": { "row": 4, "drawing": 9, "layer": 11, "frame": 3 } }
{ "type": "event", "event": "frame.change", "frame": 12 }
{ "type": "panel", "panel": "spacing", "row": 0, "key": "size", "value": 24 }
{ "type": "panel_closed", "panel": "spacing" }
{ "type": "setting", "key": "spacing", "value": 32 }
{ "type": "filter", "filter": "grid", "layers": [11, 12], "values": { "spacing": 16 }, "frame": false }
{ "type": "brush_file", "engine": "pens", "name": "Inks.pens", "path": "imported/Inks.pens" }
{ "type": "timer", "timer": 3 }
{ "type": "http", "request": 7, "status": 200, "headers": {}, "body": "<base64>" }
{ "type": "picked", "request": 2, "files": [{ "name": "photo.png", "path": "picked/photo.png" }] }
{ "type": "folder_picked", "request": 5, "folder": "f1", "label": "Sync" }
{ "type": "network", "allowed": true }
{ "type": "before", "command": "edit.undo", "args": {} }
{ "type": "after", "command": "edit.undo", "args": {} }
{ "type": "instead", "command": "edit.undo", "args": {}, "call": 1 }
{ "type": "draw", "panel": "curve", "width": 200, "height": 100 }
{ "type": "pointer", "panel": "curve", "pointer": "down", "x": 12.5, "y": 40, "pressure": 0.6 }
{ "type": "web", "panel": "notes", "data": { "saved": true } }
{ "type": "job_progress", "job": 1, "name": "count", "done": 0.5 }
{ "type": "job", "job": 1, "name": "count", "result": 42 }
```

An `http` message also says the address its answer came from (`url`), after any redirect.

A menu item's command is told the row, drawing, layer and frame selected as it was tapped.

### Limits

Full trust doesn't mean no limits: they catch mistakes, not attacks.

| | |
|---|---|
| A message, and starting | 4,000,000,000 of the interpreter's steps, in slices of 100,000,000, and at most 20 seconds |
| Stopping | 20,000,000 steps, at most 1 second |
| Memory | 512 MiB; a table 100,000 entries; calls 1,024 deep |
| A method's name, its arguments, a reply | 128 bytes, 64 MiB, 64 MiB |
| One pixel read or write | 4096 × 4096 pixels |
| Messages waiting | 1,024: past it the oldest event goes (commands and answers never do); some events keep only their latest (`layer.change`, `colour.change`, `frame.change`) |
| What it stores | 1 MiB in all; a file through the API 32 MiB |

A plugin that runs over its steps or time, asks for more memory, traps, or answers its start with
anything but 0 is switched off, and its card says why ("Switched off: it took too long.", "…it asked
for too much memory.", "…it crashed.", "…it gave an answer that makes no sense."). It stays off until
it is turned on again.

## The API

Every method is on every platform; one a platform can't carry out answers `unsupported`. A method
the app doesn't know answers `unknown_method`, so a plugin can tell what a newer app offers. Errors
are `{"error": "<code>", "message": "<words>"}`, the codes `unknown_method`, `bad_arguments`,
`no_document`, `not_found`, `refused` (the app can't do that now: a locked layer, a path out of the
plugin's folder, keys the app uses), `unsupported`, `too_big`.

The interface is described once in [`tooncraft-plugin.wit`](tooncraft-plugin.wit); the SDK wraps
every method.

### The project

| Method | |
|---|---|
| `app.info` | `{ "app": "tooncraft", "version", "api": [1], "platform" }` |
| `document.info` | `{ "open", "width", "height", "fps", "frame", "frames", "scene", "scenes", "revision" }`; `open` is false with no project. |
| `rows.list` | The open scene's rows, top first: `{ "id", "name", "kind", "visible", "locked", "opacity", "alpha_lock", "onion_skin", "depth", "current", "drawings" }`; `kind` is `animation`, `group`, `camera`, `sound`, `video` or `transform`. |
| `rows.add { name? }` | A new animation row above the selected one, selected: `{ "id" }`. |
| `rows.select { id }`, `rows.delete { id }` | |
| `rows.set { id, name?, visible?, locked?, opacity?, onion_skin?, alpha_lock? }` | |
| `drawings.list { row? }` | A row's drawings (the selected row's if none): `{ "id", "start", "length", "layers" }`. |
| `drawings.add` | A blank drawing on the selected row at the current frame: `{ "id" }`. |
| `layers.list { row?, frame? }` | The layers of a row's drawing at a frame (the selected row and the current frame if none), top first: `{ "id", "name", "kind", "visible", "locked", "opacity", "alpha_lock", "depth", "current", "row", "drawing", "width", "height" }`; `kind` is `pixel`, `vector`, `group`, `symbol`, `path`, `text` or `other`. |
| `layers.add { name? }` | A new pixel layer above the selected one in the current drawing (on an empty frame, in a new drawing made there): `{ "id" }`. |
| `layers.select { id }` | Its row selected and the frame moved onto its drawing. |
| `layers.delete { id }`, `layers.duplicate { id }` | The current drawing's layers. |
| `layers.set { id, name?, visible?, locked?, opacity?, alpha_lock? }` | Any layer of the open scene. |
| `read_pixels` / `write_pixels` | The pixel doors, in the layer's own pixels (the canvas's, for a layer that hasn't been moved). Only pixel layers. |
| `selection.get` | `{ "active", "bounds": [x, y, w, h] or null }` |
| `selection.set_rect { x, y, w, h, ellipse? }`, `selection.clear`, `selection.invert` | In canvas pixels. |
| `brush.get` | `{ "size", "strength", "tool" }`: size in canvas pixels, strength 0–1. |
| `brush.set { size?, strength? }` | |
| `colour.get` / `colour.set { rgb }` | The colour, `0xRRGGBB`. |
| `tool.get` / `tool.set { tool }` | `pointer`, `selection`, `brush`, `eraser`, `smudge`, `fill`, `pipette`, `text`, `path` (and `bone`, `mesh` where they can be picked). |
| `view.get` / `view.set { turn? }` | How far the canvas is turned on the screen, in radians; turned to it. |
| `effects.list { layer, frame? }` | The effects of a drawing layer or a row (`layer`: either's id), first to last: `{ "id", "name", "kind", "visible", "settings", "keys", "start" }`, and with `frame` (from 1, as `document.info` counts) `values`: the number each keyed channel holds there; `kind` is `gaussian_blur`, `drop_shadow`, `pixelate`, `chroma_key`, `adjustments`, `sharpness`, `halftone`, `turbulent_displace`, `noise`, `stroke`, `spin`, `parallax`, `orient`, `bones`, `warp`, `mesh`, `perspective` or `other`; `settings` and `keys` are as the project file keeps them (a mesh's points `cp` as `[x, y]` pairs, its triangles `i` three point numbers each; each key channel a name, then `{ "f": frames, "v": values, "e": curves, "t": kind }`); `start` is the frame its keys count from. |
| `effects.set { layer, effect, settings?, keys?, visible?, name? }` | `settings` over the ones it has (a key set to null taken out), `keys` in place of all its keys (a mesh point's channels `cx,i` and `cy,i`): `{ "done" }`. |
| `effects.key { layer, effect, channel, frame, value? }` | A number keyed on `channel` at `frame` (as its keys count frames), or the key there taken out with no `value`. |
| `bones.list { layer, frame? }` | The bones on a drawing layer or a row, posed at `frame` (the current one if none) after their keys, limits and IK: `{ "effect", "frame", "start", "bones", "selected" }` (`selected`: the index of the bone selected on the rig in the editor, null when none is), each bone `{ "index", "name", "parent", "rest", "rotation", "turn", "world", "length", "head", "tail" }`: `rest` and `rotation` in radians from the parent's, `turn` how far it is turned from rest (within half a turn either way), `world` on the canvas. |
| `layers.keys { layer, frame? }` | A row's or drawing layer's own keys (`layer`: either's id) as the project file keeps them: `{ "keys", "start", "length", "kind", "plain" }`, and with `frame` (from 1) `values`. `start` is the frame they count from (a drawing layer's drawing's first; a row's 1), `length` its drawing's (null for a row), `kind` the layer's kind or `row`. `plain` and `values` hold its position `x` and `y`, rotation `rot` (radians), scale `sX` and `sY`, opacity `op`, and for a symbol layer `ti` (the frame of its clip it shows): the values its keys override, and the ones they give at that frame. |
| `layers.set_keys { layer, keys }` | Its own keys replaced by `keys` (as `layers.keys` gives them): `{ "done" }`. |
| `layers.key { layer, channel, frame, value? }` | Its own `channel` keyed at `frame` (as its keys count frames), or the key there taken out with no `value`: a number for `x`, `y`, `rot`, `sX`, `sY`, `op`; a whole number for `ti`; `[x, y]` for `pos` (the position as one point); for a path layer's point `cp,s,p` (point `p` of subpath `s`) `[x, y]` or `[x, y, ix, iy, ox, oy]`, its handles from it. Colours aren't keyed here. |
| `vector.points { layer, frame? }` | A vector or path layer's points in the layer's own space: `{ "kind", "start", "subpaths" }`, each subpath `{ "shape", "closed", "points" }` in order across its shapes, each point `[x, y, ix, iy, ox, oy]` (its handles from it, 0 for none). With `frame` (from 1), a path layer's points where its keys put them there. A vector layer's points have no keys: a path layer's do. |
| `vector.set { layer, subpaths }` | The plain places of its points, as `vector.points` lists them (`subpaths`: each subpath's `points`), the same number of subpaths and points as it has: `{ "done" }`. |
| `document.data { key }`, `document.set_data { key, value? }`, `document.data_keys` | What the plugin keeps in the project itself (any JSON value, 1 MiB in all): saved in its file, so it travels with it, and changed as part of the message's undo step. No `value` takes the key out. An id kept as `{ "$id": id }` (an object holding only that) names the same row, drawing, layer or effect once the project is reopened and its things have new ids (null once it names none). |
| `document.join_step` | What the message changes joins the last undo step, so undo takes both back at once: for a change that follows from the person's (told by an event). `{ "joins": false }`, and a step of its own, when the last thing done was an undo. |

### Events

`events.subscribe { events: [...] }` and `events.unsubscribe`. Only subscribed events are sent, and
none cost anything while no plugin listens.

| Event | Fields |
|---|---|
| `stroke.end` | |
| `layer.add` | |
| `layer.change` | `revision`: rows, layers or their settings (keys and effects among them) changed (also by undo); a stroke's or a drag's changes told once, as it ends; the view's moves and playback's steps never |
| `document.open` | `width`, `height` |
| `document.save` | `document` (the project's own id, as `gallery.list` gives it), `name` |
| `document.close` | `document`: the project was left (saved) for the projects screen |
| `colour.change` | `rgb` |
| `tool.change` | `tool` |
| `frame.change` | `frame` |
| `export.done` | `kind` (`video`, `image`, `images` for a folder of them, `audio`, `document`), `name` (the project's), `file_name` and `extension` (the file's), `mime`, and `file`: a copy of the file in its own folder (`exports/…`) for it to take, gone when it next starts (none for a folder of pictures) |
| `gallery.open` | the projects screen opened; once every plugin told is done with it (five minutes at most), the screen shows what they brought in |
| `stroke.start` | `tool`: a stroke started |
| `layer.select` | `id`: the drawing layer painting goes to changed; at most one waiting at a time |
| `layer.delete` | `id`: a row or drawing layer was deleted, by undo too (told as the layers next change) |
| `selection.change` | `empty`: the selection was set or cleared; at most one waiting at a time |
| `brush.change` | `name`, `tool`: another brush was chosen; at most one waiting at a time |
| `view.change` | `zoom`, `rotation` (degrees), `x`, `y` (where the canvas's top left corner shows, screen pixels): the view was zoomed, turned, flipped or moved; at most one waiting at a time |

A plugin's own changes send no events, so plugins can't set each other off in a loop.

### Files, storage, timers, the network

| Method | |
|---|---|
| `storage.get { key }`, `storage.set { key, value }`, `storage.delete { key }`, `storage.keys` | Any JSON value, kept with the plugin (1 MiB in all). `busy` while what it stored can't be read (another program has the file open): try again later rather than start afresh. So does `brushes.import` with `once`. |
| `files.read { path }`, `files.write { path, data }`, `files.list { path? }`, `files.delete { path }` | Its own `data/` folder; `data` is base64. A path out of it is refused. |
| `assets.read { path }` | A file from its package's `assets/`. |
| `files.pick { accept? }` | A file the person picks, copied into `data/picked/` and told as a `picked` message (`files` empty if none was picked). `accept` lists MIME types (`image/png`); none, or one the platform doesn't know: any file. |
| `timers.after { ms }`, `timers.every { ms }`, `timers.cancel { timer }` | A `timer` message after `ms` (at least 10). |
| `files.pick_folder` | `{ "request" }` at once; the system's folder picker shows (a document tree on Android, a folder dialog on the desktop), and the folder picked is granted to it and told as a `folder_picked` message with its handle (`f1`, `f2`, …; the same folder keeps its handle), or `"folder": null` if none was picked. See [Folders](#folders). |
| `http.request { method?, url, headers?, body? }` | `{ "request" }` at once; the answer comes as an `http` message (`body` base64). Made only once the person let the plugin use the network, and only to the domains its manifest names (see [The network](#the-network)), else `not_allowed`. Android makes the request; the desktop answers status 0 and why. |
| `files.list { folder }`, `files.read { folder, path }`, `files.write { folder, path, data }`, `files.rename { folder, path, to }`, `files.folders` | A folder granted to it (see [Folders](#folders)): `path` one file's name there, at most 256 MiB a file. Nothing there is ever deleted. |
| `files.copy { from, to }` | A file copied whole between its own folder and its granted ones (each `{ path }` or `{ folder, path }`), never through its memory. |
| `files.note { folder }`, `files.set_note { folder, note }` | What it keeps of a granted folder (any JSON), let go of when another folder is picked there. |

### Projects

The projects screen's projects, each by the project's own id (its file keeps it through renames and
moves). The time these take isn't counted against the message.

| Method | |
|---|---|
| `gallery.list { document? }` | Every project, those in folders too, in the screen's order: `document`, `name`, `file_name` and `extension` (as Share names its file), `revision` (another only when what it holds changes: opened and left as it was, it keeps it), `open`, `stack` (its folder), `modified`. |
| `document.export { document?, format?, to? }` | A project (none: the one open) written as Share hands it out (`document`, the `.tsproj` file) into its own folder or a granted one (`to`), else in base64; with its `revision` as it was read. `busy` while it is being saved: try again before long. |
| `gallery.import { path, folder? \| data, file, replace? \| beside?, name? \| suffix? }` | A project file brought in new at the top, beside another (in its folder) or in another's place (`busy` while that one is open), named as it came, `name`d or with `(suffix)` after its name; a second copy of a project the library has gets an id of its own. Anything but a project file is `unsupported`. |

`app.info` says `documents: "projects"` and the endings of the files `gallery.import` takes
(`document_extensions`).

### Folders

A folder control on its card (its manifest's `controls`) lets the person pick a folder outside the
app for it, such as one a sync app keeps the same on their other devices: Android's folder picker
(the app keeps its permission to that folder), the system's on the desktop. The folder is the
plugin's alone, kept with it (`folders.json` beside its versions: an update keeps it, Remove takes it
away), named by the control's key in `files.* { folder }`; the plugin is told `{ "type": "setting",
"key", "value": true }` as it is picked and `false` once it is taken back with Forget on its card, and
`settings.get` answers whether one is picked under the control's key. What it noted of the folder
(`files.note`) is let go of whenever another is picked or it is taken back. A folder that can't be
reached any more answers `unreachable`.

A plugin may also ask for a folder itself, when it needs one (`files.pick_folder`): the person picks
it with the system's folder picker, and it is granted to the plugin under a handle (`f1`, `f2`, …)
that `files.* { folder }` take as they take a control's key. Each shows as a row on its card, "Folder
access" with the folder's name: tapped, the person picks again and the handle reaches the folder
picked; cleared, the folder is taken back, with what the plugin noted of it.

### The network

The network is the one thing a person lets each plugin have. A plugin's first `http.request` isn't
made: the app says "… asks to use the internet. To let it, turn on Network on its card in Plugins.",
and from then on its card shows a Network switch (from the start if its manifest names domains).
Turned on, the plugin is told `{ "type": "network", "allowed": true }` and its requests are made;
turned off, `false`, and they are refused again. What the person chose is kept with the plugin.

A manifest may name the domains its requests reach, `"network": ["api.example.com",
"*.example.org"]` (host names in lower case, `*.` for one and every name under it, at most 32); its
switch shows them ("Network: api.example.com"). Without it, any. Redirects are followed by the app,
each address held to the same domains, so a request never ends up anywhere else.

## Commands

Everything the keyboard's shortcuts do is a **command** with a stable name. A plugin runs any of
them (`commands.run { name, args? }`), lists them (`commands.list`), binds keys to them
(`keys.bind`), and adds its own (`commands.register { name, label, group? }`, run as
`<plugin id>:<name>`: running it sends the plugin a `command` message).

An app command the core does runs at once, inside the plugin's message (one undo step with the rest
of it): `{ "done": true }` if it did something. One only the interface can do (opening Export,
Settings, the Library, a panel, fullscreen) is queued for the app's next turn, which does it as its
own key does: `{ "queued": true }`.

- `edit.undo`, `edit.redo`, `edit.copy`, `edit.paste`, `edit.duplicate`, `edit.delete`,
  `edit.select-all-layers`
- `row.add`, `row.copy`, `row.visibility`, `row.lock`
- `drawing.add`, `drawing.duplicate`, `drawing.extend`, `drawing.previous`, `drawing.next`
- `frame.previous`, `frame.next`, `frame.first`, `frame.last`, `frame.go { frame }`,
  `playback.play-pause`
- `layer.add`, `layer.visibility`, `layer.lock`
- `tool.pointer`, `tool.selection`, `tool.brush`, `tool.eraser`, `tool.smudge`, `tool.fill`,
  `tool.pipette`, `tool.text`, `tool.path`
- `brush.smaller`, `brush.larger`, `brush.weaker`, `brush.stronger`
- `app.export`, `app.settings`, `app.library`, `app.fullscreen`
- `guides.toggle`, `guides.ruler`, `guides.edit`
- `panel.colour-picker`, `panel.timeline`, `panel.layers`, `panel.properties`, `panel.close-menu`
- `view.zoom-in`, `view.zoom-out`, `view.fit`, `view.rotate-clockwise`, `view.rotate-anticlockwise`,
  `view.flip-horizontal`, `view.flip-vertical`, `view.zoom { by }`, `view.turn { degrees }`
- `transform.left`, `transform.right`, `transform.up`, `transform.down` (and `-far` of each),
  `transform.nudge { dx, dy }`
- `interface.larger`, `interface.smaller`, `interface.automatic`

## Doors

A door is a place where any plugin puts something the app then shows or uses the same way for every
plugin. Each is registered at run time, usually in `start`, and goes when the plugin goes.

### Menu items

`ui.menu_item { id, label, command, place }` puts a row that runs one of its commands (by its own
name) or any app command. `place`:

| Place | Where |
|---|---|
| `card` | On its card on the Plugins page. |
| `menu` | In the editor's menu, a group of its own under the app's rows. |
| `row`, `drawing`, `layer` | In a timeline row's menu, the drawing menu and the Layers panel's layer menu, a group of its own after the app's rows (the layer menu's layer selected first). |

`ui.remove_menu_item { id }` takes one away.

### Panels

`ui.show_panel { id, title, rows }` shows a panel at the right, drawn as the app's own cards are; one
shows at a time (another plugin's closes, and it is told `panel_closed`). Rows, each with an optional
`key`:

```json
[
  { "type": "slider", "key": "size", "label": "Size", "least": 1, "most": 50, "step": 1, "value": 8, "unit": " px" },
  { "type": "switch", "key": "dots", "label": "Dots", "on": true },
  { "type": "choice", "key": "shape", "label": "Shape", "options": ["Square", "Round"], "chosen": 0 },
  { "type": "colours", "key": "tint", "label": "Tint", "colours": [15026509, 4130810], "chosen": 1 },
  { "type": "text", "text": "Works on the selected layer." },
  { "type": "button", "key": "apply", "label": "Apply" }
]
```

At most 24 rows; a choice has at most 64 options, a row of colours 12; a text row's words (400
characters) may be several lines. A touch comes back as a
`panel` message with the row's place, key and value: a slider's (stepped), a switch's 1 or 0, a
choice's or a colour's place, a button's 1. `ui.close_panel` closes it.

`ui.notice { text }` shows a short notice over the canvas, as the app's own.

### Drawn panels

For what rows can't show (a graph, a curve to drag, a preview), a plugin draws its panel itself:
`ui.draw_panel { id, title?, size: [width, height] }` (points, 40 to 2000 each way) shows it where a
panel of rows shows, under its title and Done, in place of any panel the plugin showed. The app asks
for its picture with a `draw` message (as it shows, when the size it is laid out at changes, and
after `ui.redraw { panel }`), and the plugin answers on that message with `ui.draw { panel, ops }`, a
display list the app paints in order with its own painter:

```json
[
  { "op": "rect", "rect": [0, 0, 200, 100], "fill": "#202020" },
  { "op": "round_rect", "rect": [10, 10, 80, 30], "radius": 6, "stroke": "#ffffff80", "width": 1 },
  { "op": "line", "from": [0, 50], "to": [200, 50], "stroke": "#ff3b30", "width": 2 },
  { "op": "path", "points": [[0, 0], [10, 20], [30, 5]], "closed": true, "fill": "#34c75940" },
  { "op": "text", "at": [10, 90], "text": "Hello", "size": 13, "fill": "#ffffff", "align": "start" },
  { "op": "image", "asset": "knob.png", "rect": [150, 10, 40, 40] },
  { "op": "clip", "rect": [0, 0, 100, 100] },
  { "op": "unclip" }
]
```

Colours are `#rrggbb` or `#rrggbbaa`; an image is one of its `assets/`. An op the app doesn't know is
passed over; one that doesn't hold up refuses the whole list, and the last good picture stays. One
`draw` is out at a time, so a plugin slow to draw never holds up the app. Touches on it come back as
`pointer` messages (`down`, `move`, `up`, `cancel`) in its points, with a pen's `pressure`; moves
waiting are folded into the latest.

### Web panels

For what rows and a drawn picture can't do, a plugin shows a page of its own:
`ui.web_panel { id, title?, html, size: [width, height] }` (`html` a page in its `assets/`) shows it
in the platform's web view where a panel of rows shows. Its page reaches nothing else:

- **Served from its assets only**, at an origin of its own (`https://<plugin id>.plugin.invalid/`);
  a path its assets don't hold answers "not found".
- **A content policy that lets nothing else in**: its own origin for everything, inline scripts and
  styles allowed; no frames, objects or forms. The internet only once the person turned on its
  Network switch, and then only the domains its manifest names, over https.
- **Only its own pages**: a link or redirect anywhere else goes nowhere.
- **Messages both ways, in JSON.** `craft.post(data)` in the page reaches the plugin as a `web`
  message; `ui.web_post { panel, data }` reaches the page as a `message` event on `window` (posts
  before the page has loaded wait for it, at most 64).

Android shows it in a WebView. The desktop has no web view yet: there the panel shows its title,
Done and a line saying it needs one.

### Settings

`ui.settings { rows }` puts its settings on its card: `switch` (`value` as it starts), `slider`
(`least`, `most`, `step`, `value`, `unit`) and `colour` (`value`, `0xRRGGBB`) rows, each with a
`key` and a `label`, at most 32. The app keeps their values (in `storage.json`, across starts and
updates) and tells each change as a `setting` message; `settings.get` gives them all.

Its settings show on its card whether it runs or not: as it last gave them, or, before it first
runs, as its manifest's optional `settings` field gives them (the same rows as `ui.settings`). A
value set while it is off is kept for it, and read as it starts.

### Values of the app's own features

Some of the app's features have a value of their own, used the same way whoever sets it. A plugin
may **hold** such a value while it runs: the feature uses the held value as it would its usual
one, and the usual comes back when the plugin lets go or stops (turned off, removed, crashed). When
two plugins hold the same value, the first by id counts. Keys are only ever added.

| Method | |
|---|---|
| `app.values` | Every value a plugin may hold: `[{ "key", "words", "kind", "least"?, "most"?, "usual", "held", "value"? }]`; `kind` is `switch` or `whole`. |
| `app.hold { key, value }` | Holds `key` at `value` (`true` or `false` for a switch, a whole number in its range). |
| `app.release { key }` | Lets go of it. |

| Key | Kind | The app's usual |
|---|---|---|
| `gesture.keep_turn` | switch | off: a two-finger gesture turns the canvas |
| `gesture.keep_fit` | switch | off: a quick pinch in fits the canvas to the screen |
| `notices.undo_hidden` | switch | off: undo and redo show their notice |
| `gesture.square_within` | whole, 0–78 | 6: a canvas turned within 0.06 radians of square goes square as a gesture ends (hundredths of a radian) |

### The app's own methods, generated

Every method the app's own screens call on the project open and on the plugins is a method too:
`app.canvas.<method>` and `app.plugins.<method>`, its arguments by name (`{ "index": 0, "name":
"Sky" }`) and its answer as JSON. They are read from the app's source as it is built, so a method
the app gains is there at once; unlike every other method here, **they may change with the app**
(renamed, given other arguments, or gone in a later version). Use them for what no method above
does, and check `app.api` first.

| Method | |
|---|---|
| `app.api` | `{ "tier": "may change with the app", "methods": [{ "name", "args": [{ "name", "type" }], "answer", "doc" }], "left_out": [{ "name", "why" }] }` |
| `app.canvas.<method> { … }` | On the project open (`no_document` without one), one step of its history with the rest of the message's, like any change a plugin makes. |
| `app.plugins.<method> { … }` | On the plugins: what they show and count. |

In them are methods whose arguments and answer JSON carries as they are: true or false, numbers,
text, and lists and optional values of them. Left out, each with why: the platform's (windows,
memory, the pen, the microphone), what the interface takes to show and its own timing, the app's
own saving and files, any method naming a place on disk (plugins reach files only through their
own folders), and the person's own choices (undo and redo, the plugins' list, other plugins'
settings and panels, Restricted mode, safe mode). An argument missing or of another type answers
`bad_arguments`, as does an error the method gives.

### Filters

`filters.register { id, label, rows? }` adds a filter to the editor's menu (with "…" after it).
Picked, it shows a panel of its settings (`rows`, as settings' rows), where it goes (the selected
layer, or every visible pixel layer of the current frame) and Apply. Applied, the plugin is sent a
`filter` message with the ids of the layers and the settings' values; what it writes with
`write_pixels` while it handles that message is one undo step. `filters.unregister { id }` takes one
away.

### Brushes it comes with

`brushes.import { name, data }` takes a brush file of a kind the app reads (its ending, in `name`,
saying the kind: the app's own brush and collection files, and the common brush files of other
painting apps) into the brush library as a collection, through the app's own import. A plugin can
ship its brush files in `assets/` and import them on its first start: with `once`, a key of its
storage, they come in only while that key isn't there, and the key is kept in the same call (`{
imported }` says whether they did), so a plugin turned off just then never brings them twice.

### Brush engines

A brush engine reads brush files of a kind the app doesn't draw as their own app does, and draws the
brushes it makes of them its own way. Its manifest lists them, at most four:

```json
  "actions": [{ "key": "studio", "label": "Pen studio" }],
  "brush_engines": [{ "key": "pens", "label": "Pen brushes", "accepts": ["pens"], "studio": "studio" }]
```

and it opens the `brush_engine` door as it starts (`doors.open { door: "brush_engine" }`; `doors.close`,
`doors.list`). The app then asks a copy of its code of its own, on its own paths, through the exports
the Craft apps' plugin host gives (`<prefix>_brush_in`, `_out`, `_import`, `_load`, `_begin`, `_add`,
`_end`, optional `_under`; their records, looks and dabs are the same in every Craft app):

- **Import.** A brush file whose ending an engine on accepts goes to it as the app imports it (on a
  copy with an import's limits: two trillion steps, ten minutes, 2 GiB). Each brush it makes joins the
  brush of its name the app read of the file, or comes in on a new brush: the brush keeps the
  engine's key and its data's digest in its file, its data beside the library (`engine-data/`).
  With the plugin off or gone it draws as the app read it. What the answer says besides the brushes
  (field 2, text, at most four of them, 800 characters each: a picture a brush names that the file
  doesn't hold) is told to the person where they imported the file.
- **Assets.** That copy reads its own package's files (`assets.read`), and no other method answers it.
- **Look.** How a brush looks is asked once for each brush's data and kept (on the disk with the
  plugin, until it is imported again): its tips (one picked per stamp; masks, or pictures painting
  as far as they are opaque), how its stamps build up (over each other, towards their opacity, the
  strongest kept, or gradually), its blend mode (the shared host's named numbers), whether it erases,
  a texture each stamp reads where it lands or one fixed to the canvas over the whole stroke at its
  own strength (as a grain; turned by whole quarters), a second stroke combined with the first (as a
  dual brush), the opacity range its slider gives, and whether its stamps move paint (laid as a
  smudge's). Not laid yet: an airbrush's dabs while the pen holds still, the colours under a dab it
  asks about, a texture moved per dab and the lightness word.
- **Strokes.** Each stroke's samples (as the brush's smoothing settles them) go to it, and the dabs it
  answers are laid by the app's own stamp engine: the sliders, the colour, the tools, undo and every
  layer work as with any brush. A stroke's start tells, last (field 13, f32), how many of the screen's points
  (Android's dp) a pixel of the layer spans, so an engine counts the hand's speed on the screen; it
  isn't there for a brush's preview. A dab's threshold words make its tip hard, as a brush with
  anti-aliasing off draws: with a threshold over 0 (at most 1), each pixel its tip covers by more
  than 1 less the threshold paints fully, each it covers by no more than the next word's share
  (0 to 1) less than that not at all, and those between as they are (a threshold of a half and a
  share of 0: whole pixels, the ones covered more than half). A dab with flag 131072 (not with 16)
  is laid behind the layer as it was before the stroke began: it lays as any dab does, over what
  the stroke has laid so far, but its colour at each pixel is that earlier picture laid over its
  own (premultiplied: the earlier paint, plus its colour times how clear that paint was), so where
  the stroke had laid nothing yet it ends as if it went under the earlier paint, showing only as
  far as that was clear, and where it lands on the stroke's own paint, that earlier picture comes
  back over it as far as the dab covers. A start, a batch of samples or an end may take 40 million steps, a
  quarter of a second; a copy that runs over, traps or answers nonsense turns its plugin off. The
  brush's preview in the library is a stroke the engine draws.
- **Studio.** `studio` names one of its actions: `brush.data` hands it the current brush's data (in
  base64, while its own engine made the brush) and `brush.set_data { data }` keeps new data, its look
  asked again. The app's interfaces run that action in place of the brush editor
  (`Session::brush_studio_action`). While the studio's panel shows, picking another brush of the
  engine's runs the action again, on that brush, and picking one that isn't its own closes the panel.

The older way stays: `brushes.engine { id, label, accepts }` makes the plugin a brush engine for brush files ending in
`accepts` (one to eight endings, letters and digits). While it is on, a brush file the person imports
with one of those endings goes to the plugin instead of the app's own reading: it is copied into the
plugin's folder (`imported/<name>`) and the plugin is sent a `brush_file` message. The engine reads
it and brings its brushes in through `brushes.import`, in a kind of file the app reads. The desktop's
brush picker offers those endings too.

### Keys

`keys.bind { key, ctrl?, shift?, alt?, command }` binds keys to a command (its own name, another
plugin's whole name, or an app command), but only keys the app's own shortcuts leave free: keys they
use are refused (`refused`, naming the shortcut). `key` is a letter or digit, `,` `.` `[` `]` `-`
`=`, `delete`, `space`, `escape` or an arrow. `keys.unbind` and `keys.list`. A press the app's
keymap has no shortcut for goes to the plugins' bindings; one bound to an app command runs it as its
own key would.

### The look

`ui.look { accent?, surround? }` sets the interface's accent colour (shaded as the theme shades its
own) and the area round the canvas, `0xRRGGBB` each; `null` gives the app's own back. The first
plugin running that sets each wins; turned off, its colours go.

### Stepping in on the app's commands

A plugin may step in on one of the app's commands however a person runs it (its key, the Undo and
Redo buttons):

| Method | |
|---|---|
| `commands.wrap { name }` | Told `{ "type": "before", "command", "args" }` as it starts and `{ "type": "after", … }` once done. The app doesn't wait. |
| `commands.replace { name }` | The app's own isn't done: told `{ "type": "instead", "command", "args", "call" }`. One plugin replaces a command at a time, the first to ask. |
| `commands.pass { call }` | On its `instead` message: the app's own goes ahead after all. One that doesn't finish that message within 2 seconds, fails on it or stops lets it go ahead too, so a slow or broken plugin never takes a command away. |
| `commands.unwrap { name }` | Takes either back; a plugin stopping takes all of its back. |
| `commands.wrapped` | `[{ "name", "replace" }]`. |

A command a plugin runs (`commands.run`), or one let go ahead, isn't asked about again.

### Background jobs

Long work goes to a job, so neither the interface nor the plugin's own messages wait for it:

| Method | |
|---|---|
| `jobs.start { name, input? }` | Starts job `name` (lowercase letters, digits, `-` and `_`, at most 40) with `input` (JSON, at most 16 MiB): `{ "job" }`. |
| `jobs.cancel { job }` | `{ "cancelled" }`, whether there was such a job. |
| `jobs.list` | `[{ "job", "name", "running", "done", "cancelling" }]`, in the order started. |

A job runs on a worker: a copy of the plugin's code of its own, on a thread of its own, called at its
export `craft_job(at, len)` (or its older names' `tooncraft_job`) with `{ "job", "name", "input" }`.
The plugin's own start doesn't run there, and it reaches nothing of the app's: in a job `call`
answers only `jobs.progress { done }` (0 to 1), `jobs.cancelled` and `jobs.answer { result }` (or
`{ error, message }`). Two of a plugin's jobs run at once (four of every plugin's), the rest wait
their turn (sixteen at most); each has two minutes and 256 MiB. Its card shows each job ("Working:
count, 40%") with a switch that cancels it; a plugin turned off takes its jobs with it. The plugin is
told `job_progress` (at most ten times a second) and, once, `job` with its `result` or `error`
(`cancelled`, `too_slow`, `crashed`, `memory`, `damaged`, `unsupported` when its code has no job
export, or its own).

### GPU compute

`gpu.compute { code, items, buffers, outputs, values? }` runs a plugin's WGSL `fn work(i: u32)` once
for each of `items`, over up to three buffers of words (its own `data`, a layer's pixels or zeros),
the `outputs` read back or written to layers as one undo step. The request is read and held to its
caps by the shared host; ToonCraft doesn't run plugins' compute code on its GPU yet, so a request
that holds up answers `unsupported` for now.

## Trust: full access, Restricted mode, safe mode

**Full access.** A plugin can do anything the app can do, adding to it. What it reaches beyond the
app and its own folder a person grants per plugin, on its card: folders they pick and the network
(its Network switch); there are no other permission prompts. The import screen says so ("This plugin
can do anything ToonCraft can do, including reading and changing your projects and reading and
writing its own files, and it can use the internet once you let it…"), and
each card says what the plugin may reach ("Comes with ToonCraft", or "From outside ToonCraft. Full
access…") and what it has put in the app ("Adds: 2 commands, a filter, listens for colour.change").
The safety is in who may install what, in the limits, and in recovering from a bad plugin:

- **Restricted mode** (the top of Settings › Plugins, on as the app is installed): only the plugins
  that come with the app run. Plugins from anywhere else can be imported but not turned on; their
  cards say why. The app's own plugins are known by their file alone: a SHA-256 of the manifest and
  of every file in it, compared with the app's own file of that plugin. A file with the same id but
  anything changed in it is from elsewhere; the app's own file imported again, however it was
  zipped, is the app's own again. Turning it off asks first ("Plugins can
  do anything ToonCraft can do, including reading and changing your projects, and use the internet
  once you let each one. Only turn on plugins from people you trust."); turning it on stops every plugin from outside at
  once, keeping what each had set. Someone who already had imported plugins before it came in finds
  it off.
- **Safe mode:** while the app is in the foreground with plugins running, a note in the plugin folder
  names them; it goes when the app goes to the background or closes as it should. Found on the next
  start, the app ended with them running (it crashed or was killed): it asks "ToonCraft closed
  unexpectedly while these plugins were on: … Start with them turned off?", and until that is
  answered they don't start.

## Building it

Start from a plugin in [`plugins/`](../plugins) (`interface-look` is the smallest):

```toml
[package]
name = "grid-tools"
version = "1.0.0"
edition = "2024"

[lib]
crate-type = ["cdylib"]

[dependencies]
tooncraft-plugin = { path = "../../sdk/tooncraft-plugin" }

[profile.release]
opt-level = "s"
lto = true
panic = "abort"
strip = true
```

```rust
use tooncraft_plugin::{Plugin, Result, filters, pixels, ui};

#[derive(Default)]
struct Grid;

impl Plugin for Grid {
    fn start(&mut self) -> Result<()> {
        filters::register("grid", "Grid", &[ui::Setting::slider("spacing", "Spacing", 4.0, 128.0, 1.0, 16.0, " px")])
    }

    fn filter(&mut self, _filter: &str, layers: &[u64], values: tooncraft_plugin::serde_json::Value) {
        // read each layer a band at a time with pixels::read, draw, pixels::write
    }
}

tooncraft_plugin::export!(Grid);
```

Build it for `wasm32-unknown-unknown` (`rustup target add wasm32-unknown-unknown`) and pack
`manifest.json`, the module as `plugin.wasm` and its `assets/` into a zip named
`<name>.craft-plugin`. In this repository `python tools/pack_plugin.py <name>` does both, into
`dist/`.

## Speed

The app runs plugins on the shared host's compiler (Cranelift) on 64-bit Android and the desktop,
each module compiled once and kept compiled beside the plugins (`plugin-code/`), and on its
interpreter elsewhere and wherever the compiler can't start (`CRAFT_PLUGIN_ENGINE=interpreter` asks
for the interpreter). Even compiled, a plugin's own code runs more slowly than the app's: keep
per-pixel work to whole bands of rows read and written at once, never a call per pixel. A host call costs microseconds and a JSON call tens of them. The
app's tests measure a plugin starting (module checked, compiled for the interpreter and its start
run) and a message with one call; see `PLAN.md` for the numbers on the machines the app is built on.

## Other languages

Any language that builds a plain WebAssembly module can write a plugin: import the seven functions
from `craft@1`, export the four (`craft_…`), and speak JSON through `call`. The interface is described in
[`tooncraft-plugin.wit`](tooncraft-plugin.wit), each function `f` of interface `i` called as
`call("i.f", {…})` with its arguments and answer as JSON (the bulk `pixels`, `masks` and `log`
functions are core functions of their own).

## The plugins that come with the app

Each folder of [`plugins/`](../plugins) is a plugin, packed by `python tools/pack_plugin.py --bundle`
into `crates/core/bundled-plugins/` (with the SHA-256 of the sources it was built from, which the
tests hold it to). The app adds each to the plugin folder the first time it comes with it, through the door an import
goes by, **off**, and from then on it is like any imported plugin: the same file format, checked, kept and run the same
way, removable (removed, it stays removed until **Restore** on the Plugins page adds the app's own file of it again,
off). A newer copy that comes with an update takes the place
of the older one, keeping whether it was on and what it had set. The app holds no code for any one of
them.

| Plugin | What it does | Doors |
|---|---|---|
| `interface-look` | An accent colour of your own, and the area round the canvas. | settings, the look |
| `keyboard-shortcuts` | Ready-made keys for rows, layers and turning the view, and a panel to bind any free key to any command. | keys, commands, panels, settings, storage |
| `colour-tools` | Colour harmonies of the colour you paint with and the colours used last; Invert Colours, Desaturate and Posterize. | menu items, panels, filters, events, pixels, storage |
| `smart-bones` | Bones that drive poses as they turn (see below). Kept in the project. | menu items, panels, events, effects, bones, layer keys, vector points, project data |
| `stamp-brushes` | Comes with a collection of stamp brushes (star, heart, triangle, dot, diamond), drawn by its own code and added to the brush library as it first starts. | brushes it comes with, events, card rows, storage |
| `krita-brushes` | Krita's presets and bundles drawn as Krita draws them, edited in a Krita brush studio of its own. A universal plugin (one file for every Craft app), taken in as it is (`python tools/pack_plugin.py --take`, its SHA-256 in `krita-brushes.made`). | brush engines, card rows, panels |
| `brush-engine` | Brushes from `.brush`, `.brushset` and `.brushlibrary` files drawn by the brush engine they were made for, compiled to WebAssembly: their shapes, grains, spacing, jitter, tapers, pen dynamics, colour dynamics and dual brushes. Universal, taken in as it is (`brush-engine.made`). | brush engines |
| `storage-folder` | Keeps the projects in a folder you pick (one a sync app keeps the same on your other devices, say), puts exported videos there too, and brings in what changed there as the projects screen opens: each a switch on its card. Universal, taken in as it is (`storage-folder.made`). | folders, projects, events, timers |

### Smart Bones

Pick a bone on its panel (the editor's menu › Smart Bones; it opens on the bone selected on the rig), turn it, change what it should drive,
then **Add Pose**. A pose keeps what changed, as moves from where things rest:

- the points of the Mesh effects of the rig's layer, its row and the layers of its drawing. Painted
  and vector layers bend through a mesh;
- the points of the path layers there, with their handles: moved directly, by their own keys;
- for each layer or row the bone drives (**Drive the Selected Layer** or **Row**, with the rig's bone
  picked first): its position, rotation, scale and opacity, and for a symbol layer the frame of its
  clip it shows. A mouth symbol with one frame per mouth shape switches shapes as the bone turns.
  The frame shown switches once the bone reaches the pose; it never blends.

Each pose has its own ease. Between two poses the moves blend by how far the bone has turned from
one to the other. Past the last pose that pose holds, and turned the other way each side has its
own poses. Several smart bones moving the same thing add up. Of several setting a symbol's frame,
the last one made smart wins.

A bone made a **Dial** bends nothing itself (its strength is set to 0) and only drives its poses: a
control to turn. Made a bone again, its strength comes back.

The poses are written into keys (baked), not worked out as each frame is drawn: a plugin's code
can't run inside the drawing of every frame, which happens on several threads, during export too.
So they're written again whenever anything they're written from changes:
- the rig's keys, limits or IK, and the poses;
- where things rest: a mesh's or path's resting points, a driven layer's own values;
- where its drawing starts.

The rewrite is part of the same undo step. Playing back costs nothing more than playing keys. They're
written across the frames the rig is keyed over (a drawing layer's within its drawing), and the keys
they wrote last time are taken out first.

## The plugin store

Settings › Plugins has two sections: **Core Plugins**, those the app comes with, and **Community
Plugins**, everything else, under the store's card. **Browse Plugins** reads ToonCraft's list, the
repository `bearcraft-studios/tooncraft-plugins` (`plugins.json`: one entry per plugin;
`stats.json`: downloads, written by its Action), and shows the plugins naming `tooncraft` among
their `apps` that run on this version. Searched, sorted (most downloaded, recently updated,
recently listed, name) or only those installed, each has a page: its version, its repository, its
newest release's notes and its README.

- **To list a plugin**, open a pull request on that repository adding its entry. The plugin itself
  stays in its author's repository: a release per version (the tag is the version), carrying one
  `.craft-plugin` file, and a `README.md`.
- **Install** takes the file of the repository's newest release: over https from GitHub only, the
  size and SHA-256 the release says, the manifest's id the entry's. It is then read as any import
  is, and the app asks first, with what a plugin can do and where the file came from. It starts
  **off**; Restricted mode holds it like any plugin from outside the app.
- **Updates** are looked for as Browse opens (each plugin's release at most every 6 hours) and on
  Refresh and **Check for Updates**, never in the background, and installed only by a tap. The plugin
  keeps its settings, and stays on or off. A plugin is updated from the repository or folder it came
  from, never from a listed one that only has the same id; one from a file's own address gets
  updates only if that file was a release's of its listed repository. One the list doesn't show is
  updated from its row under Browse Plugins.
- **Install from URL** takes `owner/name`, a GitHub address, or a plugin file's own address.
- **A plugin kept in the list's repository** has an entry under `folders` (its `folder` names
  `plugins/<folder>/`, where its `README.md` and pictures are) instead of a `repo`; its releases are
  those of the list's repository, their file, size, SHA-256 and notes read from `stats.json`. It
  installs, updates and opens from its page like any other, and a folder's GitHub address is taken
  by Install from URL. A plugin the app comes with, updated from its folder, is no longer the app's
  own file, so Restricted mode holds it.
- **Pictures:** an entry may name a `picture` (a path inside its repository or folder); the card
  shows it at its right, and a README's `![caption](path)` shows on the plugin's page, no wider than
  the page, large over the window once tapped. Only PNG, JPEG and WebP of at most 2 MB and 4096
  pixels a side, from the plugin's own repository (or folder) on GitHub, are read, one after the
  other once they are to show; one that can't be had isn't there. A page's pictures go as it is left.
- **On a plugin's page:** the search clears with the mark at its right; **Last update** opens the
  repository's releases; **By** opens the author's page once the plugin is installed (its manifest's
  `authorUrl`); **Copy link** copies the address Install from URL takes; **Support the author**
  (its manifest's `fundingUrl`, once installed) opens where to support the author.

What was read last is kept beside the plugins (`plugin-store/`), so Browse works offline and says
how old its list is. The code is the shared host's `registry` module; the app's words and its list's
address are in `crates/core/src/plugins/registry.rs`. Requests are made by Android's own client, and
by the system's `curl` on the desktop.

## Add only

Plugins **add** to the app: commands, menu items, panels, settings, filters, brushes, keys, colours,
reactions to events, changes to the project when asked. They don't change what the app's own
features do: no plugin runs before, after or instead of one of the app's commands, takes keys the
app uses, or rewrites the app's own interface. With any number of plugins on, the app looks and
behaves as it does without them, apart from what they add.
