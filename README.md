# DeskTuner

One Windows app for a Logitech MX Master 4 and a Keychron K2 HE. It talks to both devices directly, without Logi Options+ or Keychron Launcher, and sends nothing over the network.

## What it does

**MX Master 4** (Logi Bolt receiver or Bluetooth)

- Custom actions for the wheel click, back, forward, gesture, wheel mode and haptic pad buttons: shortcuts, media keys, clicks, opening an app, DPI presets, and gestures (hold and move)
- Pointer speed, ratchet or free-spin wheel, ratchet force, scroll direction
- Vibration strength, press force of the thumb pad, vibration patterns
- Battery level, switching between paired computers

**Keychron K2 HE** (USB cable needed to change settings; the keyboard then keeps them in wireless modes)

- Actuation point from 0.1 to 3.9 mm and rapid trigger, for the whole profile or key by key, with a live view of the key's travel
- Key assignments on the four layers, labelled in the PC's own keyboard language
- Opposing keys (SOCD), press-to-hold keys, three profiles
- Lighting, calibration, backup and restore

## Use

Download [`dist/DeskTuner.exe`](dist/DeskTuner.exe) (Windows 10 or 11, 64-bit) and run it; there is nothing to install. It is not signed, so Windows may show a SmartScreen warning. Quit Logi Options+ first, because it changes the same mouse settings. Custom mouse buttons work while DeskTuner is running, including from the tray. If it is ever killed instead of quit, turn the mouse off and on to get the normal buttons back.

The first time it sees the keyboard, it saves the keyboard's original settings in `%APPDATA%\DeskTuner`. No keyboard change is made if that copy cannot be written.

| Option | Effect |
| --- | --- |
| `--minimized` | Start in the tray |
| `--demo` | Use simulated devices; settings are not saved |
| `--report FILE` | Write a read-only summary of both devices, without serial numbers |

Multi-step (DKS) and gamepad key actions are preserved but cannot be edited here. Neither firmware updates nor the haptic Actions Ring are included.

## Build

```
cargo build --release
cargo test
```

From Linux, add `--target x86_64-pc-windows-gnu` with MinGW-w64 installed. The tests run against simulated devices that answer the real protocols (`src/sim.rs`).

| File | Role |
| --- | --- |
| `src/hidpp.rs`, `src/mouse.rs` | Logitech HID++ 2.0, mouse settings and button actions |
| `src/k2he.rs`, `src/keyboard.rs` | VIA and Keychron analog commands, saving and backups |
| `src/ui/` | Interface |

Protocol references: [Solaar](https://github.com/pwr-Solaar/Solaar) and [Keychron's QMK firmware](https://github.com/Keychron/qmk_firmware/tree/hall_effect_playground).
