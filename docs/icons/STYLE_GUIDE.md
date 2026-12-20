# ToonCraft icon style guide

The rules for ToonCraft's interface icons. Every one of them is drawn for ToonCraft; no third-party
icon set is used.

## Where an icon comes from

- **Draw from the idea, never from another app's icon.** Start from what the control does ("a
  bin", "two links of a chain", "marching ants") and build it from this guide's shapes. Don't trace,
  redraw, adapt or work beside another app's glyph, and don't feed one to a tool.
- **What we match is the slot, not the drawing.** Each icon's slot is a measured fact, kept in
  [`assets/icons/slots.tsv`](../../assets/icons/slots.tsv): the box its ink fills in the core's
  50-unit icon box (which each app scales to the button the icon shows in) and the weight of its
  lines there. A drawing is scaled into its slot keeping its proportions, centred, filling it across
  or down, its lines drawn as heavy as the slot says. Nothing else about an earlier glyph is used.
- **A distinctive mark gets our own idea.** Where a control's usual picture is one app's own
  invention rather than a common symbol, pick a different, plain idea. Common symbols (play, pause,
  plus, cross, tick, chevrons, a magnifier, an eye, a padlock, a speaker, a microphone, a keyboard,
  scissors, a clipboard, a folder, the keyframe diamond) keep their meaning, in our own drawing.
- **Undo and Redo are Josh's arrow**: a U-turn drawn on a 216-unit grid, a line 20 thick running
  along the bottom, turning up round a half circle and back to a head pointing back (Undo); Redo is
  the same arrow mirrored.
- **Every drawing is recorded**: its code and its idea in words in `tools/icons/icons_*.py`, its
  master SVG in `assets/icons/tooncraft/<Icon>.svg`, and a row in `ATTRIBUTION.md` as original work.

## Grid and shapes

- A 24-unit square grid; the drawing stays inside it, mostly in the live area 2 to 22. It is then
  scaled into its slot.
- Filled shapes in one colour (the interface tints it). A part may be fainter where the idea needs
  depth (sheets behind sheets, ghosts of earlier frames) or a stroke's band shown behind its path.
- Built from plain geometry: circles, capsules (a line with round ends), rounded rectangles,
  triangles with rounded corners, arcs and dashes (`tools/icons/shapes.py`).
- Details are knockouts: real holes through the shape (outlines are filled even-odd), at least
  1 unit wide, 0.5 to 0.7 beside small marks.
- A line icon keeps its slot's weight (a slot's weight 0 marks a solid icon, whose lines are
  2 units).
- Long tools (brush, dropper, pencil) lie on the diagonal from lower left to upper right, their
  working end down.

## Making them

`python tools/icons/draw_icons.py` (needs shapely) draws every icon, fits it to its slot and writes
the masters and `crates/core/src/icons/drawn.rs`, the outlines both apps paint through
`icon_shapes`: the Android app fills them as paths (even-odd), the desktop app draws the core's
coverage of them (`icon_mask`) once per size into a texture tinted with the icon's colour. The
core's tests check that every icon stays inside its slot and fills it one way, that no two icons
are alike, and that Redo is Undo mirrored.

## The bars, the tools and the editor menu

| Icon | Idea |
|---|---|
| Burger | Three rounded bars, the middle one shorter |
| Pointer | A cross of four arrows pointing out from the middle: moving a layer |
| Selection | Marching ants round a pebble: a dashed, gently uneven loop |
| Brush | A flat brush on the diagonal: a square-cut block of bristles, a crimped ferrule and a tapering handle |
| Eraser | An eraser standing on its worn end, leaning right, its top in a sleeve, a rubbed-out line beside it |
| Smudge | A smear: a round blob of paint drawn out into three tapering streaks |
| Fill | A rounded box half full of paint, its surface a wave |
| Pipette | A solid dropper on the diagonal, its bulb up to the right, a drop falling from its tip |
| Text | A plain capital T with a text cursor beside it |
| Path | An arch between two square points, a handle drawn up from the left one to a round knob |
| Layers | Three sheets fanned up to the right, the front one solid, the ones behind fainter |
| Properties | A dial: a ring with its pointer turned up to the right and ticks round its top |
| Trash | A bin with its lid tipped up off it to the right |
| Undo | Josh's U-turn arrow: a line along the bottom turning up round a half circle and back to a head pointing back |
| Redo | The Undo arrow mirrored, its head pointing forward |
| Fullscreen | The four corners of a frame |
| Help | A question mark in a ring |
| Guides | A frame crossed by two dashed guides, one across and one down |
| Ruler | A set square: a right triangle with a triangular window and marks cut in along its foot |
| FlipAcross | A two-headed arrow across a dashed upright axis |
| FlipDown | A two-headed arrow down across a dashed level axis |
| ClearSelection | The selection's dashed pebble struck through |

## The timeline and the rows

| Icon | Idea |
|---|---|
| PreviousFrame | A bar and a triangle pointing back to it |
| NextFrame | A triangle pointing on to a bar |
| Onion | A ball and two fainter ghosts of it trailing up to the left: the frames before |
| PegsOn | Out of pegs: a sheet slipped off a peg bar's three pegs, turned aside |
| PegsOff | On its pegs: a sheet hung straight on a peg bar's three pegs |
| Loop | A round-cornered track with one arrow head running right along its top |
| FastReverse | Two triangles pointing back, nose to tail |
| FastForward | Two triangles pointing on, nose to tail |
| Play | A triangle pointing on, its corners rounded |
| Pause | Two upright bars with rounded corners |
| Eject | The timeline's drawer, two rows in it, a chevron over it pointing up |
| UnEject | The timeline's drawer, two rows in it, a chevron over it pointing down |
| Add | A plus, its arms round at their ends |
| Magnet | An upright horseshoe magnet, its poles up and their tips cut off |
| Hierarchy | A little chart: one box above two, joined by a fork |
| Keyframe | A diamond with rounded corners |
| Eye | An almond outline with a solid pupil, a glint cut out of it |
| EyeClosed | A closed eye: the lid's curve with four lashes under it |
| Disclosure | A small triangle pointing right |
| DisclosureClosed | A triangle pointing right, rounded |
| DisclosureOpen | A triangle pointing down, rounded |
| Chevron | A chevron pointing right |
| More | Three dots in a row |
| Cross | A cross, its arms round at their ends |
| Curves | An easing: an S rising from a point at the lower left to one at the upper right, over a base line |
| Tick | A tick, its ends round |
| Back | A chevron pointing left |
| LockClosed | A closed padlock, a keyhole cut in its body |
| LockOpen | An open padlock: its shackle lifted off the body and swung open at the right |
| Focus | A dot in the middle of four corner brackets, as a viewfinder frames it |
| AlphaLock | A checkerboard of see-through squares with a small padlock in front of its corner |
| BadgeVector | A square point with its handle laid through it |
| BadgeSymbol | A five-pointed star, its points rounded |
| Camera | A camcorder: a rounded body, its lens flaring out to the right, a light on top |
| BadgeVectorGroup | A folder with the vector point and handle cut through it |
| BadgePixel | A staircase of square pixels, three steps up to the right |
| ClippingMask | A paper clip, standing |
| Mask | A stencil: a square with a round window cut out of it |
| SoundOn | A speaker with two waves of sound |
| SoundOff | A speaker with a small cross beside it |
| Audio | Seven bars of a sound wave, tall in the middle |
| Microphone | A microphone: a rounded head, the cup round it and its stand |
| Stop | A square, its corners rounded |
| HierarchyArrow | An arrow going down and turning right |
| Linked | Two links of a chain hooked through each other |
| Unlinked | Two links of a chain lying apart |

## Panels and pages

| Icon | Idea |
|---|---|
| Grid | Four solid squares, two by two |
| List | Three rows, each a small square and a bar |
| AddFolder | A folder with a plus cut out of its front |
| Search | A magnifying glass: a ring and a heavier handle down to the right |
| FolderBack | A folder's back, its tab up at the left with a sloping edge |
| FolderFront | A folder's front, a rounded panel |
| Damaged | A page, its corner folded, a jagged crack cut down through it |
| CollectionPencil | A pencil on the diagonal: its point, a band, its body and an eraser |
| CollectionNib | An ink bottle, a label cut across it, a drop beside its neck |
| CollectionBrush | A round brush on the diagonal, its bristles swelling to a point |
| CollectionVector | A bold wave, round at its ends |
| CollectionTexture | A tile cut through by diagonal hatching |
| TabStroke | A stroke's dabs: dots in a row along a wave |
| TabShape | A circle, a square and a triangle |
| TabGrain | A paper's grain: a rounded square scattered with specks of a few sizes |
| TabScatter | Dabs flung out round a big one, smaller as they go |
| TabSize | A small dot and a large one standing on a line |
| TabOpacity | A square, its left half solid and its right half checkered |
| TabRotation | An angle: two arms from a point, an arc with a head between them |
| TabDualBrush | Two dabs overlapping, their overlap cut away |
| TabWetMix | Two drops, a small one beside a large one |
| TabColour | Three overlapping circles, their edges cut through each other |
| TabGeneral | A name tag: its hole and two lines of writing |
| ColourClassic | A colour field with its picker ring near a corner, a hue bar under it |
| ColourWheel | A ring cut into six pieces round a solid middle |
| ColourValues | Three upright sliders, each knob at its own height |
| ColourPalettes | A painter's palette, its thumb hole and three paints cut out |
| ActionSelect | A tick cut out of a disc |
| ActionRename | A text field: a rounded box, a cursor standing in it |
| ActionShare | Three dots joined by two lines, spreading to the right |
| ActionImport | A tray with an arrow coming down into it |
| ActionDuplicate | Two sheets, the front one solid with a plus cut out |
| ActionGroup | A folder, its tab at the right, a pocket line cut along its front |
| SettingsGeneral | A gear: eight teeth round a hole |
| SettingsImport | An arrow coming in from the left through an open door |
| SettingsAppearance | A disc half solid and half outline: light and dark |
| SettingsGestures | Two fingertips spreading apart, an arrow out from each |
| SettingsKeyboard | A keyboard: its keys and space bar cut out |
| SettingsBackup | Stored copies: three flat drums stacked |
| SettingsInfo | A small i cut out of a disc |
| SettingsPlugins | A puzzle piece: a rounded square, a round knob out of its top and its right, a round notch in its left |
| Crop | Two crop marks, each corner running past the other |
| ClearKeys | A cross cut out of a disc |
| ExportVideo | A clapperboard: a board with its striped clapper raised |
| ExportGif | A picture with a turning arrow at its corner: a picture that moves |
| ExportImage | A picture: a round hill and a sun in a frame |
| ExportSequence | Three frames in a row on a strip |
| ExportPsd | A page with three bands across it, one above another |
| ExportProject | A document, its corner folded, a play mark cut in it |

## The effects

| Icon | Idea |
|---|---|
| EffectBlur | A solid dot in two soft halos, each larger and fainter |
| EffectShadow | A rounded square with a fainter copy of it behind, down and to the right |
| EffectPixelate | A disc built of square blocks, its edge in steps |
| EffectChromaKey | Three bars of colour, the middle one taken out to an outline |
| EffectAdjustments | Two arrows side by side, one pointing up and one down: values turned up and down |
| EffectSharpness | A sparkle: four sharp points round a middle, the upright ones longer |
| EffectHalftone | Dots in three rows, growing from small at the left to large at the right |
| EffectTurbulence | Three wavy lines one above another, each wave set off from the one above |
| EffectNoise | A jagged line wandering up and down at random |
| EffectOrient | An arrow following a curved path, turned along it |
| EffectSpin | A pinwheel: four pointed blades swept round a middle |
| EffectParallax | A near square in front of a fainter far one, a two-headed arrow under them |
| EffectBones | A rig: two bones joined at a round joint, bent at it |
| EffectMesh | A hexagon split into six triangles from its middle, a dot at every point |
| EffectPerspective | A road running back: two sides meeting toward the top, dashes up its middle |
| EffectWarp | A square outline bent into a wave: its top and bottom sides wavy |
| EffectStroke | A solid disc with a ring round it, a gap between |

The Add Effect page's group headers show the FolderBack drawing in the accent colour.

## Tool options: transform, selection, bones, mesh, liquify

| Icon | Idea |
|---|---|
| ScaleUniform | A square frame with a two-headed arrow from corner to corner inside it |
| ScaleFreeform | A wide frame with a two-headed arrow across it |
| ScalePerspective | A frame narrowing as it goes back, a point at each corner |
| ScaleWarp | A frame whose inner lines bend |
| Pivot | A thumbtack standing on its point |
| ResetTransform | An arrow curving back round to the left of a dot |
| EnterGroup | An arrow going right into an open folder |
| MergeDown | An arrow coming down onto a solid slab from a line above |
| MergeAll | Three short arrows coming down side by side onto a solid slab |
| ClearLayer | A broom on the diagonal: a long handle, its fanned head sweeping at the bottom left |
| FilterNearest | A checkerboard of hard square pixels, three by three |
| FilterBilinear | A square fading smoothly from solid at the left to faint at the right |
| Subtract | A minus, its ends round |
| SelectFreehand | A lasso: a dashed loop tipped to one side, a solid rope curling down from it |
| SelectRectangle | A dashed rectangle |
| SelectEllipse | A dashed ellipse |
| ActionCopy | Two sheets, the front one solid |
| ActionCut | Scissors, open, their handles down |
| ActionPaste | A clipboard: its clip and two lines of writing |
| Invert | A square split in two: the solid half holding an empty circle, the empty half a solid one |
| SoftEdge | A solid disc ringed by dots, fainter as they go out |
| ToolBack | An arrow pointing left |
| AddBone | A bone and a plus |
| TransformBone | A bone with a curved arrow turning it round its root |
| BonePosition | A bone with a cross of four arrows at its tip |
| BoneScale | A bone with a two-headed arrow along beside it |
| BoneBinding | A bone tied by a dashed line from its tip to a square |
| MeshAdd | The mesh with a plus at its lower right |
| MeshCut | The mesh with a cross at its lower right |
| MeshTransform | The mesh with a cross of four arrows at its lower right |
| MeshSmudge | The mesh with a smear at its lower right: a blob drawn out into three tapering streaks |
| Liquify | A block melting, three drips running off it |
| LiquifyPush | An arrow pushing right, waves trailing behind it |
| LiquifyTwirlRight | A spiral winding out clockwise to an arrow head |
| LiquifyTwirlLeft | A spiral winding out anticlockwise to an arrow head |
| LiquifyPinch | Four chevrons pointing in at a dot |
| LiquifyExpand | Four chevrons pointing out from a dot |
| LiquifyReconstruct | A wavy line set straight: the wave, an arrow down, the straight line |
| EditShape | A line with a ring to grab at each end |

## The path tool

| Icon | Idea |
|---|---|
| PointCorner | Two lines meeting in a sharp point, a square on the point |
| PointSymmetric | A curve through a square point, its handles out the same length each side |
| PointAsymmetric | A curve through a square point, its handles in line, one short and one long |
| PointDisconnected | A curve through a square point, its handles bent apart |
| ShapeEllipse | A circle's outline |
| ShapeRectangle | A square's outline, its corners sharp |
| ShapeRounded | A square's outline, its corners well rounded |
| OpenPath | A loop broken at its top, a square point on each loose end |
| ClosePath | A closed loop with a square point on it |
| AlignInside | A square path with its stroke's band lying inside it |
| AlignCenter | A square path with its stroke's band lying across it |
| AlignOutside | A square path with its stroke's band lying outside it |
| CapButt | A path's end: its stroke stopping square at the end point |
| CapRound | A path's end: its stroke rounded past the end point |
| CapSquare | A path's end: its stroke squared off past the end point |
| JoinMiter | A corner whose stroke's outside meets in a point |
| JoinRound | A corner whose stroke's outside is rounded |
| JoinBevel | A corner whose stroke's outside is cut off |
