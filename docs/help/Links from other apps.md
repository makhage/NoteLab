# Links from other apps

Other apps, Shortcuts and web pages can open `notelab://` links:

- `notelab://open?vault=Notes&file=Plan` opens a note (by path or name).
- `notelab://new?vault=Notes&name=Inbox/Idea&content=Hello` creates a note (text up to 64 KiB). An existing note is never replaced.
- `notelab://search?vault=Notes&query=tag:%23idea` shows a search.
- `notelab://daily?vault=Notes` and `notelab://unique?vault=Notes` open today's note or a new unique note.

`vault` is the name of a notebook you have opened before; without it, the open notebook is used. A link can never reach a folder Note Lab does not know, or a path outside the notebook.

When a link that creates a note arrives while Note Lab is in the background, Note Lab asks first. You can tell it not to ask again for that notebook.

## Callbacks

Add `x-success=` and `x-error=` links to hear back. Web links open in your browser; a link to another app opens once you allow that kind of link.

Use **Copy note URI** in the palette to get a note's link.

Back to [[Start here]].
