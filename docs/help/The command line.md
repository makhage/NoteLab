# The command line

`note-lab-cli` sits next to Note Lab inside the app (`Contents/MacOS`). It works on one notebook folder:

```
note-lab-cli --notebook ~/Notes files
note-lab-cli --notebook ~/Notes search "tag:#idea"
note-lab-cli --notebook ~/Notes --json tasks --todo
note-lab-cli --notebook ~/Notes append Inbox "- [ ] Call back"
```

Reading: `files`, `read`, `search`, `backlinks`, `links`, `tags`, `tasks`, `properties`, `unresolved`, `orphans`, `outline`, `wordcount`.

Writing: `create`, `append`, `prepend`, `daily`, `rename`, `move`, `delete` (to the notebook's trash), `property:set`, `property:remove`.

Every change checks that the note is still as it was read, keeps the previous version in history, and updates links when a note is renamed or moved. Run `note-lab-cli --help` for the details.

Back to [[Start here]].
