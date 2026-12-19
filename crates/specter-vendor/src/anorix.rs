//! Anorix: Specter's own runtime that cleans and upscales the traced picture on any card, with or without NVIDIA's
//! Ray Reconstruction. Its files are not in this repository: it is the folder `anorix` beside Specter's DLLs, which
//! Specter finds on its own, holding `anorix_bridge.dll`, `specter-anorix-helper.exe` and the runtime they use.
//! Specter loads the bridge when it runs and starts the helper, which does the work in a process of its own, given its
//! folder. Each picture goes to it as linear RGBA half floats (8 bytes a pixel) and comes back the same way.

use std::path::PathBuf;

/// The bridge Specter loads, and the helper it starts.
pub const BRIDGE: &str = "anorix_bridge.dll";
pub const HELPER: &str = "specter-anorix-helper.exe";
/// What `SpecterAnorixInfo` is, as the bridge fills it.
pub const INFO: usize = 292;
/// Where its words are in it (after its numbers).
const WORDS: usize = 36;

/// Who cleans: Anorix where chosen, or only where the card has no Ray Reconstruction of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    Auto,
    On,
    Off,
}

/// What was chosen of Anorix: when, whether each picture passes through it twice, and its own settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choice {
    pub when: When,
    pub twice: bool,
    /// Anorix's `detail` (0: the traced picture, 1: Anorix's own).
    pub detail: f32,
    /// Anorix's `colour` (0: the game's hue, 1: Anorix's).
    pub colour: f32,
    /// Anorix's `preset`, 1 to 8.
    pub mode: u32,
}

impl Default for Choice {
    fn default() -> Self {
        Choice { when: When::Auto, twice: false, detail: 1.0, colour: 1.0, mode: 1 }
    }
}

impl Choice {
    /// From `SPECTER_ANORIX` (auto, on, off), `SPECTER_ANORIX_STACK` (2: twice), and Anorix's own
    /// `SPECTER_ANORIX_DETAIL`, `SPECTER_ANORIX_COLOUR` and `SPECTER_ANORIX_MODE`.
    pub fn from_words(find: impl Fn(&str) -> Option<String>) -> Self {
        let usual = Choice::default();
        let number = |name: &str, usual: f32, low: f32, high: f32| {
            find(name)
                .and_then(|text| text.trim().parse::<f32>().ok())
                .filter(|value| value.is_finite())
                .map_or(usual, |value| value.clamp(low, high))
        };
        Choice {
            when: match find("SPECTER_ANORIX").as_deref() {
                Some("on") => When::On,
                Some("off") => When::Off,
                _ => usual.when,
            },
            twice: find("SPECTER_ANORIX_STACK").as_deref() == Some("2"),
            detail: number("SPECTER_ANORIX_DETAIL", usual.detail, 0.0, 1.0),
            colour: number("SPECTER_ANORIX_COLOUR", usual.colour, 0.0, 3.0),
            mode: number("SPECTER_ANORIX_MODE", usual.mode as f32, 1.0, 8.0).round() as u32,
        }
    }
}

/// Its folder: `anorix` next to Specter's own DLLs. (`SPECTER_ANORIX_DIR` names it in tests and tools.)
pub fn folders() -> Vec<PathBuf> {
    let named = specter_settings::var("SPECTER_ANORIX_DIR")
        .filter(|dir| !dir.trim().is_empty())
        .map(PathBuf::from);
    named.into_iter().chain([specter_core::home::dir().join("anorix")]).collect()
}

/// What the bridge says of the last step: status 0 where it went well, else its words on why not.
#[repr(C)]
pub struct Info([u8; INFO]);

impl Default for Info {
    fn default() -> Self {
        Info([0; INFO])
    }
}

impl Info {
    /// 0: its network is still loading (the picture comes back as it was given), 1: running, 2: it did not work.
    pub fn status(&self) -> u32 {
        u32::from_le_bytes([self.0[0], self.0[1], self.0[2], self.0[3]])
    }

    pub fn text(&self) -> String {
        let words = &self.0[WORDS..];
        let end = words.iter().position(|&b| b == 0).unwrap_or(words.len());
        String::from_utf8_lossy(&words[..end]).trim().to_owned()
    }
}

#[cfg(not(windows))]
mod inner {
    use super::*;

    pub struct Session;

    impl Session {
        /// Takes seconds: for a thread of its own.
        pub fn start(_mode: u32) -> Result<Self, String> {
            let _ = folders();
            let _ = Choice::default();
            Err("Anorix is only on Windows for now".into())
        }

        /// One pass over one picture, in linear RGBA half floats, `src` to `dst`. `arg` 0 takes its direct path
        /// (1 asks for its queued path, which asks the NVIDIA driver for a shared fence it refuses); `aux` is the
        /// picture the bridge takes beside it (4 bytes a pixel).
        pub fn step(
            &mut self,
            _: &[u8],
            _: &mut [u8],
            _: u32,
            _: u32,
            _: &[u16],
            _: i32,
        ) -> Result<Info, String> {
            match *self {}
        }
    }
}

#[cfg(windows)]
mod inner {
    use super::*;
    use std::ffi::{CStr, CString, c_char, c_void};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    const LOAD_WITH_ALTERED_SEARCH_PATH: u32 = 0x0000_0008;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExW(file: *const u16, other: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
        fn FreeLibrary(module: *mut c_void) -> i32;
        fn CreateJobObjectW(security: *const c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(
            job: *mut c_void,
            class: i32,
            limits: *const JobLimits,
            size: u32,
        ) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    const JOB_EXTENDED_LIMITS: i32 = 9;
    const JOB_ENDS_WITH_ITS_HANDLE: u32 = 0x2000;

    /// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`, of which only the flags are used.
    #[repr(C)]
    #[derive(Default)]
    struct JobLimits {
        times: [i64; 2],
        flags: u32,
        working_sets: [usize; 2],
        processes: u32,
        affinity: usize,
        classes: [u32; 2],
        transfers: [u64; 6],
        memory: [usize; 4],
    }

    /// Windows ends the helper when this goes, which it does with the game however the game ends: a helper left behind
    /// kept the game's log files open and the card's memory taken.
    struct Leash(*mut c_void);

    // SAFETY: a handle to a job, which any thread may close.
    unsafe impl Send for Leash {}

    impl Leash {
        fn on(helper: &Child) -> Option<Leash> {
            use std::os::windows::io::AsRawHandle;
            let limits = JobLimits { flags: JOB_ENDS_WITH_ITS_HANDLE, ..JobLimits::default() };
            // SAFETY: the limits are what that class of them is, and live through the call; both handles are live.
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if job.is_null() {
                    return None;
                }
                let leash = Leash(job);
                let size = size_of::<JobLimits>() as u32;
                let held = SetInformationJobObject(job, JOB_EXTENDED_LIMITS, &limits, size) != 0
                    && AssignProcessToJobObject(job, helper.as_raw_handle()) != 0;
                held.then_some(leash)
            }
        }
    }

    impl Drop for Leash {
        fn drop(&mut self) {
            // SAFETY: the handle is this one's own.
            unsafe { CloseHandle(self.0) };
        }
    }

    // anorix_bridge.dll
    type OpenHdr = unsafe extern "C" fn(u32, u32, *const u16) -> i32;
    type StepHdr =
        unsafe extern "C" fn(*const u8, u32, u32, *const u16, i32, *mut u8, *mut Info) -> i32;
    type GetInfo = unsafe extern "C" fn(*mut Info) -> i32;
    type LastError = unsafe extern "C" fn() -> *const c_char;
    type Close = unsafe extern "C" fn();

    fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
        text.encode_wide().chain(Some(0)).collect()
    }

    struct Bridge {
        module: *mut c_void,
        open_hdr: OpenHdr,
        step_hdr: StepHdr,
        get_info: GetInfo,
        last_error: LastError,
        close: Close,
    }

    // SAFETY: the bridge's own calls are serialised by `&mut Session`, which is the only caller.
    unsafe impl Send for Bridge {}

    impl Bridge {
        fn load(dir: &std::path::Path) -> Result<Self, String> {
            let path = dir.join(BRIDGE);
            let file = wide(path.as_os_str());
            // SAFETY: the name is a C string that lives through the call.
            let module = unsafe {
                LoadLibraryExW(file.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH)
            };
            if module.is_null() {
                return Err(format!("{} could not load", path.display()));
            }
            let find = |name: &str| -> Result<*mut c_void, String> {
                let name = CString::new(name).map_err(|error| error.to_string())?;
                // SAFETY: the module is loaded and the name is a C string.
                let found = unsafe { GetProcAddress(module, name.as_ptr().cast::<u8>()) };
                if found.is_null() { Err(format!("{BRIDGE} has no {name:?}")) } else { Ok(found) }
            };
            // SAFETY: each is a function of the bridge's own C interface, called with what it declares.
            unsafe {
                let loaded = (|| {
                    // SAFETY: a pointer to a function of that signature, as the bridge exports it.
                    let open_hdr: OpenHdr = std::mem::transmute(find("specter_anorix_open_hdr")?);
                    let step_hdr: StepHdr = std::mem::transmute(find("specter_anorix_step_hdr")?);
                    let get_info: GetInfo = std::mem::transmute(find("specter_anorix_get_info")?);
                    let last_error: LastError =
                        std::mem::transmute(find("specter_anorix_last_error")?);
                    let close: Close = std::mem::transmute(find("specter_anorix_close")?);
                    Ok(Bridge { module, open_hdr, step_hdr, get_info, last_error, close })
                })();
                if loaded.is_err() {
                    FreeLibrary(module);
                }
                loaded
            }
        }
    }

    impl Drop for Bridge {
        fn drop(&mut self) {
            // SAFETY: nothing of its is called any more, and each session closes before its bridge goes.
            unsafe { FreeLibrary(self.module) };
        }
    }

    pub struct Session {
        bridge: Bridge,
        helper: Option<Child>,
        _leash: Option<Leash>,
        /// The folder, as the bridge wants it: wide and ended by a 0.
        folder: Vec<u16>,
        /// The size it is open for, where it is.
        open: Option<[u32; 2]>,
    }

    impl Session {
        /// Takes seconds: for a thread of its own. Finds its folder, loads the bridge and starts the helper, which
        /// is told Anorix's preset (`mode`, 1 to 8) as `ANORIX_PRESET`.
        pub fn start(mode: u32) -> Result<Self, String> {
            let folders = folders();
            let Some(dir) =
                folders.iter().find(|dir| dir.join(BRIDGE).is_file() && dir.join(HELPER).is_file())
            else {
                let looked: Vec<_> = folders.iter().map(|dir| dir.display().to_string()).collect();
                return Err(format!("{BRIDGE} and {HELPER} are not in {}", looked.join(" or ")));
            };
            // (the bridge finds its helper when it loads: the helper is started first, then the bridge)
            // (one may be running already, from a game that did not close it, and it holds the log the game writes:
            //  close it first, so this session's helper is the one that answers, started the way it is needed)
            let _ = Command::new("taskkill")
                .args(["/F", "/IM", HELPER])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .status();
            // (it says in its log beside its cache when it is ready to answer; opening before that races it)
            // (start the log empty: the helper truncates it, so an old, longer log would hide the new "helper ready")
            let log = dir.join("cache").join("anorix_helper.log");
            let _ = std::fs::write(&log, b"");
            let before = 0u64;
            // (`ANORIXNR_LINEAR_CPU_WAIT`: the queued "linear" path waits on the CPU for the network instead of asking
            //  the driver to signal a shared fence, which NVIDIA's driver refuses for the fence the helper shares)
            let helper = Command::new(dir.join(HELPER))
                .arg(dir)
                .current_dir(dir)
                .env("ANORIXNR_LINEAR_CPU_WAIT", "1")
                .env("ANORIX_PRESET", mode.to_string())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .ok();
            let leash = helper.as_ref().and_then(Leash::on);
            if helper.is_some() {
                let started = Instant::now();
                loop {
                    let fresh = std::fs::read(&log)
                        .ok()
                        .filter(|bytes| bytes.len() as u64 > before)
                        .map(|bytes| {
                            String::from_utf8_lossy(&bytes[before as usize..]).into_owned()
                        })
                        .unwrap_or_default();
                    let ready = fresh.contains("helper ready");
                    let stopped = fresh.contains("helper exit")
                        || fresh.contains("could not")
                        || fresh.contains("failed");
                    if ready || stopped || started.elapsed() > Duration::from_secs(30) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            let bridge = Bridge::load(dir)?;
            Ok(Session { bridge, helper, _leash: leash, folder: wide(dir.as_os_str()), open: None })
        }

        fn last_error(&self) -> String {
            // SAFETY: the bridge answers with its message, a C string.
            let words = unsafe { CStr::from_ptr((self.bridge.last_error)()) }
                .to_string_lossy()
                .into_owned();
            if words.is_empty() { "it gave no reason".into() } else { words }
        }

        fn close(&mut self) {
            if self.open.take().is_some() {
                // SAFETY: it was opened by this session, and this is its one closer.
                unsafe { (self.bridge.close)() };
            }
        }

        /// One pass over one picture, in linear RGBA half floats, `src` to `dst`. `arg` is 0 for its direct path, 1 for
        /// its queued path (which needs the helper started with `ANORIXNR_LINEAR_CPU_WAIT=1` on NVIDIA's driver); `aux`
        /// is the picture the bridge takes beside it (4 bytes a pixel).
        pub fn step(
            &mut self,
            src: &[u8],
            dst: &mut [u8],
            width: u32,
            height: u32,
            aux: &[u16],
            arg: i32,
        ) -> Result<Info, String> {
            let need = width as usize * height as usize * 8;
            if src.len() < need
                || dst.len() < need
                || aux.len() < width as usize * height as usize * 2
            {
                return Err("a picture of the wrong size".into());
            }
            if self.open != Some([width, height]) {
                self.close();
                let started = Instant::now();
                loop {
                    // SAFETY: the folder is wide and ended by a 0, and the size is valid.
                    let code =
                        unsafe { (self.bridge.open_hdr)(width, height, self.folder.as_ptr()) };
                    if code == 0 {
                        self.open = Some([width, height]);
                        break;
                    }
                    let why = self.last_error();
                    if started.elapsed() > Duration::from_secs(30) {
                        return Err(format!("its helper would not open {width}x{height}: {why}"));
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
            let mut info = Info::default();
            // SAFETY: all three pictures hold a whole one, and the info is the bridge's own size.
            let code = unsafe {
                (self.bridge.step_hdr)(
                    src.as_ptr(),
                    width,
                    height,
                    aux.as_ptr(),
                    arg,
                    dst.as_mut_ptr(),
                    &mut info,
                )
            };
            if code < 0 {
                return Err(self.last_error());
            }
            let _ = self.bridge.get_info;
            Ok(info)
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            self.close();
            // (its leash goes after this, which ends what it may have started itself)
            if let Some(mut helper) = self.helper.take() {
                let _ = helper.kill();
                let _ = helper.wait();
            }
        }
    }
}

pub use inner::Session;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_layout() {
        assert_eq!(size_of::<Info>(), INFO);
        let mut raw = [0u8; INFO];
        raw[0] = 2;
        raw[WORDS..WORDS + 5].copy_from_slice(b"hello");
        let info = Info(raw);
        assert_eq!(info.status(), 2);
        assert_eq!(info.text(), "hello");
        assert_eq!(Info::default().status(), 0);
        assert_eq!(Info::default().text(), "");
    }

    #[test]
    #[ignore = "needs the Anorix folder (SPECTER_ANORIX_DIR)"]
    fn bridge_round_trip() {
        let mut session = Session::start(1).expect("its folder");
        let (width, height) = (128u32, 64u32);
        let pixels = (width * height) as usize;
        let src = vec![0u8; pixels * 8];
        let mut dst = vec![0u8; pixels * 8];
        let aux = vec![0u16; pixels * 2];
        let info = session.step(&src, &mut dst, width, height, &aux, 1).expect("a step");
        eprintln!("Anorix status {}: {}", info.status(), info.text());
        // (a second picture of the same size, as a game's next frame)
        let _ = session.step(&src, &mut dst, width, height, &aux, 0).expect("a second step");
    }

    #[test]
    fn words() {
        let with = |name: &'static str, value: &'static str| {
            Choice::from_words(move |asked| (asked == name).then(|| value.to_owned()))
        };
        let usual = Choice::default();
        assert_eq!(with("SPECTER_ANORIX", "on"), Choice { when: When::On, ..usual });
        assert_eq!(with("SPECTER_ANORIX", "off"), Choice { when: When::Off, ..usual });
        assert_eq!(with("SPECTER_ANORIX_STACK", "2"), Choice { twice: true, ..usual });
        assert_eq!(with("SPECTER_ANORIX_DETAIL", "0.5"), Choice { detail: 0.5, ..usual });
        assert_eq!(with("SPECTER_ANORIX_COLOUR", "1.5"), Choice { colour: 1.5, ..usual });
        assert_eq!(with("SPECTER_ANORIX_MODE", "4"), Choice { mode: 4, ..usual });
        assert_eq!(with("SPECTER_ANORIX_MODE", "99").mode, 8);
        assert_eq!(Choice::from_words(|_| None), usual);
    }
}
