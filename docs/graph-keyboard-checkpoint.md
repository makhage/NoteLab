# Keyboard graph navigation

16 November 2026 UTC. This follows the graph redesign and the user's request to use headless
behavior tests plus screenshots for appearance. The graph can now be explored without a pointer.

## Behavior

Tab or a pointer press focuses the canvas. A thin focus outline and a short footer hint identify
the active graph. The Controls panel includes a collapsible keyboard guide. These bindings act
only while the graph has focus; Tab and Escape leave it normally.

| Input | Result |
| --- | --- |
| Arrow keys | Select the nearest suitable node in that direction, preferring less lateral movement |
| Page Down / Page Up | Cycle through all displayed notes, including isolated and overlapping nodes |
| Enter | Open the selected displayed note in Read mode |
| Shift + arrows | Pan the view by a fixed screen distance |
| Plus / equals / minus | Zoom around the center of the usable graph area |
| Home | Fit the displayed graph |

Arrow navigation describes spatial position, not a newly inferred relationship. Links remain
the same explicit source relationships used by the rest of the app and MCP. Navigation stays
inside the current filtered/local projection. If the current note is absent from it, Enter does
nothing; an arrow or Page key selects a displayed note first. Empty projections remain safe.

An offscreen keyboard selection is brought into view. When the control panel leaves sufficient
room, reveal and keyboard zoom use the uncovered part of the canvas. Reveal padding adapts to
very small available dimensions. Selection updates the existing app controller in Graph mode;
Enter uses the same Read navigation as pointer double-click. No file writes are introduced.

The canvas has one stable focus identity and one AccessKit GraphicsDocument node, rather than
creating a focus widget per note. Its accessible label includes the displayed count, selected
title, path and visible degree; its description explains the keyboard controls. Assistive
activation and Space open the selected visible note, ignoring any stale pointer hover.
This supplies accessible state and activation; it is not a claim of completed VoiceOver or
screen-reader certification. Native announcement behavior still needs a separate audit.

## Verification

Seven new real-egui input tests cover:

- Spatial selection, offscreen reveal, and Enter opening the selection instead of a stale hover.
- Cycling through isolated/coincident notes and recovering from an absent selection.
- Focused camera commands and rejection of Command-modified graph commands.
- Text-filter Home/cursor behavior, with Enter/zoom/pan keys not captured by the graph.
- Tab into/out of the graph, Escape out, and one correctly labeled accessibility surface.
- Filter-restricted and empty-result navigation.
- Assistive activation opening the selected visible note without pointer targeting.

The prior five graph input cases still pass. Together the 12 input tests completed in 0.12
seconds after compilation during the focused check. This is a test-suite timing, not a native
graph performance claim. Tests drive the actual graph UI with RawInput and inspect its actions,
camera, projected data, paint bounds and AccessKit output. They do not automate the desktop.

No new dependency, retrieval policy, MCP schema or storage behavior changed. Session-only display
preferences, native screen-reader validation, portable packaging and the larger product roadmap
remain open. The current running app bundle is retained; the separately packaged keyboard
candidate must not be described as launched or visually inspected without that evidence.

Final artifacts are in `artifacts/graph-keyboard-20261116T021835Z`. The complete suite passes
77 tests (43 library/controller/input, 27 core, 7 outline), both real MCP protocol checks pass,
and the separate `Note Lab.app` passes strict codesign verification. This candidate includes
the previous fast-drag fix and the new keyboard behavior. It has not been launched. Source,
diff, executable hashes and the check logs are archived alongside the bundle. The native
window left open from the previous turn remains the older visually inspected graph candidate.
