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
