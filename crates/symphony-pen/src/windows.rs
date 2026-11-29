//! Windows pen input through Windows Ink: the `WM_POINTER` messages every
//! Windows 8+ pen arrives as (Wacom, XP-Pen, Huion and Surface pens all
//! speak it), read by subclassing the window. The mouse is read from the
//! same window procedure, so the canvas gets one stream for both.
//!
//! Pen messages are handled here and not passed on. Windows would
//! otherwise turn them into mouse messages and the window toolkit's own
//! touch events, so the UI would see every pen stroke twice. The app gives
//! the pen to the UI itself instead (`toolkit_sees_pen` is false), as it
//! does on Wayland.
//!
//! Wintab (older tablet drivers without Windows Ink) is not read yet.

use std::sync::{Arc, Mutex};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::UI::Controls::{
    SetWindowFeedbackSetting, FEEDBACK_PEN_BARRELVISUALIZATION, FEEDBACK_PEN_DOUBLETAP,
    FEEDBACK_PEN_PRESSANDHOLD, FEEDBACK_PEN_RIGHTTAP, FEEDBACK_PEN_TAP,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::Pointer::{
    GetPointerPenInfoHistory, GetPointerType, POINTER_FLAG_INCONTACT, POINTER_PEN_INFO,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetMessageExtraInfo, PEN_FLAG_BARREL, PEN_FLAG_ERASER, PEN_FLAG_INVERTED, PEN_MASK_PRESSURE,
    PEN_MASK_ROTATION, PEN_MASK_TILT_X, PEN_MASK_TILT_Y, PT_PEN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_POINTERDOWN, WM_POINTERENTER, WM_POINTERLEAVE, WM_POINTERUP, WM_POINTERUPDATE,
};

use crate::{DeviceInfo, PenError, PenSample, Phase, Tool};

/// Our subclass's id on the window.
const SUBCLASS_ID: usize = 0x5359_4d50; // "SYMP"
/// Mouse messages Windows made from pen or touch input carry this in
/// their extra info (the `MI_WP_SIGNATURE` mask).
const FROM_PEN_OR_TOUCH: u32 = 0xFF51_5700;
/// How many coalesced samples to read per pointer message.
const HISTORY: usize = 64;

#[derive(Default)]
struct Shared {
    samples: Vec<PenSample>,
    device: DeviceInfo,
    waker: Option<Box<dyn Fn() + Send + Sync>>,
    /// Ticks per second of the performance counter.
    ticks: f64,
}

pub struct Backend {
    hwnd: HWND,
    shared: Arc<Mutex<Shared>>,
    /// The pointer handed to the window procedure; freed on drop.
    data: *mut Arc<Mutex<Shared>>,
}

impl Backend {
    pub fn attach(hwnd: isize) -> Result<Self, PenError> {
        let mut ticks = 0i64;
        // SAFETY: a plain out-parameter.
        unsafe { QueryPerformanceFrequency(&mut ticks) };
        let shared = Arc::new(Mutex::new(Shared {
            ticks: ticks.max(1) as f64,
            ..Default::default()
        }));
        let data = Box::into_raw(Box::new(shared.clone()));
        // SAFETY: hwnd is the live window raw-window-handle gave us, on
        // its own (main) thread; `data` lives until the subclass is removed.
        let ok = unsafe { SetWindowSubclass(hwnd, Some(proc), SUBCLASS_ID, data as usize) };
        if ok == 0 {
            // SAFETY: never handed to the window, so ours to free.
            drop(unsafe { Box::from_raw(data) });
            return Err(PenError::MonitorFailed);
        }
        // No ripples under the pen, and no right-click circle on a long
        // press: in a drawing app a held pen is a slow stroke.
        let off: i32 = 0;
        for feedback in [
            FEEDBACK_PEN_TAP,
            FEEDBACK_PEN_DOUBLETAP,
            FEEDBACK_PEN_PRESSANDHOLD,
            FEEDBACK_PEN_RIGHTTAP,
            FEEDBACK_PEN_BARRELVISUALIZATION,
        ] {
            // SAFETY: `off` is a BOOL that outlives the call.
            unsafe {
                SetWindowFeedbackSetting(
                    hwnd,
                    feedback,
                    0,
                    std::mem::size_of::<i32>() as u32,
                    (&off as *const i32).cast(),
                )
            };
        }
        Ok(Backend { hwnd, shared, data })
    }

    pub fn set_waker(&self, wake: Box<dyn Fn() + Send + Sync>) {
        if let Ok(mut s) = self.shared.lock() {
            s.waker = Some(wake);
        }
    }

    pub fn drain(&self) -> Vec<PenSample> {
        self.shared
            .lock()
            .map(|mut s| std::mem::take(&mut s.samples))
            .unwrap_or_default()
    }

    pub fn has_pending(&self) -> bool {
        self.shared
            .lock()
            .map(|s| !s.samples.is_empty())
            .unwrap_or(false)
    }

    pub fn device(&self) -> DeviceInfo {
        self.shared
            .lock()
            .map(|s| s.device.clone())
            .unwrap_or_default()
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        // SAFETY: removes our own subclass; after that the window never
        // reads `data` again, so it can be freed.
        unsafe {
            RemoveWindowSubclass(self.hwnd, Some(proc), SUBCLASS_ID);
            drop(Box::from_raw(self.data));
        }
    }
}

/// Logical points per physical pixel for the window.
fn points_per_pixel(hwnd: HWND) -> f64 {
    // SAFETY: plain query on a live window.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        1.0
    } else {
        96.0 / f64::from(dpi)
    }
}

unsafe extern "system" fn proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    // SAFETY: `data` is the Arc we gave SetWindowSubclass, alive until
    // the subclass is removed.
    let shared = unsafe { &*(data as *const Arc<Mutex<Shared>>) };
    let handled = match msg {
        WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP | WM_POINTERENTER | WM_POINTERLEAVE => {
            // SAFETY: called from the window procedure with its own message.
            unsafe { pointer(hwnd, msg, wparam, shared) }
        }
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP => {
            mouse(hwnd, msg, wparam, lparam, shared);
            false
        }
        _ => false,
    };
    if handled {
        if let Ok(s) = shared.lock() {
            if let Some(wake) = &s.waker {
                wake();
            }
        }
        return 0;
    }
    // SAFETY: passes the message on down the window's chain.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// A pen message: its samples, oldest first. Returns whether it was a pen
/// (other pointers, such as touch, go on to the toolkit).
unsafe fn pointer(hwnd: HWND, msg: u32, wparam: WPARAM, shared: &Arc<Mutex<Shared>>) -> bool {
    let id = (wparam & 0xFFFF) as u32;
    let mut kind = 0;
    // SAFETY: a plain query with an out-parameter.
    if unsafe { GetPointerType(id, &mut kind) } == 0 || kind != PT_PEN {
        return false;
    }
    let Ok(mut s) = shared.lock() else {
        return true;
    };
    if msg == WM_POINTERENTER || msg == WM_POINTERLEAVE {
        s.device.in_proximity = msg == WM_POINTERENTER;
        return true;
    }
    // SAFETY: POINTER_PEN_INFO is plain data; zeroes are a valid value.
    let mut infos: [POINTER_PEN_INFO; HISTORY] = unsafe { std::mem::zeroed() };
    let mut count = HISTORY as u32;
    // SAFETY: the buffer holds `count` entries.
    if unsafe { GetPointerPenInfoHistory(id, &mut count, infos.as_mut_ptr()) } == 0 {
        return true;
    }
    let count = (count as usize).min(HISTORY);
    let scale = points_per_pixel(hwnd);
    s.device.in_proximity = true;
    // Newest first in the buffer.
    for (i, info) in infos[..count].iter().enumerate().rev() {
        let newest = i == 0;
        let p = &info.pointerInfo;
        let mut at = POINT {
            x: p.ptPixelLocation.x,
            y: p.ptPixelLocation.y,
        };
        // SAFETY: converts a point in place for a live window.
        unsafe { ScreenToClient(hwnd, &mut at) };
        let touching = p.pointerFlags & POINTER_FLAG_INCONTACT != 0;
        let phase = match msg {
            WM_POINTERDOWN if newest => Phase::Down,
            WM_POINTERUP if newest => Phase::Up,
            _ if touching => Phase::Move,
            _ => Phase::Hover,
        };
        let mask = info.penMask;
        let pressure = match phase {
            Phase::Up | Phase::Hover => 0.0,
            _ if mask & PEN_MASK_PRESSURE != 0 => info.pressure as f32 / 1024.0,
            _ => 1.0,
        };
        let tilt = |on: bool, degrees: i32| {
            if on {
                (degrees as f32 / 90.0).clamp(-1.0, 1.0)
            } else {
                0.0
            }
        };
        let eraser = info.penFlags & (PEN_FLAG_ERASER | PEN_FLAG_INVERTED) != 0;
        let mut buttons = 0;
        if touching {
            buttons |= 1;
        }
        if info.penFlags & PEN_FLAG_BARREL != 0 {
            buttons |= 2;
        }
        let time = p.PerformanceCount as f64 / s.ticks;
        s.samples.push(PenSample {
            x: f64::from(at.x) * scale,
            y: f64::from(at.y) * scale,
            pressure: pressure.clamp(0.0, 1.0),
            tilt_x: tilt(mask & PEN_MASK_TILT_X != 0, info.tiltX),
            tilt_y: tilt(mask & PEN_MASK_TILT_Y != 0, info.tiltY),
            rotation: if mask & PEN_MASK_ROTATION != 0 {
                info.rotation as f32
            } else {
                0.0
            },
            tangential: 0.0,
            phase,
            tool: if eraser { Tool::Eraser } else { Tool::Pen },
            buttons,
            time,
        });
    }
    true
}

/// A mouse message (not one Windows made from a pen or a finger).
fn mouse(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, shared: &Arc<Mutex<Shared>>) {
    // SAFETY: a plain query about the message being handled.
    let extra = unsafe { GetMessageExtraInfo() } as u32;
    if extra & 0xFFFF_FF00 == FROM_PEN_OR_TOUCH {
        return;
    }
    // Client pixels, signed 16-bit each.
    let x = (lparam & 0xFFFF) as u16 as i16;
    let y = ((lparam >> 16) & 0xFFFF) as u16 as i16;
    let scale = points_per_pixel(hwnd);
    const MK_LBUTTON: usize = 1;
    let held = wparam & MK_LBUTTON != 0;
    let phase = match msg {
        WM_LBUTTONDOWN => Phase::Down,
        WM_LBUTTONUP => Phase::Up,
        _ if held => Phase::Move,
        _ => Phase::Hover,
    };
    let Ok(mut s) = shared.lock() else {
        return;
    };
    // The same clock as the pen's samples.
    let mut counter = 0i64;
    // SAFETY: a plain out-parameter.
    unsafe { QueryPerformanceCounter(&mut counter) };
    let time = counter as f64 / s.ticks;
    s.samples.push(PenSample {
        x: f64::from(x) * scale,
        y: f64::from(y) * scale,
        pressure: if matches!(phase, Phase::Down | Phase::Move) {
            1.0
        } else {
            0.0
        },
        tilt_x: 0.0,
        tilt_y: 0.0,
        rotation: 0.0,
        tangential: 0.0,
        phase,
        tool: Tool::Mouse,
        buttons: u32::from(held || msg == WM_LBUTTONDOWN),
        time,
    });
}
