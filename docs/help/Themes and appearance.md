# Themes and appearance

**Settings ▸ Appearance** sets light or dark, an accent colour (a preset or any colour you pick), the text size, the reading font, and the fonts for the interface and for code, chosen among the fonts installed on your Mac.

**View ▸ Increase text size** and **Decrease text size** change note text one point at a time. ⌘-scroll over a note does the same, unless you turn that off.

## A translucent window

On a Mac, **Settings ▸ Appearance ▸ Translucent window** lets the desktop show through frosted glass behind the sidebars, the toolbar and the status bar, while notes stay on opaque paper. The window turns see-through the next time it opens; after that the switch works at once. **Glass strength** sets how much shows through, and at every strength text keeps at least 4.5:1 contrast. With **Reduce transparency** on (System Settings ▸ Accessibility ▸ Display), the window stays opaque.

## A notebook's own theme

Put a `theme.json` file in the notebook's `.note-lab` folder. Note Lab reads it within a second of every change. Example:

```json
{
  "format": 1,
  "light": { "paper": "#fbf8f1", "ink": "#2b2a28", "accent": "#8a4b00" },
  "dark": { "paper": "#1d1c1a" },
  "fonts": { "interface": "Avenir Next" },
  "sizes": { "interface": 14 },
  "radii": { "controls": 4, "windows": 8 }
}
```

Colours: `paper`, `desk`, `rail`, `surface`, `ink`, `muted`, `rule`, `accent`, `selection`, `code`, `highlight`, `danger`. Anything Note Lab does not understand is listed in Settings and ignored, and colours that are hard to read on each other are flagged there too.

Back to [[Start here]].
