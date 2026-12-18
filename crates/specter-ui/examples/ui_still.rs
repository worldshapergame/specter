//! The menu over still pictures, without a game, on the device a game would get: to look at it, and to time it.
//!
//! `cargo run -p specter-ui --example ui_still --release -- OUT_FOLDER [PICTURE.png ...]`
//!
//! Without pictures it makes four of its own, 1366x768: a bright sky, a dark room with a lamp, a grey wall in the band
//! where an inverse has nothing to say, and a busy pattern of strong colours. For each it writes the menu open with two
//! sections unfolded and the help of a slider shown, a typed value past its maximum taken as that, with a word, a value being typed, and the Frames section. As in a game, the
//! part of the picture under the menu goes through a surface of the menu's own and back.
//!
//! With `SPECTER_UI_FILM=N` it also writes N pictures of the open menu a twelfth of a second apart, the pointer going
//! round over it, for the glass's movement (`NAME-film-NN.png`).
//!
//! It sets nothing that stays: the settings folder is a fresh one of its own.

use ash::vk;
use gpu_allocator::MemoryLocation;
use specter_render::Gpu;
use specter_ui::Menu;
use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

type Any<T> = Result<T, Box<dyn Error>>;

const SIZE: (u32, u32) = (1366, 768);

/// Encoded colours, rows from the top.
fn scene(name: &str) -> Vec<u8> {
    let (width, height) = SIZE;
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
            let color: [f32; 3] = match name {
                "sky" => {
                    let sun = (-(((x as f32 - 330.0).powi(2) + (y as f32 - 160.0).powi(2))
                        / 900.0))
                        .exp();
                    if v < 0.62 {
                        let t = v / 0.62;
                        [0.45 + 0.5 * t + sun, 0.68 + 0.28 * t + sun, 0.98 + sun]
                    } else {
                        let stripes = if (x / 40 + y / 25) % 2 == 0 { 0.04 } else { 0.0 };
                        [0.28 + stripes, 0.25 + stripes, 0.16]
                    }
                }
                "room" => {
                    let lamp = (-(((x as f32 - 210.0).powi(2) + (y as f32 - 330.0).powi(2))
                        / 3000.0))
                        .exp();
                    let planks = if (x / 90) % 2 == 0 { 0.02 } else { 0.0 };
                    let glow = 0.25 * (-((u - 0.15).powi(2) / 0.02)).exp();
                    [
                        0.05 + planks + glow + lamp,
                        0.045 + planks + glow * 0.8 + lamp * 0.9,
                        0.05 + lamp * 0.6,
                    ]
                }
                "grey" => {
                    let tiles = if (x / 64 + y / 64) % 2 == 0 { 0.47 } else { 0.53 };
                    [tiles, tiles, tiles]
                }
                _ => {
                    let band = ((u * 9.0 + v * 3.0) as u32) % 5;
                    let palette = [
                        [0.9, 0.1, 0.1],
                        [0.1, 0.8, 0.2],
                        [0.15, 0.2, 0.95],
                        [0.95, 0.9, 0.1],
                        [0.1, 0.1, 0.1],
                    ];
                    let fine = if (x / 3 + y / 3) % 2 == 0 { 0.08 } else { 0.0 };
                    let [r, g, b] = palette[band as usize];
                    [r + fine, g + fine, b + fine]
                }
            };
            for channel in color {
                pixels.push((channel.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
            }
            pixels.push(255);
        }
    }
    pixels
}

fn read_png(path: &std::path::Path) -> Any<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path)?));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info()?;
    let mut bytes = vec![0; reader.output_buffer_size().ok_or("picture too big")?];
    let info = reader.next_frame(&mut bytes)?;
    let rgba = match info.color_type {
        png::ColorType::Rgba => bytes[..info.buffer_size()].to_vec(),
        png::ColorType::Rgb => {
            bytes[..info.buffer_size()].chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect()
        }
        other => return Err(format!("{}: {other:?} pictures are not read", path.display()).into()),
    };
    Ok((info.width, info.height, rgba))
}

fn barrier(
    device: &ash::Device,
    commands: vk::CommandBuffer,
    images: &[vk::Image],
    from: vk::ImageLayout,
) {
    let barriers: Vec<_> = images
        .iter()
        .map(|image| {
            vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                .dst_access_mask(vk::AccessFlags2::MEMORY_READ | vk::AccessFlags2::MEMORY_WRITE)
                .old_layout(from)
                .new_layout(vk::ImageLayout::GENERAL)
                .image(*image)
                .subresource_range(
                    vk::ImageSubresourceRange::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .level_count(1)
                        .layer_count(1),
                )
        })
        .collect();
    // SAFETY: the caller records `commands` now.
    unsafe {
        device.cmd_pipeline_barrier2(
            commands,
            &vk::DependencyInfo::default().image_memory_barriers(&barriers),
        );
    }
}

const LAYERS: vk::ImageSubresourceLayers = vk::ImageSubresourceLayers {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    mip_level: 0,
    base_array_layer: 0,
    layer_count: 1,
};

/// Copies `area` (left, top, right, bottom) of one image to `at` in another; both in the general layout.
fn copy(
    device: &ash::Device,
    commands: vk::CommandBuffer,
    from: vk::Image,
    area: [i32; 4],
    to: vk::Image,
    at: (i32, i32),
) {
    let region = vk::ImageCopy::default()
        .src_subresource(LAYERS)
        .src_offset(vk::Offset3D { x: area[0], y: area[1], z: 0 })
        .dst_subresource(LAYERS)
        .dst_offset(vk::Offset3D { x: at.0, y: at.1, z: 0 })
        .extent(vk::Extent3D {
            width: (area[2] - area[0]) as u32,
            height: (area[3] - area[1]) as u32,
            depth: 1,
        });
    let general = vk::ImageLayout::GENERAL;
    // SAFETY: the caller records `commands` now, and both images hold the area.
    unsafe { device.cmd_copy_image(commands, from, general, to, general, &[region]) };
}

fn main() -> Any<()> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().ok_or("usage: ui_still OUT_FOLDER [PICTURE.png ...]")?);
    std::fs::create_dir_all(&out)?;
    let mut pictures: Vec<(String, u32, u32, Vec<u8>)> = Vec::new();
    for path in args {
        let path = PathBuf::from(path);
        let (width, height, rgba) = read_png(&path)?;
        let name = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or("picture").to_owned();
        pictures.push((name, width, height, rgba));
    }
    if pictures.is_empty() {
        for name in ["sky", "room", "grey", "busy"] {
            pictures.push((name.into(), SIZE.0, SIZE.1, scene(name)));
        }
    }
    // (settings go where the DLL's would: next to this program, so a folder of its own)
    let card = specter_testbed::device()?;
    let mut menu = Menu::new(&card, 0)?;
    let gpu = Gpu::new(card)?;
    let device = gpu.device.clone();
    let format = vk::Format::B8G8R8A8_UNORM;
    let usage = vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST;
    let mut said = String::new();
    // The menu's own time on the card, frame by frame (each read some frames after it was made)
    let mut card_times = Vec::new();
    let film: u32 = std::env::var("SPECTER_UI_FILM").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    for (name, width, height, rgba) in pictures {
        let extent = vk::Extent2D { width, height };
        let bgra: Vec<u8> = rgba.chunks(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
        let source = gpu.image("source", extent, format, 1, usage)?;
        let back = gpu.image("back", extent, format, 1, usage)?;
        let staging = gpu.staging("picture", &bgra)?;
        gpu.once(|work| {
            barrier(&device, work.commands, &[source.raw, back.raw], vk::ImageLayout::UNDEFINED);
            let region = vk::BufferImageCopy::default()
                .image_subresource(LAYERS)
                .image_extent(vk::Extent3D { width, height, depth: 1 });
            // SAFETY: recorded now; the staging buffer holds the whole picture.
            unsafe {
                device.cmd_copy_buffer_to_image(
                    work.commands,
                    staging.raw,
                    source.raw,
                    vk::ImageLayout::GENERAL,
                    &[region],
                );
            }
            Ok(())
        })?;
        gpu.free(staging);
        let mut surface = None;
        let mut steps = vec![
            (
                "open".to_owned(),
                "toggle\nwait 2\nunfold Picture\nunfold Eye\nwait 2\npoint SPECTER_SHARP slider\n"
                    .to_owned(),
                40,
            ),
            (
                "past".to_owned(),
                "point SPECTER_SCALE value\nclick\nwait 1\nclick\nwait 1\ntype 5\nkey 0D\n"
                    .to_owned(),
                8,
            ),
            (
                "typing".to_owned(),
                "point SPECTER_EXPOSURE value\nclick\nwait 1\nclick\nwait 1\ntype 0.01\n"
                    .to_owned(),
                8,
            ),
            // (set, a number shows its Default chip; pointed at, it says what unset means)
            (
                "default".to_owned(),
                "key 0D\nwait 1\npoint SPECTER_EXPOSURE default\n".to_owned(),
                30,
            ),
            ("unset".to_owned(), "click\nwait 2\n".to_owned(), 8),
            // (the frames shown: cap, vertical sync, warp and frame generation)
            (
                "frames".to_owned(),
                "unfold Frames\nwait 2\nwheel -6\nwait 2\npoint SPECTER_FRAMEGEN\n".to_owned(),
                30,
            ),
        ];
        // (the pointer round an ellipse over the panel, a frame each twelfth of a second; at an eighth and five eighths of
        // the way round it presses, on rows with no track, and lets go off the panel, so nothing is set)
        for at in 0..film {
            let turn = std::f32::consts::TAU * at as f32 / film.max(1) as f32;
            let (x, y) = (190.0 + 150.0 * turn.cos(), 370.0 + 300.0 * turn.sin());
            let mut script = format!("to {x:.0} {y:.0}\n");
            if film >= 8 && (at == film / 8 || at == film * 5 / 8) {
                script += &format!("down\nto -50 -50\nup\nto {x:.0} {y:.0}\n");
            }
            steps.push((format!("film-{at:02}"), script, 0));
        }
        steps.push(("closed".to_owned(), "key 1B\nwait 1\nkey 1B\n".to_owned(), 4));
        // (film frames are written once the film is over, so writing them does not hold the next one up)
        let mut later: Vec<(PathBuf, Vec<u8>)> = Vec::new();
        for (shot, script, frames) in steps {
            menu.script(&script);
            let filmed = frames == 0;
            let started = std::time::Instant::now();
            for _ in 0..frames.max(1) {
                if filmed {
                    // (one frame, at its time)
                    std::thread::sleep(Duration::from_millis(83).saturating_sub(started.elapsed()));
                } else {
                    std::thread::sleep(Duration::from_millis(16));
                }
                let Some(paint) = menu.present((width, height), &[("trace", 2.1), ("clean", 1.4)])
                else {
                    // (closed: the game's own picture)
                    gpu.once(|work| {
                        copy(
                            &device,
                            work.commands,
                            source.raw,
                            [0, 0, width as i32, height as i32],
                            back.raw,
                            (0, 0),
                        );
                        Ok(())
                    })?;
                    continue;
                };
                let (take, from, to, size) = (paint.take, paint.from, paint.to, paint.size);
                let fresh = surface.as_ref().is_none_or(|(_, made)| *made != size);
                if fresh {
                    if let Some((old, _)) = surface.take() {
                        gpu.free_image(old);
                    }
                    let extent = vk::Extent2D { width: size.0, height: size.1 };
                    surface = Some((gpu.image("menu surface", extent, format, 1, usage)?, size));
                }
                let Some((made, _)) = &surface else { continue };
                gpu.once(|work| {
                    if fresh {
                        barrier(&device, work.commands, &[made.raw], vk::ImageLayout::UNDEFINED);
                    }
                    copy(
                        &device,
                        work.commands,
                        source.raw,
                        [0, 0, width as i32, height as i32],
                        back.raw,
                        (0, 0),
                    );
                    copy(&device, work.commands, back.raw, take, made.raw, (0, 0));
                    Ok(())
                })?;
                // SAFETY: the job is the paint's own and handed on once; the surface is in the general layout.
                let commands =
                    unsafe { specter_ui::record(made.raw, std::ptr::null(), 0, paint.job()) };
                if commands != vk::CommandBuffer::null() {
                    // SAFETY: a plain fence, destroyed once waited for.
                    let fence =
                        unsafe { device.create_fence(&vk::FenceCreateInfo::default(), None)? };
                    let list = [commands];
                    gpu.submit(&vk::SubmitInfo::default().command_buffers(&list), fence)?;
                    // SAFETY: the fence was just handed in with the work.
                    unsafe {
                        device.wait_for_fences(&[fence], true, u64::MAX)?;
                        device.destroy_fence(fence, None);
                    }
                    card_times.push(menu.card_time());
                }
                gpu.once(|work| {
                    copy(&device, work.commands, made.raw, from, back.raw, (to[0], to[1]));
                    Ok(())
                })?;
            }
            let bytes = (width * height * 4) as u64;
            let mut readback = gpu.buffer(
                "readback",
                bytes,
                vk::BufferUsageFlags::TRANSFER_DST,
                MemoryLocation::GpuToCpu,
            )?;
            gpu.once(|work| {
                let region = vk::BufferImageCopy::default()
                    .image_subresource(LAYERS)
                    .image_extent(vk::Extent3D { width, height, depth: 1 });
                // SAFETY: recorded now; the buffer holds the whole picture.
                unsafe {
                    device.cmd_copy_image_to_buffer(
                        work.commands,
                        back.raw,
                        vk::ImageLayout::GENERAL,
                        readback.raw,
                        &[region],
                    );
                }
                Ok(())
            })?;
            let shown = readback.bytes().ok_or("readback the CPU cannot reach")?;
            let rgba: Vec<u8> = shown.chunks(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
            let path = out.join(format!("{name}-{shot}.png"));
            gpu.free(readback);
            said.push_str(&format!("{}\n", path.display()));
            if filmed {
                later.push((path, rgba));
            } else {
                specter_testbed::save_png(&path, width, height, &rgba)?;
            }
        }
        for (path, rgba) in later {
            specter_testbed::save_png(&path, width, height, &rgba)?;
        }
        if let Some((made, _)) = surface {
            gpu.free_image(made);
        }
        gpu.free_image(source);
        gpu.free_image(back);
    }
    print!("{said}");
    card_times.retain(|time| *time > 0.0);
    card_times.sort_by(f32::total_cmp);
    if let (Some(least), Some(most)) = (card_times.first(), card_times.last()) {
        let mean = card_times.iter().sum::<f32>() / card_times.len() as f32;
        println!(
            "menu on the card over {} frames: median {:.3} ms, mean {mean:.3}, least {least:.3}, most {most:.3}",
            card_times.len(),
            card_times[card_times.len() / 2],
        );
    }
    Ok(())
}
