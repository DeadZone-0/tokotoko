use std::ffi::c_void;

use anyhow::{Context, Result};
use objc2::rc::autoreleasepool;
use objc2_app_kit::NSScreen;
use objc2_core_foundation::{CFDictionary, CFNumber, CFString, CFType};
use objc2_core_graphics::{
    kCGNullWindowID, kCGWindowAlpha, kCGWindowBounds, kCGWindowLayer, kCGWindowName,
    kCGWindowNumber, kCGWindowOwnerName, kCGWindowOwnerPID, CGRectMakeWithDictionaryRepresentation,
    CGWindowListCopyWindowInfo, CGWindowListOption,
};
use objc2_foundation::{ns_string, MainThreadMarker, NSNumber, NSRect};
use tokotoko_core::geom::{Output, Surface};

use crate::convert::{build_world, RawRect, RawScreen, RawWindow, ScreenInfo};

pub struct Snapshot {
    pub primary_height: f64,
    pub outputs: Vec<Output>,
    pub displays: Vec<ScreenInfo>,
    pub surfaces: Vec<Surface>,
    pub mission_control: bool,
}

impl Snapshot {
    pub fn read() -> Result<Self> {
        let mtm = MainThreadMarker::new().context("appkit requires the main thread")?;
        autoreleasepool(|_| {
            let screens = read_screens(mtm)?;
            let windows = read_windows();
            let converted = build_world(&screens, &windows, std::process::id() as i32);
            Ok(Self {
                primary_height: converted.primary_height,
                outputs: converted.outputs,
                displays: converted.displays,
                surfaces: converted.surfaces,
                mission_control: converted.mission_control,
            })
        })
    }
}

fn raw_rect(rect: NSRect) -> RawRect {
    RawRect::new(
        rect.origin.x,
        rect.origin.y,
        rect.size.width,
        rect.size.height,
    )
}

fn read_screens(mtm: MainThreadMarker) -> Result<Vec<RawScreen>> {
    let screens = NSScreen::screens(mtm);
    let mut out = Vec::with_capacity(screens.count());
    for index in 0..screens.count() {
        let screen = screens.objectAtIndex(index);
        let key = ns_string!("NSScreenNumber");
        let id = screen
            .deviceDescription()
            .objectForKey(key)
            .and_then(|value| value.downcast::<NSNumber>().ok())
            .map_or(index as u32 + 1, |number| number.unsignedIntValue());
        let name = screen.localizedName().to_string();
        out.push(RawScreen {
            id,
            name,
            frame: raw_rect(screen.frame()),
            work: raw_rect(screen.visibleFrame()),
            scale: screen.backingScaleFactor(),
        });
    }
    anyhow::ensure!(!out.is_empty(), "no macos screen");
    Ok(out)
}

fn dict_value(dict: &CFDictionary, key: &CFString) -> Option<*const c_void> {
    let value = unsafe { dict.value((key as *const CFString).cast::<c_void>()) };
    (!value.is_null()).then_some(value)
}

fn dict_f64(dict: &CFDictionary, key: &CFString) -> Option<f64> {
    let ptr = dict_value(dict, key)?;
    let number = unsafe { &*ptr.cast::<CFType>() }.downcast_ref::<CFNumber>()?;
    number.as_f64()
}

fn dict_i64(dict: &CFDictionary, key: &CFString) -> Option<i64> {
    let ptr = dict_value(dict, key)?;
    let number = unsafe { &*ptr.cast::<CFType>() }.downcast_ref::<CFNumber>()?;
    number.as_i64()
}

fn dict_string(dict: &CFDictionary, key: &CFString) -> Option<String> {
    let ptr = dict_value(dict, key)?;
    let string = unsafe { &*ptr.cast::<CFType>() }.downcast_ref::<CFString>()?;
    Some(string.to_string())
}

fn dict_bounds(dict: &CFDictionary, key: &CFString) -> Option<RawRect> {
    let ptr = dict_value(dict, key)?;
    let bounds = unsafe { &*ptr.cast::<CFType>() }.downcast_ref::<CFDictionary>()?;
    let mut rect = objc2_core_foundation::CGRect::ZERO;
    if unsafe { CGRectMakeWithDictionaryRepresentation(Some(bounds), &mut rect) } {
        Some(RawRect::new(
            rect.origin.x,
            rect.origin.y,
            rect.size.width,
            rect.size.height,
        ))
    } else {
        None
    }
}

fn read_windows() -> Vec<RawWindow> {
    let options =
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(list) = CGWindowListCopyWindowInfo(options, kCGNullWindowID) else {
        return Vec::new();
    };
    let count = list.count() as usize;
    let mut windows = Vec::with_capacity(count);
    for index in 0..count {
        let ptr = unsafe { list.value_at_index(index as isize) };
        if ptr.is_null() {
            continue;
        }
        let Some(dict) = unsafe { &*ptr.cast::<CFType>() }.downcast_ref::<CFDictionary>() else {
            continue;
        };
        let (Some(id), Some(bounds), Some(layer), Some(owner_pid), Some(alpha)) = (
            dict_i64(dict, unsafe { kCGWindowNumber }).filter(|&id| id > 0),
            dict_bounds(dict, unsafe { kCGWindowBounds }),
            dict_i64(dict, unsafe { kCGWindowLayer }),
            dict_i64(dict, unsafe { kCGWindowOwnerPID }),
            dict_f64(dict, unsafe { kCGWindowAlpha }),
        ) else {
            continue;
        };
        windows.push(RawWindow {
            id: id as u64,
            bounds,
            layer: layer as i32,
            owner_pid: owner_pid as i32,
            alpha,
            owner_name: dict_string(dict, unsafe { kCGWindowOwnerName }),
            name: dict_string(dict, unsafe { kCGWindowName }),
        });
    }
    windows
}
