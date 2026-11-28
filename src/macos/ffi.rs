//! Documented public macOS FFI bindings for IOKit HID, HID Event System, CoreGraphics,
//! CoreFoundation, and HIServices Accessibility APIs.
#![allow(non_upper_case_globals, non_camel_case_types, dead_code)]

use core_foundation_sys::array::CFArrayRef;
use core_foundation_sys::base::{Boolean, CFAllocatorRef, CFIndex, CFTypeRef, mach_port_t};
use core_foundation_sys::dictionary::CFDictionaryRef;
use core_foundation_sys::runloop::CFRunLoopRef;
use core_foundation_sys::set::CFSetRef;
use core_foundation_sys::string::CFStringRef;
use std::ffi::c_void;

pub type IOReturn = i32;
pub type IOOptionBits = u32;
pub type io_object_t = u32;
pub type io_service_t = io_object_t;
pub type io_iterator_t = io_object_t;
pub type io_registry_entry_t = io_object_t;

pub const kIOReturnSuccess: IOReturn = 0;
pub const kIOReturnNotPermitted: IOReturn = -536870174; // 0xe00002e2

pub const kIOMainPortDefault: mach_port_t = 0;

// IOHIDUsageTables.h
pub const kHIDPage_GenericDesktop: u32 = 0x01;
pub const kHIDPage_Button: u32 = 0x09;
pub const kHIDPage_Consumer: u32 = 0x0C;
pub const kHIDPage_Digitizer: u32 = 0x0D;

pub const kHIDUsage_GD_Pointer: u32 = 0x01;
pub const kHIDUsage_GD_Mouse: u32 = 0x02;
pub const kHIDUsage_GD_Wheel: u32 = 0x38;
pub const kHIDUsage_Csmr_ACPan: u32 = 0x0238;
pub const kHIDUsage_Dig_TouchPad: u32 = 0x05;

// IOHIDLib.h — IOHIDRequestType
pub const kIOHIDRequestTypePostEvent: u32 = 0;
pub const kIOHIDRequestTypeListenEvent: u32 = 1;

// IOHIDLib.h — IOHIDAccessType
pub const kIOHIDAccessTypeGranted: u32 = 0;
pub const kIOHIDAccessTypeDenied: u32 = 1;
pub const kIOHIDAccessTypeUnknown: u32 = 2;

// IOHIDParameter.h — IOHIDButtonModes
pub const kIOHIDButtonMode_BothLeftClicks: i32 = 0;
pub const kIOHIDButtonMode_ReverseLeftRightClicks: i32 = 1;
pub const kIOHIDButtonMode_EnableRightClick: i32 = 2;

// IOHIDManager / Device / Element / Value opaque handles
pub enum __IOHIDManager {}
pub type IOHIDManagerRef = *mut __IOHIDManager;

pub enum __IOHIDDevice {}
pub type IOHIDDeviceRef = *mut __IOHIDDevice;

pub enum __IOHIDElement {}
pub type IOHIDElementRef = *mut __IOHIDElement;

pub enum __IOHIDValue {}
pub type IOHIDValueRef = *mut __IOHIDValue;

pub enum __IOHIDEventSystemClient {}
pub type IOHIDEventSystemClientRef = *mut __IOHIDEventSystemClient;

pub enum __IOHIDServiceClient {}
pub type IOHIDServiceClientRef = *mut __IOHIDServiceClient;

pub enum __IONotificationPort {}
pub type IONotificationPortRef = *mut __IONotificationPort;

pub type IOHIDDeviceCallback = extern "C" fn(
    context: *mut c_void,
    result: IOReturn,
    sender: *mut c_void,
    device: IOHIDDeviceRef,
);

pub type IOHIDValueCallback = extern "C" fn(
    context: *mut c_void,
    result: IOReturn,
    sender: *mut c_void,
    value: IOHIDValueRef,
);

pub type IOServiceMatchingCallback = extern "C" fn(refcon: *mut c_void, iterator: io_iterator_t);

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    // IOHIDLib.h (macOS 10.15+)
    pub fn IOHIDCheckAccess(request_type: u32) -> u32;
    pub fn IOHIDRequestAccess(request_type: u32) -> bool;

    // IOHIDManager.h
    pub fn IOHIDManagerCreate(allocator: CFAllocatorRef, options: IOOptionBits) -> IOHIDManagerRef;
    pub fn IOHIDManagerSetDeviceMatchingMultiple(manager: IOHIDManagerRef, multiple: CFArrayRef);
    pub fn IOHIDManagerRegisterDeviceMatchingCallback(
        manager: IOHIDManagerRef,
        callback: IOHIDDeviceCallback,
        context: *mut c_void,
    );
    pub fn IOHIDManagerRegisterDeviceRemovalCallback(
        manager: IOHIDManagerRef,
        callback: IOHIDDeviceCallback,
        context: *mut c_void,
    );
    pub fn IOHIDManagerRegisterInputValueCallback(
        manager: IOHIDManagerRef,
        callback: IOHIDValueCallback,
        context: *mut c_void,
    );
    pub fn IOHIDManagerSetInputValueMatching(manager: IOHIDManagerRef, matching: CFDictionaryRef);
    pub fn IOHIDManagerScheduleWithRunLoop(
        manager: IOHIDManagerRef,
        run_loop: CFRunLoopRef,
        run_loop_mode: CFStringRef,
    );
    pub fn IOHIDManagerUnscheduleFromRunLoop(
        manager: IOHIDManagerRef,
        run_loop: CFRunLoopRef,
        run_loop_mode: CFStringRef,
    );
    pub fn IOHIDManagerOpen(manager: IOHIDManagerRef, options: IOOptionBits) -> IOReturn;
    pub fn IOHIDManagerClose(manager: IOHIDManagerRef, options: IOOptionBits) -> IOReturn;
    pub fn IOHIDManagerCopyDevices(manager: IOHIDManagerRef) -> CFSetRef;

    // IOHIDDevice.h
    pub fn IOHIDDeviceGetProperty(device: IOHIDDeviceRef, key: CFStringRef) -> CFTypeRef;
    pub fn IOHIDDeviceGetService(device: IOHIDDeviceRef) -> io_service_t;
    pub fn IOHIDDeviceCopyMatchingElements(
        device: IOHIDDeviceRef,
        matching: CFDictionaryRef,
        options: IOOptionBits,
    ) -> CFArrayRef;
    pub fn IOHIDDeviceGetReport(
        device: IOHIDDeviceRef,
        report_type: u32,
        report_id: CFIndex,
        report: *mut u8,
        report_length: *mut CFIndex,
    ) -> IOReturn;
    pub fn IOHIDDeviceSetReport(
        device: IOHIDDeviceRef,
        report_type: u32,
        report_id: CFIndex,
        report: *const u8,
        report_length: CFIndex,
    ) -> IOReturn;

    // IOHIDElement.h & IOHIDValue.h
    pub fn IOHIDElementGetDevice(element: IOHIDElementRef) -> IOHIDDeviceRef;
    pub fn IOHIDElementGetUsagePage(element: IOHIDElementRef) -> u32;
    pub fn IOHIDElementGetUsage(element: IOHIDElementRef) -> u32;
    pub fn IOHIDValueGetElement(value: IOHIDValueRef) -> IOHIDElementRef;
    pub fn IOHIDValueGetIntegerValue(value: IOHIDValueRef) -> CFIndex;

    // IOKitLib.h — Registry & Hotplug Notifications (no Input Monitoring prompt required)
    pub fn IOServiceMatching(name: *const std::ffi::c_char) -> core_foundation_sys::dictionary::CFMutableDictionaryRef;
    pub fn IOServiceGetMatchingServices(
        main_port: mach_port_t,
        matching: CFDictionaryRef,
        existing: *mut io_iterator_t,
    ) -> IOReturn;
    pub fn IOIteratorNext(iterator: io_iterator_t) -> io_object_t;
    pub fn IOObjectRelease(object: io_object_t) -> IOReturn;
    pub fn IORegistryEntryGetRegistryEntryID(
        entry: io_registry_entry_t,
        entry_id: *mut u64,
    ) -> IOReturn;
    pub fn IORegistryEntryCreateCFProperties(
        entry: io_registry_entry_t,
        properties: *mut core_foundation_sys::dictionary::CFMutableDictionaryRef,
        allocator: CFAllocatorRef,
        options: IOOptionBits,
    ) -> IOReturn;
    pub fn IONotificationPortCreate(main_port: mach_port_t) -> IONotificationPortRef;
    pub fn IONotificationPortDestroy(notify: IONotificationPortRef);
    pub fn IONotificationPortGetRunLoopSource(
        notify: IONotificationPortRef,
    ) -> core_foundation_sys::runloop::CFRunLoopSourceRef;
    pub fn IOServiceAddMatchingNotification(
        notify_port: IONotificationPortRef,
        notification_type: *const std::ffi::c_char,
        matching: CFDictionaryRef,
        callback: IOServiceMatchingCallback,
        ref_con: *mut c_void,
        notification: *mut io_iterator_t,
    ) -> IOReturn;

    // IOHIDEventSystemClient.h & IOHIDServiceClient.h
    pub fn IOHIDEventSystemClientCreateSimpleClient(
        allocator: CFAllocatorRef,
    ) -> IOHIDEventSystemClientRef;
    pub fn IOHIDEventSystemClientCopyProperty(
        client: IOHIDEventSystemClientRef,
        key: CFStringRef,
    ) -> CFTypeRef;
    pub fn IOHIDEventSystemClientSetProperty(
        client: IOHIDEventSystemClientRef,
        key: CFStringRef,
        property: CFTypeRef,
    ) -> Boolean;
    pub fn IOHIDEventSystemClientCopyServices(client: IOHIDEventSystemClientRef) -> CFArrayRef;

    pub fn IOHIDServiceClientCopyProperty(
        service: IOHIDServiceClientRef,
        key: CFStringRef,
    ) -> CFTypeRef;
    pub fn IOHIDServiceClientSetProperty(
        service: IOHIDServiceClientRef,
        key: CFStringRef,
        property: CFTypeRef,
    ) -> Boolean;
    pub fn IOHIDServiceClientGetRegistryID(service: IOHIDServiceClientRef) -> CFTypeRef;
    pub fn IOHIDServiceClientConformsTo(
        service: IOHIDServiceClientRef,
        usage_page: u32,
        usage: u32,
    ) -> u32;
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    pub static kAXTrustedCheckOptionPrompt: CFStringRef;
    pub fn AXIsProcessTrusted() -> Boolean;
    pub fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> Boolean;
}

// CoreGraphics Event Tap + TCC preflight/request
pub type CGEventRef = *mut c_void;
pub type CGEventTapProxy = *mut c_void;
pub type CGEventMask = u64;
pub type CGEventTapCallBack = extern "C" fn(
    proxy: CGEventTapProxy,
    event_type: u32,
    event: CGEventRef,
    user_info: *mut c_void,
) -> CGEventRef;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct CGPoint {
    pub x: f64,
    pub y: f64,
}

pub const kCGHIDEventTap: u32 = 0;
pub const kCGSessionEventTap: u32 = 1;
pub const kCGHeadInsertEventTap: u32 = 0;
pub const kCGEventTapOptionDefault: u32 = 0x0000_0000;
pub const kCGEventTapOptionListenOnly: u32 = 0x0000_0001;

// CGEventType values (CGEventTypes.h / IOLLEvent.h)
pub const kCGEventLeftMouseDown: u32 = 1;
pub const kCGEventLeftMouseUp: u32 = 2;
pub const kCGEventRightMouseDown: u32 = 3;
pub const kCGEventRightMouseUp: u32 = 4;
pub const kCGEventMouseMoved: u32 = 5;
pub const kCGEventLeftMouseDragged: u32 = 6;
pub const kCGEventRightMouseDragged: u32 = 7;
pub const kCGEventKeyDown: u32 = 10;
pub const kCGEventKeyUp: u32 = 11;
pub const kCGEventScrollWheel: u32 = 22;
pub const kCGEventOtherMouseDown: u32 = 25;
pub const kCGEventOtherMouseUp: u32 = 26;
pub const kCGEventOtherMouseDragged: u32 = 27;
pub const kCGEventTapDisabledByTimeout: u32 = 0xFFFF_FFFE;
pub const kCGEventTapDisabledByUserInput: u32 = 0xFFFF_FFFF;

// CGEventField values (CGEventTypes.h)
pub const kCGMouseEventButtonNumber: u32 = 3;
pub const kCGMouseEventDeltaX: u32 = 4;
pub const kCGMouseEventDeltaY: u32 = 5;
pub const kCGScrollWheelEventDeltaAxis1: u32 = 11;
pub const kCGScrollWheelEventDeltaAxis2: u32 = 12;
pub const kCGEventSourceUserData: u32 = 42;
pub const kCGScrollWheelEventIsContinuous: u32 = 88;
pub const kCGScrollWheelEventFixedPtDeltaAxis1: u32 = 93;
pub const kCGScrollWheelEventFixedPtDeltaAxis2: u32 = 94;
pub const kCGScrollWheelEventPointDeltaAxis1: u32 = 96;
pub const kCGScrollWheelEventPointDeltaAxis2: u32 = 97;

// CGEventFlags
pub const kCGEventFlagMaskShift: u64 = 0x0002_0000;
pub const kCGEventFlagMaskControl: u64 = 0x0004_0000;
pub const kCGEventFlagMaskAlternate: u64 = 0x0008_0000;
pub const kCGEventFlagMaskCommand: u64 = 0x0010_0000;

// CGMouseButton
pub const kCGMouseButtonCenter: u32 = 2;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    pub fn CGPreflightListenEventAccess() -> bool;
    pub fn CGRequestListenEventAccess() -> bool;
    pub fn CGPreflightPostEventAccess() -> bool;
    pub fn CGRequestPostEventAccess() -> bool;

    pub fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events_of_interest: CGEventMask,
        callback: CGEventTapCallBack,
        user_info: *mut c_void,
    ) -> core_foundation_sys::mach_port::CFMachPortRef;
    pub fn CGEventTapEnable(
        tap: core_foundation_sys::mach_port::CFMachPortRef,
        enable: bool,
    );

    pub fn CGEventGetIntegerValueField(event: CGEventRef, field: u32) -> i64;
    pub fn CGEventSetIntegerValueField(event: CGEventRef, field: u32, value: i64);
    pub fn CGEventGetDoubleValueField(event: CGEventRef, field: u32) -> f64;
    pub fn CGEventSetDoubleValueField(event: CGEventRef, field: u32, value: f64);
    pub fn CGEventGetLocation(event: CGEventRef) -> CGPoint;
    pub fn CGEventGetTimestamp(event: CGEventRef) -> u64;
    pub fn CGEventSetFlags(event: CGEventRef, flags: u64);
    pub fn CGEventGetFlags(event: CGEventRef) -> u64;

    pub fn CGEventCreateMouseEvent(
        source: *mut c_void,
        mouse_type: u32,
        mouse_cursor_position: CGPoint,
        mouse_button: u32,
    ) -> CGEventRef;
    pub fn CGEventCreateKeyboardEvent(
        source: *mut c_void,
        virtual_key: u16,
        key_down: bool,
    ) -> CGEventRef;
    pub fn CGEventPost(tap: u32, event: CGEventRef);
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    pub fn CFPreferencesCopyAppValue(
        key: CFStringRef,
        application_id: CFStringRef,
    ) -> CFTypeRef;
    pub fn CFPreferencesSetAppValue(
        key: CFStringRef,
        value: CFTypeRef,
        application_id: CFStringRef,
    );
    pub fn CFPreferencesAppSynchronize(application_id: CFStringRef) -> Boolean;
    pub fn CFRunLoopStop(rl: CFRunLoopRef);
}

pub const kIOMatchedNotification: &[u8] = b"IOServiceMatched\0";
pub const kIOTerminatedNotification: &[u8] = b"IOServiceTerminated\0";
