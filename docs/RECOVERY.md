# PlyNova 2.0.2 recovery checkpoint

Baseline is `c2c339b`, the documented 2.0.1 candidate. Corrective work is on `plynova-v2-overlay-fix`. Preserve existing branches and archived APKs.

## Completed

- Inspected the current checkout and the previously approved corrective design.
- Confirmed baseline review findings. AndroidCapture reuses a frame for up to 500 ms, the recognition worker rejects equal timestamps, and only the invisible-board path incremented the miss count.
- Archived candidate APKs are present. No local Android emulator, KVM, or USB device is currently exposed.

## In progress

Reproduce the cached-frame path in a host test, then make recognition consume distinct Android frames and publish one bounded failure per scan. Next address session ownership, diagnostics, overlay, and release gates.

## Environment

The local Git proxy failed to connect on the first read attempt. Verify remote access independently. Clean only regenerateable build outputs to make room for tests and a new APK.
