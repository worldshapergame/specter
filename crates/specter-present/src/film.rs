//! What was shown, frame by frame, for tests: with `SPECTER_FILM_SHOWN` naming a folder, each frame Specter shows (the
//! game's own, and those made between them) is saved as it went to the screen, once a file `go` is put in that folder
//! (holding how many frames). A tour's own pictures are the game's frames only; these are the ones on the screen.
//! Raw bytes in the swapchain's format (said in `format.txt`), one file each, named by number, kind and size.

use crate::warp::Mapped;
use ash::vk;
use specter_core::say;
use std::path::PathBuf;
use std::time::Instant;

const COLOR: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};

const LAYERS: vk::ImageSubresourceLayers = vk::ImageSubresourceLayers {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    mip_level: 0,
    base_array_layer: 0,
    layer_count: 1,
};

/// A frame filmed, waiting in its slot's buffer for the card to be done.
struct Waiting {
    number: u32,
    kind: String,
    extent: vk::Extent2D,
}

pub(crate) struct Film {
    folder: PathBuf,
    /// Frames still to film, and the number of the next.
    left: u32,
    next: u32,
    looked: Instant,
    /// Per slot of the present thread: the buffer the shown image is copied into, and what waits in it.
    buffers: Vec<Option<Mapped>>,
    waiting: Vec<Option<Waiting>>,
}

impl Film {
    /// The film `SPECTER_FILM_SHOWN` asks for, if it does.
    pub fn from_env(slots: usize) -> Option<Self> {
        let folder = PathBuf::from(std::env::var_os("SPECTER_FILM_SHOWN")?);
        let _ = std::fs::create_dir_all(&folder);
        say!("frames shown are filmed into {} once a file `go` is there", folder.display());
        Some(Film {
            folder,
            left: 0,
            next: 0,
            looked: Instant::now(),
            buffers: (0..slots).map(|_| None).collect(),
            waiting: (0..slots).map(|_| None).collect(),
        })
    }

    /// Whether the frame about to be shown is filmed: once `go` is found, as many as it says (120 if it says none).
    pub fn wanted(&mut self) -> bool {
        if self.left == 0 && self.looked.elapsed().as_millis() >= 20 {
            self.looked = Instant::now();
            let go = self.folder.join("go");
            if let Ok(said) = std::fs::read_to_string(&go) {
                let _ = std::fs::remove_file(&go);
                self.left = said.trim().parse().unwrap_or(120);
                say!("filming the next {} frames shown, from number {}", self.left, self.next);
            }
        }
        self.left > 0
    }

    /// Records the copy of the image just written for the screen (in the present layout) into `slot`'s buffer.
    ///
    /// # Safety
    /// The buffer is recording; the card is done with the slot's last work and it was written out; the image can be
    /// copied from (made with TRANSFER_SRC).
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn record(
        &mut self,
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        commands: vk::CommandBuffer,
        slot: usize,
        (image, extent, format): (vk::Image, vk::Extent2D, vk::Format),
        kind: String,
    ) -> Result<(), vk::Result> {
        let size = 4 * u64::from(extent.width) * u64::from(extent.height);
        // SAFETY: by the caller's word.
        unsafe {
            if self.buffers[slot].as_ref().is_none_or(|buffer| buffer.size < size) {
                if let Some(old) = self.buffers[slot].take() {
                    old.free(device);
                }
                let usage = vk::BufferUsageFlags::TRANSFER_DST;
                self.buffers[slot] = Some(Mapped::new(device, memory, size, usage)?);
            }
            let Some(buffer) = &self.buffers[slot] else { unreachable!() };
            let barrier = |old, new, src, dst| {
                [vk::ImageMemoryBarrier::default()
                    .old_layout(old)
                    .new_layout(new)
                    .src_access_mask(src)
                    .dst_access_mask(dst)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(image)
                    .subresource_range(COLOR)]
            };
            let (present, read) =
                (vk::ImageLayout::PRESENT_SRC_KHR, vk::ImageLayout::TRANSFER_SRC_OPTIMAL);
            let transfer = vk::PipelineStageFlags::TRANSFER;
            device.cmd_pipeline_barrier(
                commands,
                vk::PipelineStageFlags::ALL_COMMANDS,
                transfer,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &barrier(
                    present,
                    read,
                    vk::AccessFlags::MEMORY_WRITE,
                    vk::AccessFlags::TRANSFER_READ,
                ),
            );
            let region = vk::BufferImageCopy::default().image_subresource(LAYERS).image_extent(
                vk::Extent3D { width: extent.width, height: extent.height, depth: 1 },
            );
            device.cmd_copy_image_to_buffer(commands, image, read, buffer.buffer, &[region]);
            let to_host = [vk::MemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::HOST_READ)];
            device.cmd_pipeline_barrier(
                commands,
                transfer,
                vk::PipelineStageFlags::HOST,
                vk::DependencyFlags::empty(),
                &to_host,
                &[],
                &[],
            );
            device.cmd_pipeline_barrier(
                commands,
                transfer,
                vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &barrier(read, present, vk::AccessFlags::TRANSFER_READ, vk::AccessFlags::empty()),
            );
        }
        if self.next == 0 {
            let _ = std::fs::write(self.folder.join("format.txt"), format!("{format:?}\n"));
        }
        self.waiting[slot] = Some(Waiting { number: self.next, kind, extent });
        self.next += 1;
        self.left = self.left.saturating_sub(1);
        Ok(())
    }

    /// Writes out what `slot` filmed, once the card is done with the slot's work.
    pub fn write_out(&mut self, slot: usize) {
        let (Some(waiting), Some(buffer)) = (self.waiting[slot].take(), &self.buffers[slot]) else {
            return;
        };
        let Waiting { number, kind, extent } = waiting;
        let size = 4 * extent.width as usize * extent.height as usize;
        // SAFETY: the buffer is mapped and at least this large; the card is done writing it (its fence was waited for).
        let bytes = unsafe { std::slice::from_raw_parts(buffer.bytes, size) };
        let name = format!("{number:04}_{kind}_{}x{}.raw", extent.width, extent.height);
        if let Err(error) = std::fs::write(self.folder.join(&name), bytes) {
            say!("a filmed frame was not saved ({error})");
        }
    }

    /// # Safety
    /// The card is done with every slot's work.
    pub unsafe fn free(&mut self, device: &ash::Device) {
        for buffer in self.buffers.iter_mut().filter_map(Option::take) {
            // SAFETY: by the caller's word.
            unsafe { buffer.free(device) };
        }
    }
}
