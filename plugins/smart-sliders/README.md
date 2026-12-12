# Smart Sliders

A ToonCraft plugin prototype for two independent, one-to-one symbol-marker controls.

## Intended V1 behaviour

- X Slider controls the internal time of one assigned symbol layer.
- Y Slider controls the internal time of a different assigned symbol layer.
- Each slider is continuous from 0% to 100%; its value maps across the assigned symbol clip's frame range.
- Slider changes are keyed at the current main-timeline frame. Both can be keyed at the same frame.
- The symbol layer's ordinary `ti` channel is the playback source, so no separate runtime evaluator is needed.
- The two sliders never write the same symbol layer.

## Current prototype limits

The public plugin API exposes symbol layers and their `ti` keys, but does not expose a symbol's nested clip duration or its complete nested property list. Therefore this prototype asks for the marker's frame count rather than guessing it. It also cannot yet perform reliable cross-symbol property-overlap validation from the public API. V1's safe rule is to assign two distinct symbol layers; users should keep their animated target properties separate.

This is an early source prototype, not yet a tested installable `.craft-plugin`. Build and install only after the GitHub Actions build succeeds and the package has been validated in ToonCraft.

## Build

From the repository root:

```sh
python tools/pack_plugin.py smart-sliders
```

The resulting package is `dist/smart-sliders.craft-plugin`.
