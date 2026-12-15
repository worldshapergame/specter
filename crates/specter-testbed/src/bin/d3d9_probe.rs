//! Draws a few frames with one d3d9.dll, in a window that is never shown, and saves what came out as a BMP.
//! `d3d9_probe C:\Windows\System32\d3d9.dll a.bmp` then the same with Specter's shows whether the two agree.

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dll, out] = args.as_slice() else {
        eprintln!("d3d9_probe <d3d9.dll> <out.bmp>");
        std::process::exit(2);
    };
    if let Err(error) = windows_only::run(dll, out) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Direct3D 9 is Windows only");
}

#[cfg(windows)]
mod windows_only {
    use std::ffi::c_void;
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Direct3D9::*;
    use windows::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WS_POPUP};
    use windows::core::{HRESULT, HSTRING, Interface, Result, s, w};

    const WIDTH: u32 = 640;
    const HEIGHT: u32 = 360;

    #[repr(C)]
    struct Vertex {
        x: f32,
        y: f32,
        z: f32,
        w: f32,
        color: u32,
    }

    pub fn run(dll: &str, out: &str) -> Result<()> {
        // SAFETY: plain Win32 and Direct3D 9 calls, each with arguments that outlive it.
        unsafe {
            let path = std::path::absolute(dll).map_err(|_| windows::core::Error::from_thread())?;
            let module = LoadLibraryExW(
                &HSTRING::from(path.as_os_str()),
                None,
                LOAD_WITH_ALTERED_SEARCH_PATH,
            )?;
            type Create = unsafe extern "system" fn(u32, *mut *mut c_void) -> HRESULT;
            let create = GetProcAddress(module, s!("Direct3DCreate9Ex"))
                .ok_or_else(windows::core::Error::from_thread)?;
            let create: Create = std::mem::transmute(create);
            let mut raw = std::ptr::null_mut();
            create(D3D_SDK_VERSION, &mut raw).ok()?;
            let d3d = IDirect3D9Ex::from_raw(raw);

            let size = (WIDTH as i32, HEIGHT as i32);
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("Specter probe"),
                WS_POPUP,
                0,
                0,
                size.0,
                size.1,
                None,
                None,
                None,
                None,
            )?;
            let mut parameters = D3DPRESENT_PARAMETERS {
                BackBufferWidth: WIDTH,
                BackBufferHeight: HEIGHT,
                BackBufferFormat: D3DFMT_X8R8G8B8,
                BackBufferCount: 1,
                SwapEffect: D3DSWAPEFFECT_DISCARD,
                hDeviceWindow: window,
                Windowed: true.into(),
                PresentationInterval: D3DPRESENT_INTERVAL_IMMEDIATE as u32,
                ..Default::default()
            };
            let mut device = None;
            d3d.CreateDevice(
                D3DADAPTER_DEFAULT,
                D3DDEVTYPE_HAL,
                window,
                D3DCREATE_HARDWARE_VERTEXPROCESSING as u32,
                &mut parameters,
                &mut device,
            )?;
            let device = device.ok_or_else(windows::core::Error::from_thread)?;

            for _ in 0..8 {
                draw(&device)?;
                device.Present(
                    std::ptr::null(),
                    std::ptr::null(),
                    HWND::default(),
                    std::ptr::null(),
                )?;
            }
            draw(&device)?;
            save(&device, out)
        }
    }

    unsafe fn draw(device: &IDirect3DDevice9) -> Result<()> {
        let at = |x: f32, y: f32, color| Vertex { x, y, z: 0.5, w: 1.0, color };
        let corners = [
            at(320.0, 30.0, 0xFFFF_2010),
            at(600.0, 330.0, 0xFF10_FF20),
            at(40.0, 330.0, 0xFF20_10FF),
        ];
        // SAFETY: the vertices are three corners of the format set before the draw.
        unsafe {
            device.Clear(0, std::ptr::null(), D3DCLEAR_TARGET as u32, 0xFF20_3040, 1.0, 0)?;
            device.BeginScene()?;
            device.SetRenderState(D3DRS_LIGHTING, 0)?;
            device.SetFVF(D3DFVF_XYZRHW | D3DFVF_DIFFUSE)?;
            device.DrawPrimitiveUP(
                D3DPT_TRIANGLELIST,
                1,
                corners.as_ptr().cast(),
                size_of::<Vertex>() as u32,
            )?;
            device.EndScene()
        }
    }

    unsafe fn save(device: &IDirect3DDevice9, out: &str) -> Result<()> {
        // SAFETY: the copy is as large as the back buffer, and its rows are read inside the lock.
        unsafe {
            let back = device.GetBackBuffer(0, 0, D3DBACKBUFFER_TYPE_MONO)?;
            let mut copy = None;
            device.CreateOffscreenPlainSurface(
                WIDTH,
                HEIGHT,
                D3DFMT_X8R8G8B8,
                D3DPOOL_SYSTEMMEM,
                &mut copy,
                std::ptr::null_mut(),
            )?;
            let copy = copy.ok_or_else(windows::core::Error::from_thread)?;
            device.GetRenderTargetData(&back, &copy)?;
            let mut lock = D3DLOCKED_RECT::default();
            copy.LockRect(&mut lock, std::ptr::null::<RECT>(), D3DLOCK_READONLY as u32)?;
            let mut rows = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
            for y in 0..HEIGHT as usize {
                let row = lock.pBits.cast::<u8>().add(y * lock.Pitch as usize);
                rows.extend_from_slice(std::slice::from_raw_parts(row, WIDTH as usize * 4));
            }
            copy.UnlockRect()?;
            for alpha in rows.iter_mut().skip(3).step_by(4) {
                *alpha = 255;
            }
            let mut file = Vec::new();
            file.extend_from_slice(b"BM");
            for value in [54 + rows.len() as u32, 0, 54, 40, WIDTH, HEIGHT.wrapping_neg()] {
                file.extend_from_slice(&value.to_le_bytes());
            }
            file.extend_from_slice(&1u16.to_le_bytes());
            file.extend_from_slice(&32u16.to_le_bytes());
            for value in [0, rows.len() as u32, 2835, 2835, 0, 0] {
                file.extend_from_slice(&value.to_le_bytes());
            }
            file.extend_from_slice(&rows);
            std::fs::write(out, file).map_err(|_| windows::core::Error::from_thread())
        }
    }
}
