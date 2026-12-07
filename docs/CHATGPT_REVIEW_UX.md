# Independent review UX checkpoint

Base: f85cad1fcb6e0ffccfac6c33ca6525bf9928a952 (Dot Human GM branch).
Scope: completed-game and explicit review presentation only. No changes to the two
floating panels, capture, engine dispatch, live recommendations, Auto, recognition,
model weights, or signing.

## Changes
- Replace raw grade/variation text in the existing review screen with a compact,
  accessible assessment card.
- Keep the actual native grade, source, depth, and explanation visible.
- Collapse lengthy analysis lines by default.
- Suppress a confident grade when required metadata is missing.
- Add focused Flutter widget fixtures covering details, incomplete evidence and
  narrow layouts with larger text.

## Evidence status
Source change only. Flutter/Dart/Android tools are not available in the authoring
environment; widget tests have been written but not executed here.
Do not mark this checkpoint Android verified.

## Merge gate
Review against the latest Dot branch, resolve only actual conflicts, run Flutter
format/analyze/test and native regression tests on the combined revision. Verify
review readability on the Galaxy before ticking the relevant UI checklist items.
Keep existing install and recognition release blockers unchanged.
