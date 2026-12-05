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
