# ChessPilot+ 1.0.0 for Android ARM64

This fork of ChessPilot 3.1.0 adds White/Black selection and New game to the
floating controls. A reset keeps the selected side by default and can run
between games while screen sharing stays active. A new game starts stopped.
If a move is in progress, tap Stop and wait for the operation to finish.
Use the ellipsis for game status, Minimise and Exit. The existing notification
also offers Stop and Exit.

## Install and try on a Galaxy S24+

1. Open the ARM64 APK and follow Android's normal installation prompts.
   ChessPilot+ installs alongside ChessPilot under its own package ID
   `io.github.abdullahn521.chesspilotplus`.
2. Open ChessPilot+, enable **ChessPilot+ touch control** in Accessibility,
   and approve the screen-sharing prompt.
3. In a local or engine-permitted game, use the floating controls. Try Stop
   and New game after the result, then switch the side and check that
   sharing remains active. Use Exit to end screen sharing.

A development-signed candidate is for compatibility checks and can be
updated in place only by an APK signed with the same key. If a future
publisher-signed APK has a different signing certificate, remove only
ChessPilot+ before installing it. Removing ChessPilot+ deletes this fork's
local settings and diagnostics. To roll back, exit sharing, uninstall
ChessPilot+ and reopen the original ChessPilot.

Samsung-specific overlay positioning, capture permissions, TalkBack and
long-running performance are pending physical-device acceptance.
See the [engineering audit](../CHESSPILOT_PLUS_AUDIT.md) for build evidence
and public release conditions.
