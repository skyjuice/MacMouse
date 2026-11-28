# MacMouse Capability Matrix

MacMouse uses **documented public macOS APIs** (`IOKit` registry & HID Event System, `CoreGraphics` event taps, `CFPreferences`, `AppKit`, `HIServices` Accessibility trust checks, and `x-apple.systempreferences` deep links). It does **not** reverse-engineer proprietary vendor HID protocols in v1, and every unsupported, System-Settings-only, or simulated control is labeled explicitly in the UI.

## 1. Control Support by Device Class

| Section | Control | Magic Mouse | Standard Mouse | Gaming Mouse | Scope | macOS Mechanism / Notes |
| --- | --- | :---: | :---: | :---: | --- | --- |
| **Devices** | Connect / disconnect hotplug | Live | Live | Live | Per-device | IOKit Registry `IOServiceAddMatchingNotification` (`IOHIDDevice`); **no TCC prompt** |
| **Devices** | Per-device saved profile | Yes | Yes | Yes | Per-device | Keyed by `transport:vid:pid:sn:<serial>` or `transport:vid:pid:<model>` in `~/Library/Application Support/MacMouse/settings.json` |
| **Point & Click** | Tracking speed | Live | Live | Live | Per-device* + System-wide persistence | `IOHIDServiceClientSetProperty("HIDMouseAcceleration")` + `.GlobalPreferences` `com.apple.mouse.scaling`. Kept distinct from hardware DPI. |
| **Point & Click** | Pointer acceleration | Live (macOS 14+) | Live (macOS 14+) | Live (macOS 14+) | System-wide | `IOHIDEventSystemClientSetProperty("HIDUseLinearScalingMouseAcceleration")` + `com.apple.mouse.linear` |
| **Point & Click** | Sensor sensitivity (DPI presets & fine DPI) | N/A | N/A | **Live (`macOS Sensor Engine`)** | Per-device | Applies effective DPI presets (`400 / 800 / 1600 / 3200 DPI`) + custom `200–6400 DPI` + physical base DPI calibration via DriverKit linear scaling (`HIDMouseAcceleration`), kept distinct from Tracking speed. Direct vendor EEPROM writes remain off until verified to protect device firmware. |
| **Point & Click** | Polling rate (Hz) & Live Polling Monitor | N/A | N/A | **Live (`USB ceiling + software pacing`)** | Per-device | Reads real USB `ReportInterval` ceiling from IOKit (e.g. `1000 Hz` on `TODAK Dang Anum`), measures live Hz/ms via `PointerEvent.getCoalescedEvents()` sparkline, and supports software coalescing down to `500 / 250 / 125 Hz` without dropping movement deltas (Accessibility required when stepping below hardware ceiling). |
| **Point & Click** | Secondary click | Live | Live | Live | Per-device* + System-wide | `IOHIDServiceClientSetProperty("HIDPointerButtonMode")` (`0` Off, `1` Left, `2` Right) + Magic Mouse `MouseButtonMode` |
| **Point & Click** | Smart zoom | Saved + System Settings link | N/A | N/A | System-wide | `com.apple.AppleMultitouchMouse` / `com.apple.driver.AppleBluetoothMultitouch.mouse` (`MouseOneFingerDoubleTapGesture`) |
| **Scrolling** | Mouse scrolling (touch surface) | Saved + System Settings link | N/A | N/A | System-wide | `MouseVerticalScroll` / `MouseHorizontalScroll` |
| **Scrolling** | Natural scrolling | Saved + System Settings link | Saved + System Settings link | Saved + System Settings link | System-wide | `.GlobalPreferences` `com.apple.swipescrolldirection` + one-click link to System Settings → Mouse |
| **Scrolling** | Scroll speed | Live | Live | Live | Per-device* | `IOHIDServiceClientSetProperty("HIDMouseScrollAcceleration")` + `com.apple.scrollwheel.scaling` |
| **Scrolling** | Scroll inertia | Saved + System Settings link | N/A | N/A | System-wide | `MouseMomentumScroll` |
| **Scrolling** | Independent vertical/horizontal direction & speed + Swap axes | N/A | Live (opt-in Accessibility) | Live (opt-in Accessibility) | Per-device | Active `CGEventTapCreate` (`kCGEventScrollWheel`) transforming line, point, and fixed-point axis deltas |
| **Scrolling / Trackpad** | Keep MacBook Trackpad scrolling untouched | N/A | Live (default ON) | Live (default ON) | Per-device | Detects continuous two-finger Trackpad scroll events (`kCGScrollWheelEventIsContinuous == 1`) in `CGEventTap` and passes them through unmodified so MacBook Trackpad keeps native macOS Natural Scrolling & momentum while external mouse wheel scrolls independently |
| **Trackpad** | Built-in MacBook / Magic Trackpad detection | N/A | Live (zero TCC) | Live (zero TCC) | System-wide | IOKit Registry inspection (`IOHIDDevice` `Product` / `Built-In` / `ActuateDetents` / `Digitizer:TouchPad`) with zero TCC prompts |
| **Trackpad** | Tap to click, Two-finger secondary click, Trackpad tracking speed | N/A | Saved + Live HID (when attached) | Saved + Live HID (when attached) | System-wide | `com.apple.AppleMultitouchTrackpad` & `com.apple.driver.AppleBluetoothMultitouch.trackpad` (`Clicking`, `TrackpadRightClick`), `.GlobalPreferences` (`com.apple.mouse.tapBehavior`, `com.apple.trackpad.scaling`), `HIDTrackpadAcceleration`, + direct link to **System Settings → Trackpad** |
| **Gestures** | Swipe between pages / Full-screen apps / Mission Control | Saved + System Settings link | N/A (Notice shown) | N/A (Notice shown) | System-wide | `com.apple.AppleMultitouchMouse`, `AppleEnableMouseSwipeNavigateWithScrolls` + direct System Settings → Mouse button |
| **Buttons** | 2 / 6 / 12 side-button layouts + Wheel click | N/A | Available if ≥3 buttons | Live (opt-in Accessibility) | Per-device & per-layout | Active `CGEventTapCreate` (`kCGEventOtherMouseDown/Up/Dragged`); actions: `Back` (`⌘[`), `Forward` (`⌘]`), `Middle click`, `Disabled`. `Cycle DPI levels` disabled unless model supports hardware DPI. |
| **Buttons** | Manual button calibration | N/A | Supported | Supported | Per-device | Captures physical HID button usage (`0x09:N`) and binds to any side/wheel slot; rejects primary/secondary clicks. |
| **Buttons** | Interactive 3D Button Tester | N/A | Observational | Observational | Observational only | Always pauses mapped actions while open; works locally in-window with zero TCC permissions, or with Raw HID (`IOHIDManager`) when Input Monitoring is granted. Never guesses physical position for uncalibrated codes. |
| **Accessibility** | Double-click speed | Live | Live | Live | System-wide | `HIDClickTime` + `com.apple.mouse.doubleClickThreshold` (read via `IOHIDServiceClient` / `NSEvent.doubleClickInterval`) |
| **Accessibility** | Spring-loading & delay | Live | Live | Live | System-wide | `.GlobalPreferences` `com.apple.springing.enabled` & `com.apple.springing.delay` |
| **Accessibility** | Ignore built-in trackpad, Mouse Keys, Delay/Speed, Alternate pointer actions, Head pointer | System Settings | System Settings | System Settings | System Settings only | TCC-protected macOS assistive settings; reflected read-only where public (`USBMouseStopsTrackpad`, `HIDMouseKeysOn`) with direct button to **System Settings → Accessibility → Pointer Control**. |

\* macOS accepts `IOHIDServiceClientSetProperty` per matching HID mouse service while `.GlobalPreferences` mirrors the value system-wide for persistence across reboots.

## 2. Permission & Privacy Boundary Matrix

| Permission | macOS TCC Service | Checked Without Prompt | Requested Only When… | Graceful Degradation When Denied / Revoked |
| --- | --- | --- | --- | --- |
| **None** | — | Always | Device enumeration, hotplug detection, reading/writing standard HID & CFPreferences settings, local in-window button testing | Full core functionality works without any privacy prompt on launch. |
| **Input Monitoring** | `kTCCServiceListenEvent` | `IOHIDCheckAccess(kIOHIDRequestTypeListenEvent)` / `CGPreflightListenEventAccess()` | User clicks **Enable raw HID monitoring** in the Button Tester | Tester continues working in **Local window observation mode** for buttons routed to the window; shows link to **System Settings → Privacy & Security → Input Monitoring**. |
| **Accessibility** | `kTCCServiceAccessibility` | `AXIsProcessTrusted()` | User enables **Live button remapping** or **Live independent axis transform**, or clicks **Request Accessibility** | Mappings and scroll settings are still saved per device; live event tap stays cleanly stopped with a banner linking to **System Settings → Privacy & Security → Accessibility** and a **Re-check** button. |

## 3. Hardware Verification Status

| Feature / Device | Verification Status | Notes |
| --- | --- | --- |
| Real USB multi-button mouse detection (`TODAK Dang Anum`, VID `0x0c45`, PID `0x769b`, 5 buttons + AC Pan horizontal wheel) | **Verified on real hardware** (`macOS 27.2.1`, Apple Silicon `arm64`) | Detected live via IOKit Registry with zero TCC prompts; exact 5 buttons & horizontal wheel discovered from HID descriptor. |
| Live macOS HID setting read & non-destructive write roundtrip (`HIDMouseAcceleration`, `HIDPointerButtonMode`, `HIDMouseScrollAcceleration`, `NSEvent.doubleClickInterval`, `CFPreferences`) | **Verified on real hardware** (`macOS 27.2.1`, `arm64`) | Read live values, verified write + readback + restoration on connected USB mouse. |
| Native AppKit window + frosted `NSVisualEffectView` + transparent `WKWebView` launch & `.app` bundle | **Verified on real hardware** (`macOS 27.2.1`, `arm64`) | Built, signed, and smoke-launched cleanly on macOS. |
| Scroll transform engine, button mapping resolver, calibration, observational guard, emergency bypass, settings persistence | **Verified via automated Rust test suite** | Covered by integration tests in `tests/`. |
| Apple Magic Mouse Multi-Touch gestures, Smart zoom, Scroll inertia | **Needs device-specific testing** | No physical Magic Mouse attached to this test Mac; verified preference keys and simulated preview profile only. |
| 6- and 12-side-button MMO gaming mice (HID button usages 6–15+) | **Needs device-specific testing** | Calibration and uncalibrated readout verified in unit/integration tests; physical press verification requires a 6- or 12-button mouse with Input Monitoring granted. |
| Live `CGEventTap` active button remapping & live scroll interception | **Needs interactive TCC grant verification** | Automated test environment has Accessibility/Input Monitoring denied (graceful fallback verified); live end-to-end event interception requires granting Accessibility to `MacMouse.app` in System Settings. |
| MacBook Trackpad scroll isolation (`preserve_trackpad_scroll`) | **Verified via automated Rust test suite** | Verified `is_continuous == true` two-finger Trackpad deltas pass through 100% unmodified while discrete mouse wheel deltas (`is_continuous == false`) transform independently. |
| Built-in MacBook Trackpad / Magic Trackpad hardware preferences (`AppleMultitouchTrackpad`, `HIDTrackpadAcceleration`) | **Needs MacBook hardware verification** | Verified clean non-trackpad detection on Mac mini (`detected: false`) and persistence roundtrip; live Trackpad hardware read/write needs verification on a physical MacBook or Magic Trackpad. |
