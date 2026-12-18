//! The screen a window is on: how many times a second it shows a new picture. Read from the system each time it is
//! asked, never assumed; Wine answers the same calls on Linux.

use crate::pace;

/// Where a rate was read from, for the log and the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The display configuration: exact, as a fraction (59.94 is 60000 / 1001).
    Exact,
    /// The display mode: whole numbers only.
    Mode,
    /// Nothing answered.
    Guess,
}

/// What a screen is assumed to show where nothing says.
pub const GUESS: f64 = 60.0;

/// The refresh rate of the screen that holds most of `window` (a window handle; 0: the main screen).
#[cfg(windows)]
pub fn refresh(window: isize) -> (f64, Source) {
    // SAFETY: plain queries of the system's; every buffer is as long as it says.
    unsafe { windows::refresh(window) }.unwrap_or((GUESS, Source::Guess))
}

#[cfg(not(windows))]
pub fn refresh(_window: isize) -> (f64, Source) {
    (GUESS, Source::Guess)
}

#[cfg(windows)]
mod windows {
    use super::{Source, pace};
    use windows_sys::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_MODE_INFO,
        DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME, DisplayConfigGetDeviceInfo,
        GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW,
        MONITOR_DEFAULTTOPRIMARY, MONITORINFOEXW, MonitorFromWindow,
    };

    pub unsafe fn refresh(window: isize) -> Option<(f64, Source)> {
        // SAFETY: by the caller's word.
        unsafe {
            let monitor = MonitorFromWindow(window as _, MONITOR_DEFAULTTOPRIMARY);
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(monitor, (&raw mut info).cast()) == 0 {
                return None;
            }
            let name = info.szDevice;
            if let Some(rate) = configured(&name) {
                return Some((rate, Source::Exact));
            }
            let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
            if EnumDisplaySettingsW(name.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode) != 0
                && let Some(rate) = pace::rate(mode.dmDisplayFrequency, 1)
            {
                return Some((rate, Source::Mode));
            }
            None
        }
    }

    /// The exact rate of the active path whose source is the screen of this name.
    unsafe fn configured(name: &[u16; 32]) -> Option<f64> {
        // SAFETY: the buffers are as long as the system asked for.
        unsafe {
            let (mut paths, mut modes) = (0u32, 0u32);
            if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) != 0 {
                return None;
            }
            let mut path_list = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
            let mut mode_list = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
            let found = QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut paths,
                path_list.as_mut_ptr(),
                &mut modes,
                mode_list.as_mut_ptr(),
                std::ptr::null_mut(),
            );
            if found != 0 {
                return None;
            }
            path_list.truncate(paths as usize);
            path_list.iter().find_map(|path| {
                let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
                source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
                source.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
                source.header.adapterId = path.sourceInfo.adapterId;
                source.header.id = path.sourceInfo.id;
                if DisplayConfigGetDeviceInfo(&mut source.header) != 0 {
                    return None;
                }
                let same = source
                    .viewGdiDeviceName
                    .iter()
                    .take_while(|&&c| c != 0)
                    .eq(name.iter().take_while(|&&c| c != 0));
                let rate = path.targetInfo.refreshRate;
                same.then(|| pace::rate(rate.Numerator, rate.Denominator)).flatten()
            })
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn some_rate() {
        let (rate, _) = super::refresh(0);
        assert!((10.0..=2000.0).contains(&rate));
    }
}
