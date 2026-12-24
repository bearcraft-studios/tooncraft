# craft-plugin-host

The app side of the Craft apps' plugin system: what every app does the same way, kept here once and
copied into each app (ProCraft: `crates/craft-plugin-host`) by its `tools/sync_craft_plugins.py`.

- `format`: one format. Files are `.craft-plugin` (`.procraft-plugin` and `.tooncraft-plugin` read
  the same), modules import `craft@1` (`procraft@1`, `tooncraft@1` link to the same functions), and a
  manifest's `apps` names the apps it runs in with the oldest version of each.
- `package`, `manifest`, `zip`, `digest`, `text`: plugin files and kept folders, checked before
  anything in them is used. A manifest's text may carry an app's own words, so one file reads right
  in every app: `descriptions` (by app id) over `description`, and on a card a field's plural over
  it (`labels` over `label`, through `manifest::words_for`).
- `abi`: the version 2 interface a module is built against.
- `trust`: the app's own plugins known by what their file holds, Restricted mode, safe mode.
- `runtime`: the engines, behind one interface shaped like wasmi's. wasmi everywhere; with the
  `jit` feature, wasmtime with Cranelift on 64-bit Android, Linux, macOS and Windows on x64 (not
  Windows on ARM, where wasmtime's support is young), its compiled modules kept on disk by this
  crate (`runtime::set_cache_dir`: whole, named by the module's hash and the engine's
  compatibility, checked before they are read back; no C code built); `runtime::warm` compiles one on a thread of its own, so the app's
  interface never waits on a compile (`Module::ready` says whether one would). The interpreter
  checks every module, both engines take the same features, and fuel is counted in the
  interpreter's steps on both, so a file runs, is refused or is stopped the same on every device. `CRAFT_PLUGIN_ENGINE=interpreter` runs everything on the
  interpreter. On Android the compiler checks bounds in its code rather than through signals (the
  app's runtime has handlers of its own).
- `app`: the traits an app implements (`ArtworkAccess`, `AppCommands`, `PluginPlatform`, `Storage`)
  and the values of its features plugins may hold (`AppValue`).
- `stop`: why a plugin stopped (`Stop`), in the words its card shows, and a panic counted as a crash.
- `doors`: the doors there are (`DOORS`, only ever added to; each app answers its own list), the copy
  of a plugin's code a door goes through (`DoorCopy`: its own memory, told the plugin's settings,
  exports under its module's prefix, calling nothing of the app's, capped), and which plugin answers
  each door (`OpenDoors`).
- `brushes`: brush engines behind the `brush_engine` door: the engines a plugin declares, the
  records each call is handed and answers, looks and dabs read back app-neutrally, and the calls on
  a door copy. Laying the dabs is each app's own.
- `records`: the field records doors hand back and forth.
- `events`: every event a plugin may subscribe to, its name and bit, the same in every app.
- `folders`: folders a person grants a plugin (`Grants`, kept with it), the app's way into them
  (`FolderAccess`; `PlainFolderAccess` on the desktop), the `files.*` methods with a `folder`,
  each folder's notes (`files.note`), and `files.copy` between the plugin's own folder and those.
  `files.pick_folder` asks the platform's picker (`PluginPlatform::pick_folder`); `picked` grants
  what came back and makes the plugin's `folder_picked` message; `revoke` takes one back, and
  `regrant` points a handle at the folder picked again on the card.
- `network`: the network as a permission. `check` before each `http.request`: made only once the
  person let the plugin (`Grant`, kept with it; its first request is kept as asked, so the app shows
  a switch on its card, labelled by `label`), and only to the domains its manifest names
  (`network`; `host_of` reads the host past any user, port or trailing dot). `set` keeps the
  person's choice and makes the plugin's `network` message.
- `documents`: the app's documents as a plugin reaches them (`DocumentAccess`): `gallery.list`,
  `document.export` (the file Share makes, into a folder or handed over) and `gallery.import`.
- `registry`: the plugin store (each app's `docs/plugin-store.md`): each app's own list, in a
  repository of the app's own (`Sources::github`, which the app gives `Store::new`); the list
  (`plugins.json`) and its downloads (`stats.json`) read, an entry that breaks a rule skipped and
  the rest kept; Browse's list (`listings`: this app and its version, searched, sorted by
  downloads, updates, listing or name, only what is installed if asked; Installed and Update); a
  release as GitHub answers for it and its plugin file; Install from URL (`source_of`); every
  request https only (http only to the computer itself), each redirect checked, the answer capped
  (`get`); the store's folder (`Store`: the list, releases and READMEs as last read with their
  `ETag`s, kept for offline; a download checked by its size, its SHA-256 and the id it must have;
  where each plugin installed from it came from; the updates known); how long ago (`ago`), in
  steps a person reads; a README's Markdown read into blocks of words and pictures
  (`registry::readme`), only of the plugin's own files and within their limits
  (`registry::pictures`); and plugins kept in folders of the list's repository (`Home`), their
  newest releases from `stats.json`.
  The words shown are each app's.
- `dispatch`: plugins stepping in on the app's own commands however a person runs them
  (`commands.wrap`: told `before` and `after`; `commands.replace`: told `instead`, `commands.pass`
  lets the app's own go ahead), a replacement that fails, runs over its two seconds or stops never
  taking a command away.
- `draw`: drawn panels, a panel a plugin draws itself and the app paints with its own painter
  (`ui.draw_panel`, `read_panel`): a `draw` message asks for its picture, the plugin answers with
  `ui.draw { panel, ops }`, a display list `read` checks (rects, rounded rects, lines, paths,
  text, its own images, clips; an op the app doesn't know passed over), touches go back as
  `pointer` messages, and `Drawing` keeps one draw out at a time and the last good picture.
- `web`: web-view panels, a plugin's own page in the platform's web view (`ui.web_panel`,
  `read_panel`): served from a host of its own only from its assets (`route`, `mime`), under a
  content policy that lets in nothing else and the internet only once the person lets it, to the
  domains its manifest names (`content_policy`); the page goes nowhere but its own pages
  (`navigates`); `craft.post` in the page (the `BRIDGE` script) reaches the plugin as a `web`
  message, `ui.web_post` reaches the page as a `message` event (`deliver_script`), waiting for it
  to load (`Posts`).

Nothing here names an app's document, interface or bindings.

## Checks

```
cargo fmt --all --check
cargo clippy --all-targets --features jit -- -D warnings
cargo test --features jit
cargo test                       # the interpreter alone, as on the iPad
```
