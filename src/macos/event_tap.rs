//! Active macOS CoreGraphics event tap for gaming mouse button remapping,
//! live DPI stage cycling, software polling-rate pacing, and per-device scroll wheel transforms.
//!
//! Privacy & safety guarantees:
//! - Only starts when Accessibility (`AXIsProcessTrusted`) is explicitly granted.
//! - Never executes mapped actions while the Button Tester or Calibration panel is observing.
//! - Supports instant keyboard recovery (`Cmd+Option+Shift+Backspace` globally, plus app menu)
//!   that immediately engages `emergency_bypass` so a bad mapping can never trap the user.
//! - Tags synthesized events with `MACMOUSE_EVENT_MAGIC` to prevent re-interception loops.

use crate::macos::ffi;
use crate::macos::permissions;
use crate::mapping::{self, MappingDecision};
use crate::model::{AccessState, ButtonAction, ButtonProfile, ScrollSettings};
use crate::scroll::{self, ScrollDelta, ScrollTransformConfig};
use crate::sensor::{PacerDecision, PollingRatePacer};
use core_foundation::base::TCFType;
use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
use core_foundation_sys::base::CFRelease;
use core_foundation_sys::mach_port::{
    CFMachPortCreateRunLoopSource, CFMachPortInvalidate, CFMachPortRef,
};
use core_foundation_sys::runloop::CFRunLoopAddSource;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

/// Magic value stamped into `kCGEventSourceUserData` on synthesized events so our tap ignores them.
const MACMOUSE_EVENT_MAGIC: i64 = 0x4D4D_4F55_5345_0001;

// macOS virtual keycode (Carbon HIToolbox Events.h)
const KEYCODE_DELETE: u16 = 0x33; // Backspace/Delete for emergency keyboard recovery

/// Shared live configuration read safely inside the event tap callback.
#[derive(Debug, Clone)]
pub struct ActiveTapConfig {
    pub button_profile: ButtonProfile,
    pub scroll_settings: ScrollSettings,
    pub use_independent_scroll_axes: bool,
    pub supports_hardware_dpi: bool,
    pub target_polling_hz: u32,
    pub hardware_polling_ceiling_hz: u32,
}

impl Default for ActiveTapConfig {
    fn default() -> Self {
        Self {
            button_profile: ButtonProfile::default(),
            scroll_settings: ScrollSettings::default(),
            use_independent_scroll_axes: false,
            supports_hardware_dpi: false,
            target_polling_hz: 1000,
            hardware_polling_ceiling_hz: 1000,
        }
    }
}

struct TapContext {
    config: Arc<Mutex<ActiveTapConfig>>,
    pacer: Arc<Mutex<PollingRatePacer>>,
    tester_observing: Arc<AtomicBool>,
    emergency_bypass: Arc<AtomicBool>,
    tap_port: Arc<Mutex<usize>>,
    on_recovery_shortcut: Option<Arc<dyn Fn() + Send + Sync>>,
    on_dpi_cycle: Arc<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>>,
}

/// Manages a background `CGEventTap` thread for button remapping, DPI cycling,
/// polling-rate pacing, and scroll transformations.
pub struct EventTapEngine {
    config: Arc<Mutex<ActiveTapConfig>>,
    pacer: Arc<Mutex<PollingRatePacer>>,
    tester_observing: Arc<AtomicBool>,
    emergency_bypass: Arc<AtomicBool>,
    active: Arc<AtomicBool>,
    run_loop: Arc<Mutex<Option<usize>>>,
    on_recovery_shortcut: Option<Arc<dyn Fn() + Send + Sync>>,
    on_dpi_cycle: Arc<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>>,
}

impl EventTapEngine {
    pub fn new(on_recovery_shortcut: Option<Arc<dyn Fn() + Send + Sync>>) -> Self {
        Self {
            config: Arc::new(Mutex::new(ActiveTapConfig::default())),
            pacer: Arc::new(Mutex::new(PollingRatePacer::new(1000, 1000))),
            tester_observing: Arc::new(AtomicBool::new(false)),
            emergency_bypass: Arc::new(AtomicBool::new(false)),
            active: Arc::new(AtomicBool::new(false)),
            run_loop: Arc::new(Mutex::new(None)),
            on_recovery_shortcut,
            on_dpi_cycle: Arc::new(Mutex::new(None)),
        }
    }

    pub fn set_dpi_cycle_callback(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut guard) = self.on_dpi_cycle.lock() {
            *guard = Some(cb);
        }
    }

    pub fn update_config(&self, new_cfg: ActiveTapConfig) {
        if let Ok(mut p) = self.pacer.lock() {
            p.configure(new_cfg.target_polling_hz, new_cfg.hardware_polling_ceiling_hz);
        }
        if let Ok(mut guard) = self.config.lock() {
            *guard = new_cfg;
        }
    }

    pub fn set_tester_observing(&self, observing: bool) {
        self.tester_observing.store(observing, Ordering::SeqCst);
    }

    pub fn is_tester_observing(&self) -> bool {
        self.tester_observing.load(Ordering::SeqCst)
    }

    pub fn set_emergency_bypass(&self, bypass: bool) {
        self.emergency_bypass.store(bypass, Ordering::SeqCst);
    }

    pub fn is_emergency_bypass(&self) -> bool {
        self.emergency_bypass.load(Ordering::SeqCst)
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }

    /// Starts the active CGEventTap if Accessibility permission is granted and it isn't already running.
    /// Does NOT trigger a permission prompt on its own.
    pub fn start_if_trusted(&self) -> Result<bool, String> {
        if self.is_active() {
            return Ok(true);
        }
        if permissions::check_accessibility() != AccessState::Granted {
            return Ok(false);
        }

        let config = Arc::clone(&self.config);
        let pacer = Arc::clone(&self.pacer);
        let tester_observing = Arc::clone(&self.tester_observing);
        let emergency_bypass = Arc::clone(&self.emergency_bypass);
        let active = Arc::clone(&self.active);
        let run_loop_slot = Arc::clone(&self.run_loop);
        let on_recovery = self.on_recovery_shortcut.clone();
        let on_dpi_cycle = Arc::clone(&self.on_dpi_cycle);

        let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();

        thread::spawn(move || unsafe {
            let tap_port_holder = Arc::new(Mutex::new(0usize));
            let ctx = Box::new(TapContext {
                config,
                pacer,
                tester_observing,
                emergency_bypass,
                tap_port: Arc::clone(&tap_port_holder),
                on_recovery_shortcut: on_recovery,
                on_dpi_cycle,
            });
            let ctx_ptr = Box::into_raw(ctx) as *mut c_void;

            // Tap motion (for optional software polling-rate pacing), other mouse buttons,
            // scroll wheel, and keydown (exclusively for Cmd+Option+Shift+Delete recovery).
            let mask: ffi::CGEventMask = (1u64 << ffi::kCGEventMouseMoved)
                | (1u64 << ffi::kCGEventLeftMouseDragged)
                | (1u64 << ffi::kCGEventRightMouseDragged)
                | (1u64 << ffi::kCGEventOtherMouseDown)
                | (1u64 << ffi::kCGEventOtherMouseUp)
                | (1u64 << ffi::kCGEventOtherMouseDragged)
                | (1u64 << ffi::kCGEventScrollWheel)
                | (1u64 << ffi::kCGEventKeyDown);

            let tap = ffi::CGEventTapCreate(
                ffi::kCGHIDEventTap,
                ffi::kCGHeadInsertEventTap,
                ffi::kCGEventTapOptionDefault,
                mask,
                event_tap_callback,
                ctx_ptr,
            );

            if tap.is_null() {
                let _ = Box::from_raw(ctx_ptr as *mut TapContext);
                let _ = tx.send(Err(
                    "CGEventTapCreate returned null (Accessibility permission may have been revoked)."
                        .to_string(),
                ));
                return;
            }

            if let Ok(mut guard) = tap_port_holder.lock() {
                *guard = tap as usize;
            }

            let source = CFMachPortCreateRunLoopSource(
                core_foundation_sys::base::kCFAllocatorDefault,
                tap,
                0,
            );
            let rl = CFRunLoop::get_current();
            if let Ok(mut guard) = run_loop_slot.lock() {
                *guard = Some(rl.as_concrete_TypeRef() as usize);
            }

            CFRunLoopAddSource(rl.as_concrete_TypeRef(), source, kCFRunLoopCommonModes);
            ffi::CGEventTapEnable(tap, true);

            active.store(true, Ordering::SeqCst);
            let _ = tx.send(Ok(()));

            CFRunLoop::run_current();

            active.store(false, Ordering::SeqCst);
            ffi::CGEventTapEnable(tap, false);
            CFMachPortInvalidate(tap);
            if !source.is_null() {
                CFRelease(source as *const c_void);
            }
            CFRelease(tap as *const c_void);
            let _ = Box::from_raw(ctx_ptr as *mut TapContext);
        });

        match rx.recv() {
            Ok(Ok(())) => Ok(true),
            Ok(Err(err)) => Err(err),
            Err(e) => Err(format!("Event tap thread ended unexpectedly: {e}")),
        }
    }

    pub fn stop(&self) {
        if let Ok(mut guard) = self.run_loop.lock() {
            if let Some(rl_ptr) = guard.take() {
                unsafe {
                    ffi::CFRunLoopStop(rl_ptr as _);
                }
            }
        }
        self.active.store(false, Ordering::SeqCst);
    }
}

impl Drop for EventTapEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

extern "C" fn event_tap_callback(
    _proxy: ffi::CGEventTapProxy,
    event_type: u32,
    event: ffi::CGEventRef,
    user_info: *mut c_void,
) -> ffi::CGEventRef {
    if user_info.is_null() {
        return event;
    }

    let ctx = unsafe { &*(user_info as *const TapContext) };

    if event_type == ffi::kCGEventTapDisabledByTimeout
        || event_type == ffi::kCGEventTapDisabledByUserInput
    {
        if let Ok(guard) = ctx.tap_port.lock() {
            if *guard != 0 {
                unsafe {
                    ffi::CGEventTapEnable(*guard as CFMachPortRef, true);
                }
            }
        }
        return event;
    }

    if event.is_null() {
        return event;
    }

    // Never re-process events synthesized by MacMouse itself.
    let user_data = unsafe { ffi::CGEventGetIntegerValueField(event, ffi::kCGEventSourceUserData) };
    if user_data == MACMOUSE_EVENT_MAGIC {
        return event;
    }

    // Global emergency keyboard recovery: Cmd + Option + Shift + Delete/Backspace
    if event_type == ffi::kCGEventKeyDown {
        let keycode = unsafe { ffi::CGEventGetIntegerValueField(event, 9) } as u16;
        let flags = unsafe { ffi::CGEventGetFlags(event) };
        let wanted =
            ffi::kCGEventFlagMaskCommand | ffi::kCGEventFlagMaskAlternate | ffi::kCGEventFlagMaskShift;
        if keycode == KEYCODE_DELETE && (flags & wanted) == wanted {
            ctx.emergency_bypass.store(true, Ordering::SeqCst);
            if let Some(cb) = &ctx.on_recovery_shortcut {
                cb();
            }
        }
        return event;
    }

    let emergency_bypass = ctx.emergency_bypass.load(Ordering::SeqCst);

    // Optional software polling-rate coalescing when target Hz < hardware USB ceiling.
    // Fast zero-overhead pass-through when pacing is inactive (e.g. 1000 Hz on a 1000 Hz mouse).
    if matches!(
        event_type,
        ffi::kCGEventMouseMoved
            | ffi::kCGEventLeftMouseDragged
            | ffi::kCGEventRightMouseDragged
    ) {
        if !emergency_bypass {
            if let Ok(mut pacer) = ctx.pacer.lock() {
                if pacer.is_pacing_active() {
                    unsafe {
                        let ts = ffi::CGEventGetTimestamp(event);
                        let dx = ffi::CGEventGetIntegerValueField(event, ffi::kCGMouseEventDeltaX);
                        let dy = ffi::CGEventGetIntegerValueField(event, ffi::kCGMouseEventDeltaY);
                        match pacer.on_motion(ts, dx, dy) {
                            PacerDecision::Coalesce => return std::ptr::null_mut(),
                            PacerDecision::Emit {
                                dx: out_dx,
                                dy: out_dy,
                            } => {
                                if out_dx != dx || out_dy != dy {
                                    ffi::CGEventSetIntegerValueField(
                                        event,
                                        ffi::kCGMouseEventDeltaX,
                                        out_dx,
                                    );
                                    ffi::CGEventSetIntegerValueField(
                                        event,
                                        ffi::kCGMouseEventDeltaY,
                                        out_dy,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
        return event;
    }

    let snapshot = match ctx.config.lock() {
        Ok(guard) => guard.clone(),
        Err(_) => return event,
    };

    let tester_observing = ctx.tester_observing.load(Ordering::SeqCst);

    // Handle scroll wheel transform
    if event_type == ffi::kCGEventScrollWheel {
        if !emergency_bypass && snapshot.scroll_settings.enable_custom_scroll_transform {
            let transform_cfg = ScrollTransformConfig::from_settings(
                &snapshot.scroll_settings,
                snapshot.use_independent_scroll_axes,
            );
            if !transform_cfg.is_identity() {
                unsafe {
                    let is_continuous =
                        ffi::CGEventGetIntegerValueField(event, ffi::kCGScrollWheelEventIsContinuous)
                            != 0;
                    // Keep MacBook built-in Trackpad / Magic Trackpad continuous scrolling & momentum untouched.
                    if transform_cfg.preserve_trackpad_scroll && is_continuous {
                        return event;
                    }
                    let delta = ScrollDelta {
                        line_y: ffi::CGEventGetIntegerValueField(
                            event,
                            ffi::kCGScrollWheelEventDeltaAxis1,
                        ),
                        line_x: ffi::CGEventGetIntegerValueField(
                            event,
                            ffi::kCGScrollWheelEventDeltaAxis2,
                        ),
                        point_y: ffi::CGEventGetIntegerValueField(
                            event,
                            ffi::kCGScrollWheelEventPointDeltaAxis1,
                        ),
                        point_x: ffi::CGEventGetIntegerValueField(
                            event,
                            ffi::kCGScrollWheelEventPointDeltaAxis2,
                        ),
                        fixed_y: ffi::CGEventGetDoubleValueField(
                            event,
                            ffi::kCGScrollWheelEventFixedPtDeltaAxis1,
                        ),
                        fixed_x: ffi::CGEventGetDoubleValueField(
                            event,
                            ffi::kCGScrollWheelEventFixedPtDeltaAxis2,
                        ),
                        is_continuous,
                    };
                    let out = scroll::transform_scroll(delta, transform_cfg);
                    ffi::CGEventSetIntegerValueField(
                        event,
                        ffi::kCGScrollWheelEventDeltaAxis1,
                        out.line_y,
                    );
                    ffi::CGEventSetIntegerValueField(
                        event,
                        ffi::kCGScrollWheelEventDeltaAxis2,
                        out.line_x,
                    );
                    ffi::CGEventSetIntegerValueField(
                        event,
                        ffi::kCGScrollWheelEventPointDeltaAxis1,
                        out.point_y,
                    );
                    ffi::CGEventSetIntegerValueField(
                        event,
                        ffi::kCGScrollWheelEventPointDeltaAxis2,
                        out.point_x,
                    );
                    ffi::CGEventSetDoubleValueField(
                        event,
                        ffi::kCGScrollWheelEventFixedPtDeltaAxis1,
                        out.fixed_y,
                    );
                    ffi::CGEventSetDoubleValueField(
                        event,
                        ffi::kCGScrollWheelEventFixedPtDeltaAxis2,
                        out.fixed_x,
                    );
                }
            }
        }
        return event;
    }

    // Handle gaming mouse extra buttons & wheel click
    if matches!(
        event_type,
        ffi::kCGEventOtherMouseDown | ffi::kCGEventOtherMouseUp | ffi::kCGEventOtherMouseDragged
    ) {
        let cg_button =
            unsafe { ffi::CGEventGetIntegerValueField(event, ffi::kCGMouseEventButtonNumber) };
        if cg_button < 2 {
            return event;
        }
        let hid_usage = (cg_button + 1) as u32;
        let decision = mapping::resolve_button_event(
            &snapshot.button_profile,
            hid_usage,
            tester_observing,
            emergency_bypass,
            snapshot.supports_hardware_dpi,
        );

        match decision {
            MappingDecision::PassThrough => return event,
            MappingDecision::Suppress => return std::ptr::null_mut(),
            MappingDecision::Execute(action) => match action {
                ButtonAction::MiddleClick => {
                    let location = unsafe { ffi::CGEventGetLocation(event) };
                    let synth_type = match event_type {
                        ffi::kCGEventOtherMouseDown => ffi::kCGEventOtherMouseDown,
                        ffi::kCGEventOtherMouseUp => ffi::kCGEventOtherMouseUp,
                        _ => ffi::kCGEventOtherMouseDragged,
                    };
                    post_middle_click(synth_type, location);
                    return std::ptr::null_mut();
                }
                ButtonAction::CycleDpi => {
                    if event_type == ffi::kCGEventOtherMouseDown {
                        if let Ok(guard) = ctx.on_dpi_cycle.lock() {
                            if let Some(cb) = guard.as_ref() {
                                cb();
                            }
                        }
                    }
                    return std::ptr::null_mut();
                }
                ButtonAction::Disabled => return std::ptr::null_mut(),
                other => {
                    if event_type == ffi::kCGEventOtherMouseDown {
                        let custom = if other == ButtonAction::CustomShortcut {
                            mapping::lookup_custom_shortcut(&snapshot.button_profile, hid_usage)
                        } else {
                            None
                        };
                        if let Some(shortcut) =
                            mapping::resolve_key_shortcut(other, custom.as_ref())
                        {
                            post_key_shortcut(shortcut.keycode, shortcut.cg_event_flags());
                        }
                    }
                    return std::ptr::null_mut();
                }
            },
        }
    }

    event
}

fn post_middle_click(event_type: u32, location: ffi::CGPoint) {
    unsafe {
        let ev = ffi::CGEventCreateMouseEvent(
            std::ptr::null_mut(),
            event_type,
            location,
            ffi::kCGMouseButtonCenter,
        );
        if !ev.is_null() {
            ffi::CGEventSetIntegerValueField(ev, ffi::kCGEventSourceUserData, MACMOUSE_EVENT_MAGIC);
            ffi::CGEventPost(ffi::kCGHIDEventTap, ev);
            CFRelease(ev as *const c_void);
        }
    }
}

fn post_key_shortcut(keycode: u16, flags: u64) {
    unsafe {
        let down = ffi::CGEventCreateKeyboardEvent(std::ptr::null_mut(), keycode, true);
        let up = ffi::CGEventCreateKeyboardEvent(std::ptr::null_mut(), keycode, false);
        if !down.is_null() {
            ffi::CGEventSetFlags(down, flags);
            ffi::CGEventSetIntegerValueField(down, ffi::kCGEventSourceUserData, MACMOUSE_EVENT_MAGIC);
            ffi::CGEventPost(ffi::kCGHIDEventTap, down);
            CFRelease(down as *const c_void);
        }
        if !up.is_null() {
            ffi::CGEventSetFlags(up, flags);
            ffi::CGEventSetIntegerValueField(up, ffi::kCGEventSourceUserData, MACMOUSE_EVENT_MAGIC);
            ffi::CGEventPost(ffi::kCGHIDEventTap, up);
            CFRelease(up as *const c_void);
        }
    }
}
