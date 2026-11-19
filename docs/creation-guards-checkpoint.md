# Guarding asynchronous note creation

## Design before implementation

Creating a note is a file operation followed by a UI decision. A successful write must retain the
new file, while navigating to it requires the originating dialog, notebook, selected source/view
and submitted writing to still be current. A cancelled/replaced/edited dialog, subsequent typing,
navigation or a newer modal must keep the current workspace and show the created path. Failure
must update only the matching form. An old or duplicate receipt must not clear a newer job's busy
state or apply another notebook's snapshot/cleanup.

Give every form and creation attempt separate IDs. Capture notebook generation/root, selection
generation, current mode/note, form path and current dirty-buffer fingerprints at submission.
Validate receipt scope before retiring foreground busy state. Validate UI continuity before
selecting the created note; otherwise keep the source writing and any newer dialog untouched.
Existing storage exclusive-create, history/recovery cleanup and conflict rules remain authoritative.

This prepares Create-and-link: a future caller must additionally retain an exact source range,
text/cursor/content revision, alias/fragment and notebook identity, and insert only after a valid
creation receipt. Undo applies to the source buffer edit; creating the file is a separate durable
action. Failed/cancelled/stale continuations must never substitute a different target or overwrite
intervening writing. The popup must open the ordinary creation dialog, not write a file itself.

Use real controller/egui tests with deterministic held workers for cancellation, newer forms/path,
typing/navigation, failure/collision, notebook scope and duplicate receipt behavior. Keep the
existing happy-path new-note/history/recovery checks. Claude retains its exclusive heading files;
root edits only app/controller/new-dialog and a dedicated creation module/tests. No global format.

## Verified controller checkpoint

`artifacts/creation-guards-20261116T153347Z` contains a frozen 136-file source tree, source ZIPs,
hash manifests, diff, release checks and a separate Apple Silicon bundle. The frozen tree uses
the verified trail checkpoint's versions of Claude-owned heading/link files; it intentionally
excludes that concurrent work. Tests ran against this exact tree, with root's Cargo target reused
sequentially and a separate target retained by Claude. No timing comparison is made.

All 196 release tests passed: 133 library/controller/input and 63 integration checks, plus one
deliberately ignored opt-in profile. The six new controller cases cover cancellation during a
held worker, replacement/edited forms and retry, subsequent navigation/typing/view/modal changes,
collision and invalid-path failures, duplicate receipts during a newer creation, and late results
after opening another notebook or reopening the same path. Existing keyboard creation, notebook,
history and recovery cases also pass. Formatting, release build, both bundled MCP flows (16 tools),
packaging and strict deep codesign pass.

Only matching current-attempt receipts can retire creation busy state or apply their snapshot and
recovery cleanup. Following the new note additionally needs the original form/path and workspace
context. A matching completed form closes, while replaced/edited forms survive. On stale UI
continuations, the new file remains indexed and its path appears in the notice. Copied source
buffers are retained when continuation no longer follows; current writing is never replaced.

The packaged controller candidate has not been launched. The previously native-reviewed trail
build remains the single useful open app. A combined heading-completion/controller build will
receive integrated release and brief native checks after Claude releases ownership. All 33
protected Markdown hashes match. Only documentation differs from this build's frozen source
manifest; the live combined tree is not claimed release-verified. No dependency, storage schema,
graph revision, MCP or retrieval-policy change. The overall goal remains active.
