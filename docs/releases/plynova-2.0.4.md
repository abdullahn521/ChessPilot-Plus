# PlyNova 2.0.4 Galaxy S24+ test candidate

This candidate adds explicit review for a newly detected midgame. The
floating recovery control opens the PlyNova dashboard, where **Review
detected position** shows the observed squares in their displayed order.
Confirm only after comparing the preview with the practice board. Rust
checks that exact reviewed placement against fresh capture before allowing
play. If the pieces differ, cancel and scan a supported board theme.

The package ID remains `io.github.abdullahn521.chesspilotplus`. The version
code is 6. The [Galaxy S24+ checklist](plynova-2.0.3.md#galaxy-s24-acceptance)
still applies. Use version 2.0.4, code 6, and the package information below
in steps 2 and 3. In step 6, review every observed square before confirming.
Return any failure diagnostics privately.

The 2.0.2 rollback archive and the earlier 2.0.3 test candidate remain
available. Do not uninstall PlyNova or ChessPilot+ Legacy to resolve an
update error. Android normally blocks installing a lower version code.
See the [rollback instructions](plynova-2.0.3.md#rollback).

## Verified package

| Field | Value |
| --- | --- |
| File | `PlyNova-2.0.4-android-arm64.apk` |
| Source | `cb94b0b5e76811881b05677805fea10d4ab7a91b` |
| APK size | 193,621,068 bytes |
| SHA-256 | `132af43338d55b305331ce2854639e1608a69a0ed6f7478d8c5e175385daf5b6` |
| Signing certificate SHA-256 | `8e4a604c83bbf71f12de4b4fd40aa406ad37cf7fee4d910c4c694f9c332d7b1f` |

The APK signature, archive and native ABI checks passed. The certificate
matches V1 and the 2.0.1 through 2.0.3 archives. The APK includes ARM64
Flutter AOT, the Rust runtime, the same ONNX model and both signed Stockfish
payloads with their verified networks. ZIP and ELF alignment, services,
permissions and licence checks passed. The private download was verified
against the local SHA-256.

Galaxy S24+ acceptance remains pending. See the
[recognition test results](../RECOGNITION_TEST_RESULTS.md).
