//! Learns from macOS when the Mac is about to sleep, and holds the sleep until the watch knows.

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::Sender;

/// macOS waits up to 30 seconds for an answer, but a closed lid should not keep the Mac awake for long.
const GOODBYE: Duration = Duration::from_secs(3);
const CAN_SYSTEM_SLEEP: u32 = 0xE000_0270;
const SYSTEM_WILL_SLEEP: u32 = 0xE000_0280;

/// A request to say good night to the watch. The Bluetooth side answers once it is said, or drops it.
pub struct Nap {
    /// After this, macOS has stopped waiting and the Mac may already be awake again.
    pub until: Instant,
    pub done: SyncSender<()>,
}

static NAPS: OnceLock<Sender<Nap>> = OnceLock::new();
static ROOT: AtomicU32 = AtomicU32::new(0);

type Callback = extern "C" fn(*mut c_void, u32, u32, *mut c_void);

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IORegisterForSystemPower(refcon: *mut c_void, port: *mut *mut c_void, callback: Callback, notifier: *mut u32) -> u32;
    fn IONotificationPortGetRunLoopSource(port: *mut c_void) -> *mut c_void;
    fn IOAllowPowerChange(root: u32, id: isize) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: *const c_void;
    fn CFRunLoopGetCurrent() -> *mut c_void;
    fn CFRunLoopAddSource(run_loop: *mut c_void, source: *mut c_void, mode: *const c_void);
    fn CFRunLoopRun();
}

/// Sends a nap to `naps` before each sleep. macOS delivers the news on a thread of its own.
pub fn watch(naps: Sender<Nap>) {
    if NAPS.set(naps).is_err() {
        return;
    }
    std::thread::spawn(|| {
        let mut port = std::ptr::null_mut();
        let mut notifier = 0;
        // SAFETY: the pointers live for the whole call, and the callback for the whole program.
        let root = unsafe { IORegisterForSystemPower(std::ptr::null_mut(), &mut port, changed, &mut notifier) };
        if root == 0 {
            eprintln!("cannot follow the sleep of the Mac");
            return;
        }
        ROOT.store(root, Ordering::Release);
        // SAFETY: the port comes from macOS just above, and this thread runs its loop forever.
        unsafe {
            CFRunLoopAddSource(CFRunLoopGetCurrent(), IONotificationPortGetRunLoopSource(port), kCFRunLoopDefaultMode);
            CFRunLoopRun();
        }
    });
}

extern "C" fn changed(_: *mut c_void, _: u32, message: u32, id: *mut c_void) {
    if message == SYSTEM_WILL_SLEEP {
        let (done, said) = sync_channel(1);
        let linked = crate::ble::LINKED.load(Ordering::Acquire);
        if linked && NAPS.get().is_some_and(|naps| naps.try_send(Nap { until: Instant::now() + GOODBYE, done }).is_ok()) {
            let _ = said.recv_timeout(GOODBYE);
        }
    }
    if message == CAN_SYSTEM_SLEEP || message == SYSTEM_WILL_SLEEP {
        // SAFETY: both numbers come from macOS, which asks for this answer.
        unsafe { IOAllowPowerChange(ROOT.load(Ordering::Acquire), id as isize) };
    }
}
