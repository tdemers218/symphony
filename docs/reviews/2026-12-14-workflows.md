# Completed workflow review · 14 December 2026

Baseline `bdca3d9`. Scope comes from the checked items in [PLAN](../PLAN.md),
the completed portions of M0–M5 in [ROADMAP](../ROADMAP.md) and the
[design priorities](../DESIGN.md). Evidence includes source inspection,
workspace tests and macOS captures of Default, Save and Recovery at
1024 × 640. This was a targeted review. Tablet hardware, other operating
systems, disk exhaustion and long production shots still need hands-on checks.

## Fixed in this pass

| Workflow | What an artist should see | Where to verify |
|---|---|---|
| Open after declining Save | Cancel the picker or open an invalid folder. The current scene remains edited and recoverable. A stopped reader exits the loading state. | App guard, dialogs and poll_open. Test the native picker manually. |
| Save during a long write | Repeat Save while drawing. Writes finish in order with only the newest requested follow-up snapshot retained. Later unsaved marks stay edited. Open, New, Quit and Update wait for the write and recheck edits. | Saving, poll_saves and the repeated_save test. Exercise actual Quit on a slow volume separately. |
| Autosave | A failed write no longer says Autosaved or suppresses retries until another edit. Pixel writes flush before recovery is recorded. | App autosave. Inject a failing disk in a disposable profile before release. |
| Multiple recoveries | Newest first, with folder, age and scene details. Recover one, defer the others or explicitly delete one. Preserve older records without timestamps. | Recovery::pending_with_times, recovery_round_trip. |
| Media | Recovery restores the project's media lookup. Save As prioritizes its own media. | imported_media_is_copied_into_the_project_and_found_again removes the cache and resaves the recovered project. |
| Backup retention | Only generated timestamp filenames participate in rotation. A failed copy skips pruning. Serialization borrows the existing snapshot, avoiding a second full scene clone. | symphony-io, keeps_five_backups and round-trip tests. |
| Project naming | New and Save As share validation. Correcting a name or folder dismisses stale errors. The replacement prompt shows the destination. | save_dialog and welcome tests. |
| Onion skin and Light Table | Zero hides that side. Alignment chooses the available side, respects range changes and preserves the initial Escape snapshot when invoked twice. Invisible paint boundaries stay hidden. The scan stops at the end of occupied column storage. | session, camera, onion_zero and onion_alignment tests. |
| Colour sampling | Pick the front visible art layer in the selected drawing. Skip hidden art, invisible strokes and fully transparent swatches. Sampling a locked layer does not edit it. | Dropper UI test. This picks swatch identity, not final composited pixel colour. |
| Selection and erase | Locked layers reject destructive selection commands, reduction, new drawings and creation of Colour Art. Erase All skips locked targets and avoids sorting drawing names. Empty Copy preserves the clipboard. | locked_art, erase_all_layers and erase_all_frames UI tests. Linked drawings still share content. |

## Follow-up · previous versions and compact workspaces

- **1 and 21 implemented.** Open previous version is in File and Search. Backup selection reads only file metadata until Open copy. A restored copy has no save destination and retains its source media lookup through crash recovery. Welcome adds only enough folder names to distinguish duplicate recent shots.
- **7 partly implemented.** Only a complete backup is renamed into the selectable list. A disk failure warning and failure injection still need work.
- **19 and 20 partly implemented.** The paired properties tabs use short labels in narrow docks, with full names on hover. The bottom toolbar groups the three partial resets. The Fit action stays directly accessible. Check other tab arrangements, large text, keyboard cycling and the top bar separately.
- Captured macOS screenshots of the compact and wide workspace, Search, the previous saves picker and recovery. The compact workspace is 1024 × 640. The wide capture uses 1440 × 680 at 18% camera zoom.

## Review backlog, in artist impact order

These are proposed improvements and test cases. Verify each against the
current branch before implementation. Preserve existing action IDs,
shortcuts, theme and workspace locations.

### 1. Protect finished work

1. **Restore an older save.** The manual currently asks artists to replace JSON by hand. Offer File → Open Previous Version… and Search. Open a chosen backup as an unsaved copy with media resolved against the source project. Cancel must leave the original byte-identical.
2. **Check missing media before Save As.** The media loop skips unavailable sources. List missing image and sound names, offer Locate and keep unresolved references intact. Test a disconnected drive and a cache-only project.
3. **Distinguish shared artwork from layer locks.** A linked drawing can have several exposures. Before editing a shared source, identify the other affected uses in drawing properties. Offer Make Independent as one undoable operation. Decide explicitly how locked linked instances should behave.
4. **Make failure recovery testable.** Inject file operations for save, autosave and open. Fail during each phase, including after the scene write and before the manifest write. Verify previous data, retry, pending close and recovery state.
5. **Measure recovery cadence.** E7.5 also asks for a 50-command trigger. Count sealed gestures rather than pen samples. Test a 60-stroke burst and one continuous drag separately. Avoid repeated snapshots during a gesture.
6. **Check recovery content before committing.** Load a small preview on demand for similarly named untitled scenes. Avoid rendering every candidate at launch. Make a read failure local to that item.
7. **Stress backup rollover.** Interrupt a backup copy before completion. Publish only completed backup files and surface a nonblocking warning when rotation cannot run.
8. **Keep undo honest.** Test save → undo → redo and undo → new edit across History, Edit and Search. Track the saved history position separately from the cache invalidation version if returning to identical saved content still prompts.

### 2. Shorten repeated drawing tasks

9. **Validate large selections once per change.** Session::validate_selection scans the drawing for every selected ID. Benchmark 100, 1,000 and 10,000 strokes. Compare a membership index and invalidate on drawing or selection change. Preserve selected order.
10. **Keep linked paint intact.** Move a closed line, reduce points, cut it, undo and reopen. Verify fill contours, colour IDs, tip settings and texture. When a cut opens a boundary, report which linked zone detached.
11. **Make cutter scope explicit.** Its current one-shot return to Select should be reflected immediately by the toolbar, cursor and Tool Properties. Cancel, empty cut and locked targets deserve separate tests before changing repeat behaviour.
12. **Test real stroke endings.** Replay the same pen trace at multiple event rates. Compare release position, short taps, rapid pressure changes and eraser-end switching. Repeat with stabilization and temporary tool holds.
13. **Check pickup tolerance.** Test narrow lines over large fills at 25%, 100% and 400%. Distinguish a direct fill hit from nearby line tolerance and verify stylus accuracy before changing it.
14. **Preview palette impact.** At replacement time show how many distinct drawings use the swatch. Count held exposures once. Verify one Undo restores every use and the palette order.
15. **Clarify protected colours.** List exactly which operations protection covers in the existing tooltip. Test repaint, erasure, selected fills, palette replacement and lock overrides separately before expanding scope.
16. **Compare rough and clean poses.** Test sketch visibility across Drawing, Camera, Light Table, onions and export. Keep the artist's export choice independent from temporary canvas visibility.
17. **Reduce navigation surprises.** Test zoom around the pointer after mirror, rotation, resize and dock movement. The same scene point should remain under the pen. Verify reset actions individually and together.
18. **Give alignment a useful fallback.** When neither direction has an exposed neighbour, explain why alignment cannot show anything. Preserve preconfigured counts. Test held drawings, gaps and the first and final pose.

### 3. Preserve orientation across panels

19. **Keep the active tab legible.** In the compact Default capture, Node Properties ends mid-word. Test reveal-on-activation, keyboard cycling and tab scrolling at 1024 and 1280 widths and 125% scaling. Keep inactive tabs in their existing order.
20. **Keep the canvas reachable on narrow docks.** Test the top row with alignment active and the bottom row with all resets. Give overflow actions an existing menu route before reducing any hit area.
21. **Make same-name scenes distinguishable.** Recent projects currently show only the immediate parent. Add the shortest unique path suffix for collisions and test two shots in identically named sequence folders.
22. **Keep panel recovery local.** After moving a floating panel to a second display, unplug it and reopen. Clamp only unreachable windows. Keep saved arrangements for the original monitor setup.
23. **Verify action parity.** Run a table-driven test for menu, shortcut and Search on a locked layer, while entering text and in the still Drawing workspace. A disabled operation must never mutate through a different route.
24. **Tie bookmarks to the artist's selection.** New bookmarks currently start and end at the playhead. Seed a range from explicitly selected frames, otherwise retain the single-frame default. Confirm names, notes and undo after retiming.
25. **Keep folded context.** Reveal a drawing from a different panel through nested folded ancestors. Expand only its path, avoid scrolling an already visible row, and preserve unrelated folds.
26. **Check timing equivalence.** Edit an exposure in the Timeline and undo from the Xsheet, then reverse the route. Include frame one, a long hold, reused drawings, locked columns and scene end. Coordinate with the Timeline owner.
27. **Keep keyboard focus predictable.** Test Escape while a text field, popup and canvas gesture coexist. Only the topmost active interaction should cancel. Returning to the canvas must not replay the last keystroke.
28. **Check reduced motion end to end.** Disable interface effects while a tab or search result animates. Verify immediate final positions without changing hit targets or artwork playback.

## Approved style decisions

- Compact tabs use **Tool** and **Node** when docked together in a narrow pane. Keep the full titles when the Node editor shares that tab strip.
- A **Reset** menu beside zoom groups the individual actions. Fit stays in its original position.
- Project dialogs use denser glass for readability over artwork. The existing rim, corner radius and spacing are unchanged.

## Criteria for work already in progress

These are future checks only. Keep ownership with the relevant plan.

- [Lighting](../plans/lighting.md) — test one painted volume across three poses and a moving light. Local corrections survive relighting, undo and reopening. Preview and export agree on occlusion.
- [Chart-guided in-betweening](../plans/chart-guided-inbetweening.md) — keep drawn corrections on regeneration. Uncertain correspondence remains reviewable. A plain drawing remains editable without its guide.
- [Production](../plans/production-workflow.md) — open a source shot from a sequence, return to the same clip and time, and reuse a valid higher-quality preview. A missing source must never replace the last good render.
- [Layers](../plans/layers-view.md) — round-trip a shared branch between graph and layer representations. Reach every connection without duplicating execution or changing stacking order.
