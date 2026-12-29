//! PATCH (vendor/gpui-pre/PATCHES.md §6): macOS asks the app to quit because it powers off, restarts or logs out.
//!
//! The quit is answered later (`NSTerminateLater`), the app is told, and it says when it is ready. The answer is always
//! yes, and it is given after [`LONGEST`] whatever the app does, or after [`TOLD_WITHIN`] when it could not be told. A quit for any other reason is answered as if this file
//! were not there.

use crate::{MacPlatform, ns_string};
use core_foundation::{
    date::CFAbsoluteTimeGetCurrent,
    runloop::{CFRunLoop, CFRunLoopTimer, CFRunLoopTimerContext, CFRunLoopTimerRef, kCFRunLoopCommonModes},
};
use dispatch2::DispatchQueue;
use objc2::{
    class, msg_send,
    runtime::{AnyObject, Bool, Sel},
};
use objc2_app_kit::NSApplicationTerminateReply;
use parking_lot::Mutex;
use std::{
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::{Duration, Instant},
};

/// loginwindow gives an app 45 s before it says that the app stopped the logout, and stops it.
const LONGEST: Duration = Duration::from_secs(43);
/// The app is told on the main queue. The queue is not served when the quit came in the middle of one of its blocks (a menu
/// opened from one): the app can then stop nothing, and nobody waits for it.
const TOLD_WITHIN: Duration = Duration::from_secs(3);
/// How long the notice that the Mac powers off explains a quit event that gives no reason. Somebody may stop the logout
/// (another app that asks to save): a quit long after it is an ordinary one.
const NOTICE_COUNTS: Duration = Duration::from_secs(60);

/// Which quit waits, or waited last. Somebody may stop a logout, and the timers of that one must not answer the next.
static ATTEMPT: AtomicUsize = AtomicUsize::new(0);
/// The quit is not answered yet.
static WAITS: AtomicBool = AtomicBool::new(false);
static TOLD: AtomicBool = AtomicBool::new(false);
static NOTICE: Mutex<Option<Instant>> = Mutex::new(None);

const CORE_EVENT: u32 = u32::from_be_bytes(*b"aevt");
const QUIT_EVENT: u32 = u32::from_be_bytes(*b"quit");
/// `kAEQuitReason`.
const REASON: u32 = u32::from_be_bytes(*b"why?");
/// `kAEQuitAll`: every app is quit, and the Mac stays on.
const QUIT_ALL: u32 = u32::from_be_bytes(*b"quia");

/// Whether a quit event with this reason (`kAEShutDown`, `kAERestart`, `kAEReallyLogOut`, …) comes from a Mac that powers
/// off, restarts or logs out.
fn is_system(reason: Option<u32>, noticed: bool) -> bool {
    match reason {
        Some(why) => why != QUIT_ALL,
        None => noticed,
    }
}

/// Whether the event the app handles now is such a quit. The app's own Quit is no event at all.
fn asked_by_system() -> bool {
    // SAFETY: plain getters of Foundation, on the main thread, with the argument and return types they are declared with;
    // each object is checked for null before it is sent anything.
    unsafe {
        let manager: *mut AnyObject =
            msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
        let event: *mut AnyObject = msg_send![manager, currentAppleEvent];
        if event.is_null() {
            return false;
        }
        let class: u32 = msg_send![event, eventClass];
        let id: u32 = msg_send![event, eventID];
        if (class, id) != (CORE_EVENT, QUIT_EVENT) {
            return false;
        }
        // Apple's header calls it a parameter, other programs read it as an attribute.
        let mut said: *mut AnyObject = msg_send![event, attributeDescriptorForKeyword: REASON];
        if said.is_null() {
            said = msg_send![event, paramDescriptorForKeyword: REASON];
        }
        let reason = (!said.is_null()).then(|| {
            let code: u32 = msg_send![said, typeCodeValue];
            let named: u32 = msg_send![said, enumCodeValue];
            if code == 0 { named } else { code }
        });
        let noticed = NOTICE.lock().is_some_and(|at| at.elapsed() < NOTICE_COUNTS);
        log::info!("asked to quit by an event: reason {reason:?}, power-off notice {noticed}");
        is_system(reason, noticed)
    }
}

/// `observer` is the app delegate, whose class has `onPowerOff:`.
pub(crate) fn listen(observer: *mut AnyObject) {
    // SAFETY: the selector is on the delegate's class with a notification handler's signature, and the delegate lives as
    // long as the app.
    unsafe {
        let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
        let center: *mut AnyObject = msg_send![workspace, notificationCenter];
        let _: () = msg_send![center, addObserver: observer,
            selector: objc2::sel!(onPowerOff:),
            name: ns_string("NSWorkspaceWillPowerOffNotification"),
            object: ptr::null_mut::<AnyObject>()
        ];
    }
}

pub(crate) extern "C-unwind" fn on_notice(_: &AnyObject, _: Sel, _: *mut AnyObject) {
    *NOTICE.lock() = Some(Instant::now());
}

/// `applicationShouldTerminate:`.
pub(crate) extern "C-unwind" fn should_terminate(
    this: &AnyObject,
    _: Sel,
    _: *mut AnyObject,
) -> NSApplicationTerminateReply {
    if WAITS.load(Ordering::SeqCst) {
        return NSApplicationTerminateReply::TerminateLater;
    }
    // SAFETY: this is the registered app delegate carrying MAC_PLATFORM_IVAR.
    let platform = unsafe { crate::platform::get_mac_platform(this) };
    if !platform.hears_power_off() || !asked_by_system() {
        return NSApplicationTerminateReply::TerminateNow;
    }
    ATTEMPT.fetch_add(1, Ordering::SeqCst);
    WAITS.store(true, Ordering::SeqCst);
    TOLD.store(false, Ordering::SeqCst);
    let context = platform as *const MacPlatform as *mut c_void;
    // Not from here: the app's state may be borrowed. The main queue is served while AppKit waits for the answer.
    // SAFETY: the platform lives as long as the process.
    unsafe { DispatchQueue::main().exec_async_f(context, tell) };
    // By the run loop, which AppKit runs whatever became of the main queue.
    after(TOLD_WITHIN, unless_told);
    after(LONGEST, at_last);
    NSApplicationTerminateReply::TerminateLater
}

/// The attempt there is now, as the word that a timer or a block of the main queue is given; it points to nothing.
fn this_attempt() -> *mut c_void {
    ptr::without_provenance_mut(ATTEMPT.load(Ordering::SeqCst))
}

fn after(wait: Duration, then: extern "C" fn(CFRunLoopTimerRef, *mut c_void)) {
    let mut context = CFRunLoopTimerContext {
        version: 0,
        info: this_attempt(),
        retain: None,
        release: None,
        copyDescription: None,
    };
    // SAFETY: a getter of the time, and a constant of Core Foundation.
    let (now, common) = unsafe { (CFAbsoluteTimeGetCurrent(), kCFRunLoopCommonModes) };
    let timer = CFRunLoopTimer::new(now + wait.as_secs_f64(), 0., 0, 0, then, &mut context);
    CFRunLoop::get_main().add_timer(&timer, common);
}

extern "C" fn unless_told(_: CFRunLoopTimerRef, attempt: *mut c_void) {
    if !TOLD.load(Ordering::SeqCst) {
        answer(attempt);
    }
}

extern "C" fn at_last(_: CFRunLoopTimerRef, attempt: *mut c_void) {
    answer(attempt);
}

extern "C" fn tell(context: *mut c_void) {
    TOLD.store(true, Ordering::SeqCst);
    if !WAITS.load(Ordering::SeqCst) {
        return;
    }
    // SAFETY: context is the MacPlatform pointer queued above.
    let platform = unsafe { &*(context as *const MacPlatform) };
    platform.tell_power_off();
}

/// The app is ready: the quit goes on. Nothing happens when none waits.
pub(crate) fn go_on() {
    // Not from here: quitting closes the windows, whose callbacks borrow the app's state.
    // SAFETY: `answer` reads its context as a number.
    unsafe { DispatchQueue::main().exec_async_f(this_attempt(), answer) };
}

/// Answers the quit that `attempt` is the number of, once.
extern "C" fn answer(attempt: *mut c_void) {
    if attempt != this_attempt() || !WAITS.swap(false, Ordering::SeqCst) {
        return;
    }
    // SAFETY: on the main thread, for the one `NSTerminateLater` that was answered.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![app, replyToApplicationShouldTerminate: Bool::YES];
    }
}
