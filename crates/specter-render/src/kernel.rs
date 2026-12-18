//! A compute shader with its one set of bindings and a pointer to the frame's numbers.

use crate::Result;
use ash::vk;

pub struct Kernel {
    pub pipeline: vk::Pipeline,
}

/// SPIR-V as 32-bit words, wherever the bytes happen to lie.
fn words(spirv: &[u8]) -> Vec<u32> {
    spirv.as_chunks().0.iter().map(|word| u32::from_le_bytes(*word)).collect()
}

impl Kernel {
    /// Has the driver compile all these at once, each on a thread, and lets go of them again: it keeps what it compiled,
    /// so that making them one by one after this takes no time. (It compiles a kernel when it is made, on the thread that
    /// asks for it; after a change to what they share, each one is new to it.) One that cannot be made is left to say so
    /// when it is made again.
    pub fn compile_together(device: &ash::Device, layout: vk::PipelineLayout, codes: &[&[u8]]) {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let threads =
            std::thread::available_parallelism().map_or(4, |count| count.get()).min(codes.len());
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| {
                    while let Some(code) =
                        codes.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                    {
                        if let Ok(kernel) = Kernel::new(device, layout, code) {
                            // SAFETY: made just now and used by nothing.
                            unsafe { device.destroy_pipeline(kernel.pipeline, None) };
                        }
                    }
                });
            }
        });
    }

    pub fn new(device: &ash::Device, layout: vk::PipelineLayout, spirv: &[u8]) -> Result<Self> {
        let code = words(spirv);
        // SAFETY: the code is slangc's, made for this layout; the module is not needed once the pipeline is made.
        unsafe {
            let info = vk::ShaderModuleCreateInfo::default().code(&code);
            let module = device.create_shader_module(&info, None)?;
            let stage = vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::COMPUTE)
                .module(module)
                .name(c"main");
            let info = vk::ComputePipelineCreateInfo::default().stage(stage).layout(layout);
            let made = device.create_compute_pipelines(vk::PipelineCache::null(), &[info], None);
            device.destroy_shader_module(module, None);
            Ok(Kernel { pipeline: made.map_err(|(_, error)| error)?[0] })
        }
    }
}
