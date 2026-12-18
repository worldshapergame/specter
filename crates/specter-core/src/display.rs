//! The screen the picture is shown on: how much light each of its codes gives, and the colours of its red, green and
//! blue. Read from the colour profile Windows keeps for it; else from what the screen says of itself (its EDID, as
//! Windows' own colour management does); else it is taken to be the screen the sRGB standard (IEC 61966-2-1) has in
//! mind: sRGB's colours, at gamma 2.2.
//!
//! Specter makes its picture as linear sRGB, white being 1. What this says is how to turn that into codes so that what
//! the screen gives is that light: as a colour-managed program does, white going to the screen's white.

use std::fmt;

/// Three rows of three.
pub type Matrix = [[f64; 3]; 3];

/// How much of its most light a screen gives for a code, both from 0 to 1.
#[derive(Debug, Clone, PartialEq)]
pub enum Curve {
    /// The code to this power.
    Power(f64),
    /// The sRGB standard's piecewise one: a straight piece near black, then 2.4 with an offset.
    Piecewise,
    /// An ICC profile's parametric one (`para`): its kind, 0 to 4, and its numbers g, a, b, c, d, e, f.
    Parametric(u16, [f64; 7]),
    /// What it gives at evenly spaced codes, the first at 0 and the last at 1, as measured.
    Table(Vec<f64>),
}

impl Curve {
    /// The light given for a code.
    pub fn light(&self, code: f64) -> f64 {
        let x = code.clamp(0.0, 1.0);
        let y = match self {
            Curve::Power(power) => x.powf(*power),
            Curve::Piecewise => {
                if x <= 0.04045 {
                    x / 12.92
                } else {
                    ((x + 0.055) / 1.055).powf(2.4)
                }
            }
            Curve::Parametric(kind, [g, a, b, c, d, e, f]) => {
                let power = |base: f64| if base > 0.0 { base.powf(*g) } else { 0.0 };
                match kind {
                    0 => power(x),
                    1 => {
                        if x >= -b / a {
                            power(a * x + b)
                        } else {
                            0.0
                        }
                    }
                    2 => {
                        if x >= -b / a {
                            power(a * x + b) + c
                        } else {
                            *c
                        }
                    }
                    3 => {
                        if x >= *d {
                            power(a * x + b)
                        } else {
                            c * x
                        }
                    }
                    _ => {
                        if x >= *d {
                            power(a * x + b) + e
                        } else {
                            c * x + f
                        }
                    }
                }
            }
            Curve::Table(values) => match values.len() {
                0 => x,
                1 => values[0],
                count => {
                    let at = x * (count - 1) as f64;
                    let first = (at as usize).min(count - 2);
                    let further = at - first as f64;
                    values[first] * (1.0 - further) + values[first + 1] * further
                }
            },
        };
        if y.is_finite() { y.clamp(0.0, 1.0) } else { 0.0 }
    }
}

/// A screen as Specter shows its picture on it.
#[derive(Debug, Clone, PartialEq)]
pub struct Display {
    /// Where all this was read, for the log.
    pub source: String,
    /// From linear sRGB (white 1, of daylight D65) to the screen's own linear red, green and blue, white going to its
    /// white, as the eye gets used to that.
    pub from_srgb: Matrix,
    /// Where its red, green, blue and white lie (CIE 1931 x and y), when that is known: for the log.
    pub primaries: Option<[[f64; 2]; 4]>,
    /// The light it gives for each code, for red, green and blue.
    pub curves: [Curve; 3],
    /// How bright its white is, in candela per square metre, when its profile says so.
    pub luminance: Option<f64>,
}

/// Where sRGB's red, green, blue and white lie (ITU-R BT.709, D65).
pub const SRGB: [[f64; 2]; 4] = [[0.64, 0.33], [0.30, 0.60], [0.15, 0.06], [0.3127, 0.3290]];

/// The white of an ICC profile's connection space (D50), as ICC.1 gives it.
const D50: [f64; 3] = [0.9642, 1.0, 0.8249];

/// Bradford's cone responses, as ICC.1 adapts colours to another white with them.
const BRADFORD: Matrix =
    [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]];

pub const IDENTITY: Matrix = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

pub fn times(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|row| {
        std::array::from_fn(|column| (0..3).map(|k| a[row][k] * b[k][column]).sum())
    })
}

pub fn apply(m: &Matrix, v: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|row| (0..3).map(|k| m[row][k] * v[k]).sum())
}

pub fn inverse(m: &Matrix) -> Option<Matrix> {
    let [[a, b, c], [d, e, f], [g, h, i]] = *m;
    let cofactors = [
        [e * i - f * h, c * h - b * i, b * f - c * e],
        [f * g - d * i, a * i - c * g, c * d - a * f],
        [d * h - e * g, b * g - a * h, a * e - b * d],
    ];
    let determinant = a * cofactors[0][0] + b * cofactors[1][0] + c * cofactors[2][0];
    (determinant.abs() > 1e-12).then(|| cofactors.map(|row| row.map(|value| value / determinant)))
}

/// Of x and y, with a brightness of 1.
fn xyz_of([x, y]: [f64; 2]) -> [f64; 3] {
    [x / y, 1.0, (1.0 - x - y) / y]
}

fn xy_of([x, y, z]: [f64; 3]) -> [f64; 2] {
    let sum = x + y + z;
    if sum > 0.0 { [x / sum, y / sum] } else { [0.0, 0.0] }
}

/// From the linear red, green and blue of these primaries to CIE XYZ, white (the fourth) at a brightness of 1.
pub fn to_xyz(primaries: &[[f64; 2]; 4]) -> Option<Matrix> {
    let columns = [0, 1, 2].map(|i| xyz_of(primaries[i]));
    let unscaled: Matrix =
        std::array::from_fn(|row| std::array::from_fn(|column| columns[column][row]));
    let scales = apply(&inverse(&unscaled)?, xyz_of(primaries[3]));
    Some(std::array::from_fn(|row| {
        std::array::from_fn(|column| unscaled[row][column] * scales[column])
    }))
}

/// Takes a colour seen by an eye used to one white to the one that looks the same to an eye used to another (Bradford).
pub fn adapted(from: [f64; 3], to: [f64; 3]) -> Matrix {
    let (from, to) = (apply(&BRADFORD, from), apply(&BRADFORD, to));
    let scale =
        [[to[0] / from[0], 0.0, 0.0], [0.0, to[1] / from[1], 0.0], [0.0, 0.0, to[2] / from[2]]];
    let back = inverse(&BRADFORD).unwrap_or(IDENTITY);
    times(&back, &times(&scale, &BRADFORD))
}

/// sRGB's own, from linear sRGB to XYZ.
pub fn srgb_to_xyz() -> Matrix {
    to_xyz(&SRGB).unwrap_or(IDENTITY)
}

impl Display {
    /// An sRGB screen with this curve.
    pub fn srgb(curve: Curve, source: &str) -> Self {
        Display {
            source: source.to_owned(),
            from_srgb: IDENTITY,
            primaries: Some(SRGB),
            curves: [curve.clone(), curve.clone(), curve],
            luminance: None,
        }
    }

    /// The screen the sRGB standard has in mind, when nothing says more: its colours, at gamma 2.2.
    pub fn assumed() -> Self {
        Self::srgb(Curve::Power(2.2), "assumed: sRGB at gamma 2.2")
    }

    /// From a screen's colour profile (ICC.1, red, green and blue made by a matrix and three curves). One made only of
    /// tables (A2B0) is not read.
    pub fn from_icc(bytes: &[u8], source: &str) -> Result<Self, String> {
        let profile = Icc::new(bytes)?;
        if &bytes[16..20] != b"RGB " || &bytes[20..24] != b"XYZ " {
            return Err("not a profile of red, green and blue over XYZ".into());
        }
        let colorants = [*b"rXYZ", *b"gXYZ", *b"bXYZ"].map(|tag| profile.xyz(tag));
        let curves = [*b"rTRC", *b"gTRC", *b"bTRC"].map(|tag| profile.curve(tag));
        let (Some(r), Some(g), Some(b)) = (colorants[0], colorants[1], colorants[2]) else {
            return Err("no matrix in it (a profile of tables only is not read)".into());
        };
        let [Some(red), Some(green), Some(blue)] = curves else {
            return Err("no curves in it".into());
        };
        // (its colours as seen in D50, the profile's own white going to D50)
        let to_d50: Matrix = std::array::from_fn(|row| [r[row], g[row], b[row]]);
        let srgb_in_d50 = times(&adapted(xyz_of(SRGB[3]), D50), &srgb_to_xyz());
        let from_srgb =
            times(&inverse(&to_d50).ok_or("its colours lie on one plane")?, &srgb_in_d50);
        // Where they really lie: what adapted them to D50, undone
        let undo = match profile.matrix(*b"chad") {
            Some(chad) => inverse(&chad),
            None => profile.xyz(*b"wtpt").map(|white| adapted(D50, white)),
        }
        .unwrap_or(IDENTITY);
        let real = times(&undo, &to_d50);
        let white = apply(&undo, D50);
        let primaries = [0, 1, 2].map(|i| xy_of([real[0][i], real[1][i], real[2][i]]));
        Ok(Display {
            source: source.to_owned(),
            from_srgb,
            primaries: Some([primaries[0], primaries[1], primaries[2], xy_of(white)]),
            curves: [red, green, blue],
            luminance: profile.xyz(*b"lumi").map(|lumi| lumi[1]).filter(|lumi| *lumi > 0.0),
        })
    }

    /// From what a screen says of itself (VESA EDID 1.3 and later, base block): where its colours lie, and its gamma.
    pub fn from_edid(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 128 || bytes[..8] != [0, 255, 255, 255, 255, 255, 255, 0] {
            return Err("not an EDID".into());
        }
        if bytes[..128].iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte)) != 0 {
            return Err("its EDID does not add up".into());
        }
        let letters = u16::from_be_bytes([bytes[8], bytes[9]]);
        let letter = |shift: u16| char::from(b'A' - 1 + ((letters >> shift) & 31) as u8);
        let product = u16::from_le_bytes([bytes[10], bytes[11]]);
        let name = format!("{}{}{}{product:04X}", letter(10), letter(5), letter(0));
        // Ten bits each: the top eight in bytes 27 to 34, the lowest two in bytes 25 and 26
        let low = u16::from_le_bytes([bytes[26], bytes[25]]);
        let coordinate = |i: usize| {
            let bits = (u16::from(bytes[27 + i]) << 2) | ((low >> (14 - 2 * i)) & 3);
            f64::from(bits) / 1024.0
        };
        let read: [[f64; 2]; 4] =
            std::array::from_fn(|p| [coordinate(2 * p), coordinate(2 * p + 1)]);
        if read.iter().any(|[x, y]| *y <= 0.0 || x + y >= 1.0) {
            return Err(format!("{name}: its EDID gives no colours"));
        }
        let gamma = match bytes[23] {
            255 => 2.2,
            byte => (f64::from(byte) + 100.0) / 100.0,
        };
        // (within what ten bits can say, these are sRGB's own)
        let srgb = read
            .iter()
            .flatten()
            .zip(SRGB.iter().flatten())
            .all(|(a, b)| (a - b).abs() <= 1.5 / 1024.0);
        let from_srgb = if srgb {
            IDENTITY
        } else {
            let to_xyz =
                to_xyz(&read).ok_or_else(|| format!("{name}: its EDID colours lie on one line"))?;
            let adapt = adapted(xyz_of(SRGB[3]), xyz_of(read[3]));
            let back = inverse(&to_xyz)
                .ok_or_else(|| format!("{name}: its EDID colours lie on one line"))?;
            times(&back, &times(&adapt, &srgb_to_xyz()))
        };
        let said = if srgb { ", sRGB's colours" } else { "" };
        Ok(Display {
            source: format!("EDID of {name}{said}"),
            from_srgb,
            primaries: Some(read),
            curves: std::array::from_fn(|_| Curve::Power(gamma)),
            luminance: None,
        })
    }

    /// The screen this window is shown on, as the wish (`SPECTER_DISPLAY`) says: `auto` (or none), `piecewise` (the sRGB
    /// curve itself, as Specter had it before), `gamma2.2`, or a profile's path. Never fails: what cannot be read is
    /// told in the log, and the next way is taken.
    pub fn chosen(window: isize, wish: Option<&str>) -> Self {
        match wish.map(str::trim) {
            None | Some("" | "auto") => {}
            Some("piecewise") => {
                return Self::srgb(Curve::Piecewise, "SPECTER_DISPLAY: sRGB's piecewise curve");
            }
            Some("gamma2.2") => {
                return Self::srgb(Curve::Power(2.2), "SPECTER_DISPLAY: sRGB at gamma 2.2");
            }
            Some(path) => match std::fs::read(path) {
                Ok(bytes) => match Self::from_icc(&bytes, &format!("profile {path}")) {
                    Ok(display) => return display,
                    Err(error) => crate::say!("screen: SPECTER_DISPLAY {path}: {error}"),
                },
                Err(error) => crate::say!("screen: SPECTER_DISPLAY {path}: {error}"),
            },
        }
        Self::found(window)
    }

    #[cfg(windows)]
    fn found(window: isize) -> Self {
        let found = system::found(window);
        for note in &found.notes {
            crate::say!("screen: {note}");
        }
        found.display.unwrap_or_else(Self::assumed)
    }

    #[cfg(not(windows))]
    fn found(_window: isize) -> Self {
        Self::assumed()
    }

    /// Whether colours go through unchanged: sRGB's own.
    pub fn srgb_colours(&self) -> bool {
        self.from_srgb
            .iter()
            .flatten()
            .zip(IDENTITY.iter().flatten())
            .all(|(a, b)| (a - b).abs() < 1e-9)
    }

    /// How bright the screen's white is, in candela per square metre, when its profile says so (ICC `lumi`): the white
    /// of the appearance model's screen, where it is known.
    pub fn white_luminance(&self) -> Option<f64> {
        self.luminance
    }
}

impl fmt::Display for Display {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "screen: {}", self.source)?;
        if let Some([r, g, b, w]) = self.primaries {
            let pair = |[x, y]: [f64; 2]| format!("{x:.4} {y:.4}");
            write!(f, "; red {}, green {}, blue {}, white {}", pair(r), pair(g), pair(b), pair(w))?;
        }
        let curve = |curve: &Curve| match curve {
            Curve::Power(power) => format!("gamma {power:.2}"),
            Curve::Piecewise => "sRGB's piecewise curve".to_owned(),
            Curve::Parametric(kind, numbers) => {
                format!("parametric {kind}, gamma {:.3}", numbers[0])
            }
            Curve::Table(values) => format!("measured at {} codes", values.len()),
        };
        let [red, green, blue] = &self.curves;
        if red == green && green == blue {
            write!(f, "; {}", curve(red))?;
        } else {
            write!(f, "; red {}, green {}, blue {}", curve(red), curve(green), curve(blue))?;
        }
        if let Some(luminance) = self.luminance {
            write!(f, "; white {luminance:.0} cd/m2")?;
        }
        if !self.srgb_colours() {
            write!(f, "; colours converted from sRGB")?;
        }
        Ok(())
    }
}

/// An ICC profile's tags.
struct Icc<'a> {
    bytes: &'a [u8],
    tags: Vec<([u8; 4], usize, usize)>,
}

impl<'a> Icc<'a> {
    fn new(bytes: &'a [u8]) -> Result<Self, String> {
        if bytes.len() < 132 || &bytes[36..40] != b"acsp" {
            return Err("not an ICC profile".into());
        }
        let word = |at: usize| {
            bytes.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
        };
        let count = word(128).ok_or("cut short")?;
        let tags = (0..count.min(1000))
            .filter_map(|i| {
                let at = 132 + 12 * i;
                let name: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
                Some((name, word(at + 4)?, word(at + 8)?))
            })
            .filter(|(_, offset, size)| {
                offset.checked_add(*size).is_some_and(|end| end <= bytes.len())
            })
            .collect();
        Ok(Icc { bytes, tags })
    }

    fn tag(&self, name: [u8; 4]) -> Option<&'a [u8]> {
        let (_, offset, size) = self.tags.iter().find(|(tag, ..)| *tag == name)?;
        Some(&self.bytes[*offset..offset + size])
    }

    /// A signed number with 16 bits after the point.
    fn fixed(bytes: &[u8], at: usize) -> Option<f64> {
        let b = bytes.get(at..at + 4)?;
        Some(f64::from(i32::from_be_bytes([b[0], b[1], b[2], b[3]])) / 65536.0)
    }

    fn xyz(&self, name: [u8; 4]) -> Option<[f64; 3]> {
        let tag = self.tag(name).filter(|tag| tag.starts_with(b"XYZ "))?;
        Some([Self::fixed(tag, 8)?, Self::fixed(tag, 12)?, Self::fixed(tag, 16)?])
    }

    fn matrix(&self, name: [u8; 4]) -> Option<Matrix> {
        let tag = self.tag(name).filter(|tag| tag.starts_with(b"sf32"))?;
        let mut m = [[0.0; 3]; 3];
        for (i, value) in m.iter_mut().flatten().enumerate() {
            *value = Self::fixed(tag, 8 + 4 * i)?;
        }
        Some(m)
    }

    fn curve(&self, name: [u8; 4]) -> Option<Curve> {
        let tag = self.tag(name)?;
        let half = |at: usize| tag.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
        if tag.starts_with(b"curv") {
            let count = u32::from_be_bytes(tag.get(8..12)?.try_into().ok()?) as usize;
            return match count {
                0 => Some(Curve::Power(1.0)),
                1 => Some(Curve::Power(f64::from(half(12)?) / 256.0)),
                _ => (0..count)
                    .map(|i| half(12 + 2 * i).map(|v| f64::from(v) / 65535.0))
                    .collect::<Option<_>>()
                    .map(Curve::Table),
            };
        }
        if tag.starts_with(b"para") {
            let kind = half(8)?;
            let count = *[1, 3, 4, 5, 7].get(usize::from(kind))?;
            let mut numbers = [1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0];
            for (i, number) in numbers.iter_mut().take(count).enumerate() {
                *number = Self::fixed(tag, 12 + 4 * i)?;
            }
            return Some(Curve::Parametric(kind, numbers));
        }
        None
    }
}

/// Finding the screen of a window, and what Windows knows of it.
#[cfg(windows)]
mod system {
    use super::{Curve, Display};
    use windows_sys::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
        DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO,
        DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
        DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
        QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
    };
    use windows_sys::Win32::Foundation::{HWND, LUID};
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
        MONITORINFOEXW, MonitorFromPoint, MonitorFromWindow,
    };
    use windows_sys::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, RRF_RT_REG_BINARY, RegGetValueW,
    };
    use windows_sys::Win32::UI::ColorSystem::{
        CPST_NONE, CPST_RGB_WORKING_SPACE, CPT_ICC, ColorProfileGetDisplayDefault,
        ColorProfileGetDisplayUserScope, GetColorDirectoryW, WCS_PROFILE_MANAGEMENT_SCOPE,
    };

    pub struct Found {
        pub display: Option<Display>,
        pub notes: Vec<String>,
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn text(wide: &[u16]) -> String {
        String::from_utf16_lossy(&wide[..wide.iter().position(|c| *c == 0).unwrap_or(wide.len())])
    }

    /// The screen the window is on: which output of which card shows it, and its device path.
    pub fn monitor(window: isize) -> isize {
        // SAFETY: both only read; a window that is gone gives the nearest screen or the first.
        unsafe {
            if window != 0 {
                MonitorFromWindow(window as HWND, MONITOR_DEFAULTTONEAREST) as isize
            } else {
                MonitorFromPoint(
                    windows_sys::Win32::Foundation::POINT { x: 0, y: 0 },
                    MONITOR_DEFAULTTOPRIMARY,
                ) as isize
            }
        }
    }

    struct Target {
        adapter: LUID,
        source: u32,
        path: String,
        managed: bool,
    }

    fn target(window: isize) -> Result<Target, String> {
        let monitor = monitor(window);
        // SAFETY: every structure is as large as it says, and lives through each call.
        unsafe {
            let mut info: MONITORINFOEXW = std::mem::zeroed();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(monitor as _, (&raw mut info).cast::<MONITORINFO>()) == 0 {
                return Err("Windows does not say which screen the game is on".into());
            }
            let device = text(&info.szDevice);
            let (mut paths, mut modes) = (0u32, 0u32);
            if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) != 0 {
                return Err("Windows does not list its screens".into());
            }
            let mut path_list = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
            let mut mode_list: Vec<DISPLAYCONFIG_MODE_INFO> =
                vec![std::mem::zeroed(); modes as usize];
            let listed = QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut paths,
                path_list.as_mut_ptr(),
                &mut modes,
                mode_list.as_mut_ptr(),
                std::ptr::null_mut(),
            );
            if listed != 0 {
                return Err("Windows does not list its screens".into());
            }
            for path in &path_list[..paths as usize] {
                let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                    header: header(
                        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                        size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(),
                        path.sourceInfo.adapterId,
                        path.sourceInfo.id,
                    ),
                    ..Default::default()
                };
                if DisplayConfigGetDeviceInfo(&mut source.header) != 0
                    || text(&source.viewGdiDeviceName) != device
                {
                    continue;
                }
                let (adapter, id) = (path.targetInfo.adapterId, path.targetInfo.id);
                let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
                name.header = header(
                    DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                    size_of_val(&name),
                    adapter,
                    id,
                );
                if DisplayConfigGetDeviceInfo(&mut name.header) != 0 {
                    return Err("Windows does not name the screen".into());
                }
                let mut color = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO::default();
                color.header = header(
                    DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                    size_of_val(&color),
                    adapter,
                    id,
                );
                // (bit 1: advanced colour is on: high dynamic range, or Auto Color Management of a usual screen)
                let managed = DisplayConfigGetDeviceInfo(&mut color.header) == 0
                    && color.Anonymous.value & 2 != 0;
                return Ok(Target {
                    adapter: path.sourceInfo.adapterId,
                    source: path.sourceInfo.id,
                    path: text(&name.monitorDevicePath),
                    managed,
                });
            }
            Err(format!("{device} is not among the screens Windows lists"))
        }
    }

    fn header(kind: i32, size: usize, adapter: LUID, id: u32) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
        DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: kind, size: size as u32, adapterId: adapter, id }
    }

    /// The file of the profile Windows uses for that screen, if one was given to it.
    fn profile(target: &Target) -> Option<std::path::PathBuf> {
        // SAFETY: Windows hands over a string of its own, freed here with LocalFree as its documentation says.
        unsafe {
            let mut scope: WCS_PROFILE_MANAGEMENT_SCOPE = 0;
            if ColorProfileGetDisplayUserScope(target.adapter, target.source, &mut scope) < 0 {
                return None;
            }
            let mut name = std::ptr::null_mut();
            let found = [CPST_NONE, CPST_RGB_WORKING_SPACE].into_iter().any(|kind| {
                let asked = ColorProfileGetDisplayDefault(
                    scope,
                    target.adapter,
                    target.source,
                    CPT_ICC,
                    kind,
                    &mut name,
                );
                asked >= 0 && !name.is_null()
            });
            if !found {
                return None;
            }
            let length = (0..).take_while(|i| *name.add(*i) != 0).count();
            let file = String::from_utf16_lossy(std::slice::from_raw_parts(name, length));
            windows_sys::Win32::Foundation::LocalFree(name.cast());
            let mut folder = [0u16; 260];
            let mut size = size_of_val(&folder) as u32;
            if GetColorDirectoryW(std::ptr::null(), folder.as_mut_ptr(), &mut size) == 0 {
                return None;
            }
            Some(std::path::Path::new(&text(&folder)).join(file))
        }
    }

    /// What the screen says of itself, as Windows keeps it, from a device path such as
    /// `\\?\DISPLAY#SAM0B32#5&11607ceb&0&UID4352#{e6f07b5f-…}`.
    fn edid(path: &str) -> Option<Vec<u8>> {
        let parts: Vec<&str> = path.trim_start_matches(r"\\?\").split('#').collect();
        let [kind, model, instance, ..] = parts[..] else { return None };
        let key = wide(&format!(
            r"SYSTEM\CurrentControlSet\Enum\{kind}\{model}\{instance}\Device Parameters"
        ));
        let value = wide("EDID");
        let mut bytes = vec![0u8; 512];
        let mut size = bytes.len() as u32;
        // SAFETY: the buffer is as large as said.
        let result = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_BINARY,
                std::ptr::null_mut(),
                bytes.as_mut_ptr().cast(),
                &mut size,
            )
        };
        (result == 0).then(|| {
            bytes.truncate(size as usize);
            bytes
        })
    }

    pub fn found(window: isize) -> Found {
        let mut notes = Vec::new();
        let target = match target(window) {
            Ok(target) => target,
            Err(error) => {
                notes.push(error);
                return Found { display: None, notes };
            }
        };
        if target.managed {
            // Windows itself shows sRGB on such a screen, reading it with the piecewise curve
            let source = "Windows manages colour on it (HDR or Auto Color Management): sRGB as Windows reads it";
            return Found { display: Some(Display::srgb(Curve::Piecewise, source)), notes };
        }
        if let Some(file) = profile(&target) {
            match std::fs::read(&file) {
                Ok(bytes) => {
                    match Display::from_icc(&bytes, &format!("profile {}", file.display())) {
                        // (a profile that only says "sRGB" says nothing of this screen)
                        Ok(display) if !only_srgb(&display) => {
                            return Found { display: Some(display), notes };
                        }
                        Ok(_) => notes.push(format!(
                            "{} says only sRGB, not how this screen is",
                            file.display()
                        )),
                        Err(error) => notes.push(format!("{}: {error}", file.display())),
                    }
                }
                Err(error) => notes.push(format!("{}: {error}", file.display())),
            }
        }
        match edid(&target.path).map(|bytes| Display::from_edid(&bytes)) {
            Some(Ok(display)) => Found { display: Some(display), notes },
            Some(Err(error)) => {
                notes.push(error);
                Found { display: None, notes }
            }
            None => {
                notes.push(format!("no EDID for {}", target.path));
                Found { display: None, notes }
            }
        }
    }

    /// sRGB's colours with sRGB's curve: the working-space profile, which describes no screen.
    fn only_srgb(display: &Display) -> bool {
        let colours = display.from_srgb.iter().flatten().zip(super::IDENTITY.iter().flatten());
        let curve = |curve: &Curve| {
            (1..=16).all(|i| {
                let code = f64::from(i) / 16.0;
                (curve.light(code) - Curve::Piecewise.light(code)).abs() < 0.002
            })
        };
        colours.into_iter().all(|(a, b)| (a - b).abs() < 0.01) && display.curves.iter().all(curve)
    }
}

/// Which screen the window is on now: a number that changes when it is moved to another (0 where that is not known).
pub fn monitor(window: isize) -> isize {
    #[cfg(windows)]
    {
        system::monitor(window)
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The user's own screen's EDID, as Windows keeps it.
    const SAMSUNG: [&str; 4] = [
        "00ffffffffffff004c2d320b000000002c17010380351e780aee91a3544c9926",
        "0f5054bdee0081c00101010101010101010101010101662156aa51001e30468f",
        "33005f592100001e011d007251d01e206e2855005f592100001e000000fd0018",
        "4b0f4417000a202020202020000000fc0053414d53554e470a20202020200137",
    ];

    fn bytes(hex: [&str; 4]) -> Vec<u8> {
        let hex = hex.concat();
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn samsung_says_srgb_at_2_2() {
        let display = Display::from_edid(&bytes(SAMSUNG)).unwrap();
        assert_eq!(display.from_srgb, IDENTITY);
        assert_eq!(display.curves[0], Curve::Power(2.2));
        assert!(display.source.contains("SAM0B32"), "{}", display.source);
        let [r, g, b, w] = display.primaries.unwrap();
        assert!(
            (r[0] - 0.6396).abs() < 1e-3
                && (g[1] - 0.5996).abs() < 1e-3
                && (b[0] - 0.1504).abs() < 1e-3
        );
        assert!((w[0] - 0.3125).abs() < 1e-3 && (w[1] - 0.3291).abs() < 1e-3);
    }

    #[test]
    fn edid_of_a_wide_screen_converts() {
        let mut edid = bytes(SAMSUNG);
        // Display P3's green (0.265, 0.690) in place of sRGB's
        let (x, y) = ((0.265f64 * 1024.0).round() as u16, (0.690f64 * 1024.0).round() as u16);
        edid[29] = (x >> 2) as u8;
        edid[30] = (y >> 2) as u8;
        edid[25] = (edid[25] & 0xF0) | ((x & 3) << 2) as u8 | (y & 3) as u8;
        let sum = edid[..127].iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte));
        edid[127] = 0u8.wrapping_sub(sum);
        let display = Display::from_edid(&edid).unwrap();
        assert!(!display.srgb_colours());
        // White stays white, and sRGB's green needs some red and blue of a wider screen
        let white = apply(&display.from_srgb, [1.0; 3]);
        assert!(white.iter().all(|c| (c - 1.0).abs() < 1e-9), "{white:?}");
        let green = apply(&display.from_srgb, [0.0, 1.0, 0.0]);
        assert!(green[0] > 0.05 && green[2] > 0.02, "{green:?}");
    }

    #[test]
    fn broken_edid_is_refused() {
        let mut edid = bytes(SAMSUNG);
        edid[40] ^= 1;
        assert!(Display::from_edid(&edid).is_err());
        assert!(Display::from_edid(&[0; 16]).is_err());
    }

    /// Windows' own sRGB profile: sRGB's colours (through D50) and its piecewise curve.
    #[cfg(windows)]
    #[test]
    fn windows_srgb_profile_reads_as_srgb() {
        let Ok(bytes) =
            std::fs::read(r"C:\Windows\System32\spool\drivers\color\sRGB Color Space Profile.icm")
        else {
            return;
        };
        let display = Display::from_icc(&bytes, "test").unwrap();
        for (a, b) in display.from_srgb.iter().flatten().zip(IDENTITY.iter().flatten()) {
            assert!((a - b).abs() < 2e-3, "{:?}", display.from_srgb);
        }
        for i in 0..=20 {
            let code = f64::from(i) / 20.0;
            let off = display.curves[1].light(code) - Curve::Piecewise.light(code);
            assert!(off.abs() < 2e-3, "{code}: {off}");
        }
        let [r, _, _, w] = display.primaries.unwrap();
        assert!(
            (r[0] - 0.64).abs() < 2e-3 && (w[0] - 0.3127).abs() < 2e-3,
            "{:?}",
            display.primaries
        );
    }

    /// Whatever screen this computer has: found without failing, and told.
    #[test]
    fn this_computer() {
        let display = Display::chosen(0, None);
        println!("{display}");
        assert!(display.curves.iter().all(|curve| curve.light(1.0) > 0.99));
    }

    #[test]
    fn curves_of_profiles() {
        // sRGB's own as a parametric curve of kind 3
        let srgb =
            Curve::Parametric(3, [2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045, 0.0, 0.0]);
        for i in 0..=50 {
            let code = f64::from(i) / 50.0;
            assert!((srgb.light(code) - Curve::Piecewise.light(code)).abs() < 1e-6);
        }
        let table = Curve::Table(vec![0.0, 0.25, 1.0]);
        assert!((table.light(0.25) - 0.125).abs() < 1e-9);
        assert_eq!(Curve::Power(2.2).light(0.0), 0.0);
        assert_eq!(Curve::Power(2.2).light(1.0), 1.0);
    }

    #[test]
    fn srgb_through_its_own_matrix() {
        let m = srgb_to_xyz();
        // (the usual rounded numbers of IEC 61966-2-1)
        assert!((m[1][1] - 0.7152).abs() < 1e-4 && (m[0][0] - 0.4124).abs() < 1e-4, "{m:?}");
        let white = apply(&m, [1.0; 3]);
        assert!((white[0] - 0.9505).abs() < 1e-3 && (white[2] - 1.089).abs() < 1e-3);
    }
}
