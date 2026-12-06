# Human GM Recovery Challenge

## Scope and disclosure

These are two original, deliberately disadvantaged positions for a separately
selected practice exercise. They are not opening-book entries, bad moves added
to normal games, or a guarantee of recovering from an inferior game. Each uses
standard chess with White to move. Show the label **Recovery Challenge** and the
material disadvantage before starting; do not automatically switch regular
Human GM games into a challenge.

- **Trade the queen for a draw** (`knight-fork-to-draw`): White has only a
  knight against a queen. After **Nf6+**, Black must play one of **Kd8, Ke7,
  Kf7, Kf8**. White can then play **Nxh7** against every reply. Bare kings and
  one knight are an immediate draw by insufficient material. Black’s starting
  mistake is the placement of the king and queen where one knight can fork
  both, not a bad move the app inserts.
- **Spot the back-rank counterattack** (`back-rank-counterplay`): White is
  down a queen and three pawns against a rook, but Black’s pawns box in the
  king. **Re8#** controls the eighth rank, and the queen cannot take the rook or
  block the check. The defensive weakness is Black’s lack of an escape square.

The Rust core exposes selections and exact-start-position move feedback. It
never submits a move, calls an engine, changes a normal game, or misclassifies
a legal but nonfeatured move as an independently rated mistake. The UI may give
the hint after a different legal move and offer the explanation after the
featured move or explicit reveal. Android UI, conversation wiring, measured
completion rates and physical-device acceptance remain outstanding.

## Independent validation

Executed on Linux x86-64 with the official **Stockfish 18 x86-64 AVX2**
binary (SHA-256
`6b087694916228c905a5e14db74cca8c7e5643602226af1fa5d42353c455b9f9`),
one thread, 32 MiB hash, depth 16, and a fresh game/hash for each individually
constrained root candidate. Python-chess 1.11.2 independently checked the legal
moves and terminal outcome.

| Exercise | Root candidates | Featured score | Best alternative | Board-rule outcome |
|---|---:|---|---|---|
| Trade the queen for a draw | 10 | Nf6+, +7 cp | Nf4, −497 cp | All four replies admit Nxh7 and insufficient material |
| Spot the back-rank counterattack | 14 | Re8#, mate in 1 | Rb1, −654 cp | Mate immediately; remaining alternatives had negative scores |

The centipawn values are search outputs at a fixed depth, not mathematical
outcomes. For the drawn line the exact rules, not the +7 cp estimate, establish
the draw. These tests do not measure Maia skill or the probability of finding
recovery in other positions.

Reproduce against the [pinned official Stockfish release](https://github.com/official-stockfish/Stockfish/releases/tag/sf_18):

```sh
python -m pip install 'python-chess==1.999'
python tool/verify_recovery_challenges.py /path/to/stockfish-ubuntu-x86-64-avx2 --depth 16
cargo test --locked --manifest-path native/Cargo.toml -p chesspilot-runtime --lib human_gm::recovery
```

The verifier reads the exact Rust fixture positions and emits each candidate
score, PV and defensive reply count. The Rust tests also check exact position
binding, legality, all replies to the fork and checkmate for the second exercise.
