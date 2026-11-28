# MacMouse

A lightweight, native macOS mouse configuration, gaming button remapping, sensor control, 360° interactive 3D button tester, and MacBook Trackpad utility written in **Rust**, crafted in Apple's **Liquid Glass** and **Frosted Glass** design languages.

MacMouse connects directly to documented public macOS frameworks (`IOKit`, `CoreGraphics`, `CoreFoundation`, `ApplicationServices`, `ServiceManagement`, and `AppKit`) to give every external mouse — Standard, Gaming, or Apple Magic Mouse — independent scroll control, per-device profiles, custom keyboard shortcuts, DPI & polling-rate tuning, and automatic **MacBook Trackpad scroll isolation** without bloating your Mac with Electron or vendor driver suites.

> **Part of the Mac Utility Suite by [`skyjuice`](https://github.com/skyjuice)** — engineered to run seamlessly alongside **[MacBar](https://github.com/skyjuice/MacBar)** (floating Liquid Glass developer HUD) and upcoming **MacKeys** (native macOS keyboard utility).

---

## Screenshots

<p align="center">
  <strong>Interactive 360° 3D Mouse Model &amp; Observational Button Tester (Dark Liquid Glass)</strong><br/><br/>
  <img src="docs/screenshots/buttons-3d-dark.png" alt="MacMouse 360-degree 3D Mouse and Button Tester in Dark Liquid Glass" width="840" />
</p>

| Point &amp; Click · Sensor Engine (Light Liquid Glass) | MacBook Trackpad &amp; Scroll Isolation | Settings · Frosted Glass &amp; Menu Bar Mode |
| :---: | :---: | :---: |
| <img src="docs/screenshots/pointer-sensor-light.png" alt="MacMouse Point and Click with Sensor Engine and live 1000 Hz polling sparkline" width="290" /> | <img src="docs/screenshots/trackpad-dark.png" alt="MacMouse MacBook Trackpad and automatic scroll isolation" width="290" /> | <img src="docs/screenshots/settings-frosted.png" alt="MacMouse Settings in Frosted Glass with Menu Bar mode and Launch at Login" width="290" /> |

---

## What It Is

MacMouse is a compact ~3.4 MB native Rust macOS utility designed for power users, gamers, and developers who switch between external mice and a MacBook Trackpad:

- **Native macOS Glass Themes**: Real AppKit behind-window `NSVisualEffectView` vibrancy with both **Liquid Glass** and **Frosted Glass** themes, **Auto / Light / Dark** appearance, and a live **Glass Opacity** slider (`15%–100%`).
- **Automatic Per-Device Detection (Zero Startup TCC Prompts)**: Live USB & Bluetooth hotplug via IOKit Registry (`IOHIDDevice`) detects button counts, horizontal scroll wheels (AC Pan), and USB report intervals with zero unsolicited privacy prompts on launch. Profiles save independently per stable device identity.
- **Interactive 360° 3D Mouse Model & Observational Button Tester**:
  - Dynamically adapts to your mouse's detected buttons and active `2` / `6` / `12` side-button layout, with **drag-to-orbit 360°** free rotation, `3/4` · `Side` · `Front` · `Top` presets, and `⟲` / `⟳` controls.
  - Strictly observational while open (all mapped actions automatically pause so you can test and calibrate safely) and never guesses physical positions for uncalibrated extra buttons.
- **Programmable Side Buttons & Wheel Click (Presets + Custom Key Recorder)**:
  - Assign **Back (`⌘[`)**, **Forward (`⌘]`)**, **Middle click**, **Copy (`⌘C`)**, **Paste (`⌘V`)**, **Cut (`⌘X`)**, **Undo (`⌘Z`)**, **Screenshot (`⌘⇧4`)**, **Spotlight (`⌘Space`)**, **Cycle DPI levels**, **Disabled**, or **Custom shortcut** (record any key combo with `⌘` / `⇧` / `⌥` / `⌃` right in-app).
  - Manual one-click hardware calibration maps any raw HID button code (`0x09:N`) to any side slot or wheel click.
- **macOS Sensor Engine & Live Polling Rate Monitor**:
  - Instant DPI preset stages (`400 / 800 / 1600 / 3200 DPI`) + fine DPI slider (`200–6400 DPI`) + physical base DPI calibration kept independent from macOS Tracking Speed, plus native macOS 14+ linear acceleration toggle (`HIDUseLinearScalingMouseAcceleration`).
  - Reads your mouse's real USB `ReportInterval` ceiling, measures live Hz/ms via an interactive sparkline monitor (`PointerEvent.getCoalescedEvents()`), and supports software polling-rate pacing without losing cursor travel.
- **MacBook Finger Trackpad Support & Scroll Isolation (`⌘5`)**:
  - **Keep MacBook Trackpad scrolling untouched (Default ON)**: Detects continuous two-finger Trackpad & Magic Trackpad scroll streams (`kCGScrollWheelEventIsContinuous == 1`) inside `CGEventTap` so your MacBook Trackpad keeps native macOS Natural Scrolling & momentum while your external mouse wheel uses independent direction, speed, or axis swap.
  - Zero-TCC built-in Trackpad / Magic Trackpad detection, **Tap to click**, **Two-finger secondary click**, **Trackpad tracking speed** (separate from mouse speed), direct **Open Trackpad Settings** link, and **Ignore built-in trackpad** reflection linking to Accessibility → Pointer Control.
- **Menu Bar Background Mode & Native `SMAppService` Launch at Login**:
  - Closing the window (`×` or `⌘W`) hides MacMouse cleanly into the macOS Menu Bar so live button remapping, custom shortcuts, and mouse/trackpad scroll isolation keep working seamlessly.
  - Registers **Launch at Login** via Apple's native macOS 13+ `SMAppService.mainApp` (showing MacMouse's crisp Liquid Glass app icon in System Settings → Login Items) with single-instance wakeup protection.

---

## Requirements

- **macOS 13.0 Ventura or newer** (Apple Silicon or Intel; native linear pointer acceleration toggle applies on **macOS 14.0 Sonoma+**)
- **Rust toolchain** (`cargo` / `rustc`) and Xcode Command Line Tools (only if building from source)

---

## Installation

### Option 1: Download & Double-Click Install from GitHub Releases (Easiest)

Download the latest release from **[GitHub Releases](https://github.com/skyjuice/MacMouse/releases/latest)**:

- **Double-Click Installer (`.pkg`)** — Download `MacMouse-v*-universal.pkg`, double-click to install directly into `/Applications/MacMouse.app` (launches automatically when finished).
- **Drag-to-Applications (`.dmg`)** — Download `MacMouse-v*-universal.dmg`, double-click to open, and drag **MacMouse** into **Applications**.
- Once open, verify **Keep running in Menu Bar** and **Launch at Login** in **Settings (`⌘7`)** (or from the Menu Bar icon) so your mappings and scroll transforms stay active across window closes and Mac restarts.

> **First-Launch macOS Gatekeeper Note**: Because open-source builds are ad-hoc signed rather than notarized with a paid Apple Developer ID:
> - **For `.pkg`**: Right-click (Control-click) the `.pkg` → **Open** → **Open**.
> - **For `.dmg` / `.app`**: If macOS blocks the first launch, open **System Settings → Privacy & Security → Open Anyway**, or run once in Terminal:
>   ```bash
>   xattr -cr /Applications/MacMouse.app
>   ```

### Option 2: Build & Install from Source (with Launch at Login)

```bash
git clone https://github.com/skyjuice/MacMouse.git
cd MacMouse
./scripts/install.sh
```

This builds the optimized release binary, renders the Liquid Glass `AppIcon.icns` via Apple's `iconutil`, bundles and signs `MacMouse.app`, installs it to `/Applications/MacMouse.app`, registers **Launch at Login**, and starts MacMouse immediately.

### Option 3: Build Local `.dmg` / `.pkg` Installers

```bash
./scripts/build_dmg.sh   # Creates MacMouse.dmg
./scripts/build_pkg.sh   # Creates MacMouse-v0.1.0-<arch>.pkg
```

### Option 4: Run Directly from Source

```bash
cargo run --release
```

### Uninstall

```bash
./scripts/uninstall.sh
```

Stops MacMouse, disables and removes any legacy LaunchAgent, clears caches, and deletes `/Applications/MacMouse.app`. Your per-device profiles remain safely in `~/Library/Application Support/MacMouse/settings.json` unless you delete that directory manually.

---

## How to Use It

| Control / Shortcut | Behavior |
| --- | --- |
| **`⌘1` – `⌘7`** | Switch sections: **Point & Click**, **Scrolling**, **Gestures**, **Buttons**, **Trackpad**, **Accessibility**, **Settings** |
| **Drag 3D mouse** | Free-orbit 360° rotation in the Button Tester (`Double-click` or `Reset` returns to preset) |
| **`Record key…`** | Select **Custom shortcut** on any side button or wheel click and press any key combo (`Esc` cancels) |
| **`Calibrate`** | Click on any button card and press the physical button to bind its raw HID code (`Esc` cancels) |
| **`Keep Trackpad untouched`** | Isolates continuous MacBook Trackpad two-finger scrolling from external mouse wheel transforms (`⌘2` / `⌘5`) |
| **`⌘⇧0`** (in-app) / **`⌘⌥⇧⌫`** (global) | Instant **Emergency Bypass** — passes all mouse buttons & scrolls through unmodified |
| **`⌘⇧R`** | Restores safe default button mappings and disables active remapping for the active device |
| **`⌘W`** or **`×`** | Hides MacMouse to the Menu Bar while keeping live remapping & scroll transforms active |
| **`⌘Q` / `Alt+Q`** | Quits MacMouse cleanly (or use Menu Bar icon → **Quit MacMouse**) |
| **Menu Bar tray icon** | Open MacMouse, Cycle DPI Stage, Pause/Resume Remapping, toggle Menu Bar Mode, toggle Launch at Login, or Quit |

Settings are persisted atomically to `~/Library/Application Support/MacMouse/settings.json`.

---

## Privacy & Permissions

MacMouse is **100% local and private** — it makes zero network requests, collects zero telemetry, and checks permissions silently at startup without prompting:

- **No permission required**: Device detection, hotplug, standard macOS pointer/scroll/trackpad preferences, live polling monitor, and in-window button testing.
- **Input Monitoring (optional)**: Requested only when you click **Allow raw HID…** in the Button Tester to read raw USB HID codes (`HID 0x09:0xNN`) for extra gaming buttons.
- **Accessibility (on demand)**: Requested only when you turn on **Enable live button remapping**, **Live independent axis transform**, or software polling-rate step-down.

See [docs/CAPABILITY_MATRIX.md](docs/CAPABILITY_MATRIX.md) for the complete control-by-control capability matrix, macOS API breakdown, and real-hardware verification status.

---

## Architecture

```text
MacMouse/
├── src/
│   ├── main.rs                 # CLI flags (--background, --enable-autostart, --probe, --smoke-window)
│   ├── controller.rs           # Central state machine, per-device profiles, Trackpad & IPC command handler
│   ├── model.rs                # Device identities, capabilities, shortcuts, Trackpad & AppConfig models
│   ├── scroll.rs               # Pure deterministic scroll transform + Trackpad continuous-scroll isolation
│   ├── mapping.rs              # Button action resolver, custom shortcuts, calibration & observational guard
│   ├── sensor.rs               # macOS Sensor Engine DPI math & motion-preserving polling-rate pacer
│   ├── storage.rs              # Atomic JSON persistence (~/Library/Application Support/MacMouse/settings.json)
│   ├── ui/
│   │   ├── mod.rs              # Native AppKit window, NSVisualEffectView, Menu Bar tray, single-instance socket
│   │   └── index.html          # Embedded Liquid/Frosted Glass UI + 360° parametric 3D mouse renderer
│   └── macos/
│       ├── hid.rs              # Zero-TCC IOKit mouse & MacBook Trackpad detection + opt-in raw HID listener
│       ├── event_tap.rs        # Active CGEventTap (button remapping, custom shortcuts, isolated scroll transforms)
│       ├── settings.rs         # Documented IOHIDServiceClient & CFPreferences mouse/trackpad reader & writer
│       ├── sensor.rs           # IOKit USB ReportInterval & pointer resolution telemetry
│       ├── autostart.rs        # Native macOS 13+ SMAppService.mainApp Launch at Login + LaunchAgent fallback
│       └── permissions.rs      # Silent TCC preflight & System Settings deep links
├── tests/                      # Unit & integration tests (scroll isolation, remapping, sensor, persistence)
├── docs/CAPABILITY_MATRIX.md   # Full API & hardware verification matrix
└── scripts/
    ├── bundle_app.sh           # Builds signed MacMouse.app with native iconutil Liquid Glass AppIcon.icns
    ├── install.sh              # Installs to /Applications and enables Launch at Login
    ├── uninstall.sh            # Cleanly removes app, LaunchAgent, and caches
    ├── build_dmg.sh            # Packages MacMouse.dmg drag-to-Applications disk image
    └── build_pkg.sh            # Packages MacMouse.pkg double-click macOS installer
```

---

## Compatible Companion Apps (Mac Utility Suite)

MacMouse is designed by the same developer ([`skyjuice`](https://github.com/skyjuice)) to work harmoniously alongside its sibling native Rust macOS apps — sharing the same **Liquid Glass & Frosted Glass** aesthetic, zero-Electron ~3 MB footprint, Menu Bar background mode, and native `SMAppService` Launch at Login:

| App | Purpose | Status |
| --- | --- | --- |
| **[MacBar](https://github.com/skyjuice/MacBar)** | Native floating Liquid Glass developer system monitor & dev-ports HUD for the macOS top bar | Available (`v0.2.1`) |
| **[MacMouse](https://github.com/skyjuice/MacMouse)** | Native mouse configuration, 360° 3D button tester, custom shortcuts, DPI/polling control & MacBook Trackpad isolation | Available (`v0.1.0`) |
| **MacKeys** | Native macOS keyboard remapping, layers, and shortcut productivity companion | Coming soon |

All apps in the suite run completely independently with isolated config files, separate bundle identifiers, and compatible Menu Bar icons so you can run them together with zero conflicts.

---

## Open Source License & Disclaimer

MacMouse is free, open-source software released under the **MIT License** — see [LICENSE](LICENSE) for full terms.

### Disclaimer

- **Provided "AS IS"**: This software is provided *"as is"*, without warranty of any kind, express or implied, including but not limited to merchantability, fitness for a particular purpose, or non-infringement. Use it at your own risk.
- **No Affiliation with Apple**: *Apple*, *macOS*, *Mac*, *MacBook*, *Magic Mouse*, *Magic Trackpad*, and *Liquid Glass* are trademarks of Apple Inc. MacMouse is an independent, community-built open-source project and is not affiliated with, endorsed by, or sponsored by Apple Inc.
- **Documented Public APIs & Hardware Safety**: MacMouse relies solely on documented public macOS APIs (`IOKit`, `CoreGraphics`, `CFPreferences`, `ServiceManagement`) and never performs unverified vendor mouse firmware EEPROM writes. Live button remapping and scroll transforms include instant keyboard recovery (`⌘⇧0`, `⌘⌥⇧⌫`, `⌘⇧R`).
- **Contributions**: Issues, hardware reports (especially MacBook Trackpad, Magic Mouse, and 6-/12-button MMO mice), and pull requests are welcome!
