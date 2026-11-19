# Note Lab interface direction

## Intended experience

A daylight writing desk for connected notes. The note is the primary surface; related material stays legible beside it. Avoid a metrics dashboard, decorative cards and an imitation of other apps' themes.

## Tokens

| Role | Value |
| --- | --- |
| Document paper | #F6F8FC |
| Navigation surface | #E8EDF5 |
| Primary ink | #192C43 |
| Secondary ink | #617287 |
| Action / keyboard focus | #3859C7 |
| Active selection | #DDE6FF |

Body type 16–18 px; navigation 14 px; note title 32 px. Use a readable proportional sans for notes and UI, with monospace reserved for code. Never bundle proprietary system font files. Text stays left aligned, with a comfortable document width near 720 px and roughly 40 px side margins when space permits.

## Layout

```text
Note Lab / workspace        Search notes                 New note
+------------------+------------------------------+--------------------+
| Pinned notes     | Folder / note                | Connections        |
|                  | Title              Write Read| Linked from        |
| Notes and folders|                              | Source + excerpt   |
|                  | Document                     |                    |
|                  |                              | Links in this note |
| Open folder      |                              | Note + excerpt     |
+------------------+------------------------------+--------------------+
                  Save state / word count / workspace
```

Navigation is about 240 px, the optional context rail about 260 px, both subordinate to the document. Collapse context first in narrow windows. Focus mode removes both side panels. Use clear selected states, visible focus outlines and restrained borders only where they separate working regions.

The distinguishing element is the readable Connections rail. It should explain where a reference came from, not merely display a node count. Incoming and outgoing links are separate, and ambiguous targets must be identified rather than guessed.

## Interaction

Real actions: Open folder, New note, Write, Read, Focus, save, search and link navigation. Cmd+K focuses search, Cmd+N creates a note, Cmd+S saves, and Escape dismisses transient controls. Autosave shows meaningful saved/unsaved/error state. No pretend sync button, disabled future-feature gallery or success messages unsupported by disk writes.

Launch into a welcome screen with Open and Create actions. Creation offers a small original
example notebook, enabled by default, to introduce connected notes. Examples are compiled in
and copied only into a newly created folder. Existing user folders are opened only by user choice.

## Design review before implementation

The initial generic three-panel template was refined around reading link context: quieter navigation, a broad document surface and excerpts in the context rail. We excluded dashboard cards, giant status numbers and decorative gradients because they compete with writing. Color follows working state instead of branding every element. Rich editor behavior and accessibility must be tested in the actual native window; choosing Rust alone does not establish either quality.
