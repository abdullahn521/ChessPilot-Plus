# Galaxy S24+ test guide: Human GM preview

This source checkpoint is not a release. Do not replace or uninstall your existing PlyNova 2.0.5. The ARM64 preview must have package ID `io.github.abdullahn521.chesspilotplus.humangmpreview`; the current installed app uses a different ID. Do not install a candidate until its build, package and signature have been checked. The preview contains no Maia or Gemma weights and does not include a test chessboard.

## Test without model files

1. Open **Engine → Human GM**, accept the disclosure, and choose **Review a position without Maia**. In move history enter `e2e4 e7e5`. White should be to move.
2. Ask **What was the last move?** and **What should White look at now?** Confirm that the response uses the current position. Enter and confirm `g1f3` and ask again. The answer must use the latest position. Tap **Grade confirmed move with Stockfish** in review. A grade must show the source, exact search depth, and both legal lines, or explicitly say that Stockfish did not produce enough evidence. No result is better than a guessed grade.
3. Enter an illegal or duplicate move, such as `g1f3` again. It must not advance the confirmed move history. Press **Stop Human GM** and start a fresh review. Old answers and pending choices must be gone; Standard Chess settings must be unchanged.
4. Open the knight-fork Recovery Challenge. Confirm `d5f6` and inspect the explanation. In the second challenge, test `e1e8`. An alternative legal try may receive a hint but must not be called illegal. Practice attempts must not change the normal game ledger.
5. Tap **Read answer aloud**, then **Stop voice**. Tap **Dictate question** explicitly and review the draft; it must not automatically submit. If Android has no on-device service or voice, report the actual error and keep using text. Check with larger text and in landscape.

## Model test (only with authorised private assets)

The Android file picker checks the exact length and SHA-256 of both approved imports, then stores the selected graph in application-private no-backup storage. Do not download a random conversion. Do not share a private graph or attach it to diagnostics. The [pinned source and conversion reference](../tool/maia/README.md) documents the official reference and exact graph format. Public model redistribution remains blocked pending clarified weight terms. The Gemma candidate is not enabled in this build.

With the selected model, start an explicitly disclosed sparring ledger. Use a trusted starting FEN and any real moves. Provide actual time remaining for Maia. A suggestion must stay unconfirmed until the exact played move is entered. Confirm it once, then confirm the opponent's legal reply and request the next move. Stop, start a new session or change sides, and verify that no old prediction or answer appears. Confirm the UI identifies the model rather than claiming a ratings result.

## Keep recognition evidence separate

Screen sharing and consecutive overlay moves are the distinct recognition release gate. In a disclosed permitted computer-opponent target, record:
- the consent screen, the initial board and orientation, then at least three consecutive confirmed plies without returning to the dashboard;
- both orientations and a known midgame or endgame position with reliable history;
- any failure's exact build, phone build, last successful move, and the visible error. Use the existing **Share logs** control if appropriate. Remove account names or unrelated board content from shares.

The match ledger is a separate preview, not production overlay automation. Do not transfer any of its passing checks to the overlay or report rendering/battery/thermal figures until measured on the actual device.


### Live Coach arrow

In the same verified practice target, open the existing arrow. The preview should show **Live Coach** and a plain-English description of the last confirmed position. When a current Stockfish search exists, the suggested move must be explicitly labelled and must not appear in confirmed moves until it was actually played. Scroll to **Show tactics**, **Why this move?**, **Check another move**, and **Read this aloud**. Switch to the existing engine statistics using the diamond button. On board changes, input in flight, closing the panel, leaving the verified target or stopping capture, old suggestions and speech must clear. No feature should auto-submit a test move. With Auto paused, use **Check another move → Check first legal move → Grade this move**. Verify that an exact grade or a clear “not enough evidence” message appears. Close the panel or change position during grading; the old grade must not appear.
