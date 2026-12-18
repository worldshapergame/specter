// The calls into AMD's FidelityFX API that FSR Frame Generation takes, in plain C for src/fsr.rs. AMD's library
// (amd_fidelityfx_loader_vk.dll, which loads amd_fidelityfx_framegeneration_vk.dll beside it) is loaded when Specter
// runs, not linked: Specter runs without it. Everything here answers with the API's own result number, or 1 where
// the library is not there.
#include <cstring>
#include <filesystem>
#include <string>

#include <vulkan/vulkan.h>

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>

#include <ffx_api.h>
#include <ffx_api_loader.h>
#include <ffx_api_types.h>
#include <vk/ffx_api_vk.h>

#include <ffx_framegeneration.h>

extern "C" {

struct SpecterFsrImage {
    VkImage image;
    VkImageView view;
    VkFormat format;
    uint32_t width, height;
};

struct SpecterFsr {
    HMODULE library;
    ffxFunctions calls;
    VkDeviceContext device;
};

struct SpecterFsrFeature {
    SpecterFsr* fsr;
    ffxContext context;
    uint64_t frame;
};

// What src/generation.rs's Between holds, as far as AMD's library uses it.
struct SpecterFsrBetween {
    SpecterFsrImage frame, scene, depth, motion, out;
    float to_picture[16], from_picture[16], to_before[16], from_before[16];
    float position[3], up[3], right[3], forward[3];
    float near_, far_, fov, aspect;
    uint32_t count, index, reset;
};

// Loads AMD's library from `path` (UTF-8) for one device.
uint32_t specter_fsr_start(const char* path, VkDevice device, VkPhysicalDevice physical, PFN_vkGetDeviceProcAddr get_device,
                           SpecterFsr** out) {
    const std::wstring wide = std::filesystem::u8path(path).wstring();
    HMODULE library = LoadLibraryExW(wide.c_str(), nullptr, LOAD_WITH_ALTERED_SEARCH_PATH);
    if (!library) return 1;
    SpecterFsr* fsr = new SpecterFsr{};
    fsr->library = library;
    // (ffxLoadFunctions looks only where _WINDOWS is defined, which Cargo's builds do not define)
    fsr->calls.CreateContext = reinterpret_cast<PfnFfxCreateContext>(GetProcAddress(library, "ffxCreateContext"));
    fsr->calls.DestroyContext = reinterpret_cast<PfnFfxDestroyContext>(GetProcAddress(library, "ffxDestroyContext"));
    fsr->calls.Configure = reinterpret_cast<PfnFfxConfigure>(GetProcAddress(library, "ffxConfigure"));
    fsr->calls.Query = reinterpret_cast<PfnFfxQuery>(GetProcAddress(library, "ffxQuery"));
    fsr->calls.Dispatch = reinterpret_cast<PfnFfxDispatch>(GetProcAddress(library, "ffxDispatch"));
    if (!fsr->calls.CreateContext || !fsr->calls.DestroyContext || !fsr->calls.Configure || !fsr->calls.Dispatch) {
        FreeLibrary(library);
        delete fsr;
        return 1;
    }
    fsr->device = VkDeviceContext{device, physical, get_device};
    *out = fsr;
    return FFX_API_RETURN_OK;
}

void specter_fsr_stop(SpecterFsr* fsr) {
    if (!fsr) return;
    FreeLibrary(fsr->library);
    delete fsr;
}

static uint32_t surface(VkFormat format) { return ffxApiGetSurfaceFormatVK(format); }

static FfxApiResource resource(const SpecterFsrImage& image, bool written) {
    FfxApiResourceDescription description{};
    description.type = FFX_API_RESOURCE_TYPE_TEXTURE2D;
    description.format = surface(image.format);
    description.width = image.width;
    description.height = image.height;
    description.depth = 1;
    description.mipCount = 1;
    description.flags = FFX_API_RESOURCE_FLAGS_NONE;
    description.usage = written ? FFX_API_RESOURCE_USAGE_UAV : FFX_API_RESOURCE_USAGE_READ_ONLY;
    // (inputs in the layout for reading, outputs in the general one: as Specter leaves them)
    const uint32_t state = written ? FFX_API_RESOURCE_STATE_UNORDERED_ACCESS : FFX_API_RESOURCE_STATE_COMPUTE_READ;
    return ffxApiGetResourceVK(reinterpret_cast<void*>(image.image), description, state);
}

// Makes Frame Generation for frames `width` by `height` of `format`, from traced pictures up to `traced_width` by
// `traced_height`, with Specter's picture without panels in `scene_format` (VK_FORMAT_UNDEFINED: none).
uint32_t specter_fsr_make(SpecterFsr* fsr, uint32_t width, uint32_t height, uint32_t traced_width, uint32_t traced_height,
                          VkFormat format, VkFormat scene_format, SpecterFsrFeature** out) {
    SpecterFsrFeature* feature = new SpecterFsrFeature{fsr, nullptr, 0};
    ffxCreateBackendVKDesc backend{};
    backend.header.type = FFX_API_CREATE_CONTEXT_DESC_TYPE_BACKEND_VK;
    backend.deviceContext = fsr->device;
    ffxCreateContextDescFrameGenerationHudless hudless{};
    hudless.header.type = FFX_API_CREATE_CONTEXT_DESC_TYPE_FRAMEGENERATION_HUDLESS;
    hudless.hudlessBackBufferFormat = surface(scene_format);
    ffxCreateContextDescFrameGeneration make{};
    make.header.type = FFX_API_CREATE_CONTEXT_DESC_TYPE_FRAMEGENERATION;
    make.header.pNext = &backend.header;
    if (scene_format != VK_FORMAT_UNDEFINED) backend.header.pNext = &hudless.header;
    // (Specter's depth: 1 at the nearest, with no far end)
    make.flags = FFX_FRAMEGENERATION_ENABLE_DEPTH_INVERTED | FFX_FRAMEGENERATION_ENABLE_DEPTH_INFINITE;
    make.displaySize = {width, height};
    make.maxRenderSize = {traced_width, traced_height};
    make.backBufferFormat = surface(format);
    const ffxReturnCode_t result = fsr->calls.CreateContext(&feature->context, &make.header, nullptr);
    if (result != FFX_API_RETURN_OK) {
        delete feature;
        return result;
    }
    *out = feature;
    return result;
}

void specter_fsr_free(SpecterFsrFeature* feature) {
    if (!feature) return;
    if (feature->context) feature->fsr->calls.DestroyContext(&feature->context, nullptr);
    delete feature;
}

// Records the making of the frame between the game's last two, `milliseconds` apart.
uint32_t specter_fsr_between(VkCommandBuffer commands, SpecterFsrFeature* feature, const SpecterFsrBetween* in,
                             float milliseconds) {
    const ffxFunctions& calls = feature->fsr->calls;
    const uint64_t frame = ++feature->frame;
    ffxConfigureDescFrameGeneration configure{};
    configure.header.type = FFX_API_CONFIGURE_DESC_TYPE_FRAMEGENERATION;
    configure.frameGenerationEnabled = true;
    configure.allowAsyncWorkloads = false;
    configure.HUDLessColor = in->scene.image ? resource(in->scene, false) : FfxApiResource{};
    configure.flags = FFX_FRAMEGENERATION_FLAG_NO_SWAPCHAIN_CONTEXT_NOTIFY;
    configure.generationRect = {0, 0, int32_t(in->frame.width), int32_t(in->frame.height)};
    configure.frameID = frame;
    ffxReturnCode_t result = calls.Configure(&feature->context, &configure.header);
    if (result != FFX_API_RETURN_OK) return result;

    ffxDispatchDescFrameGenerationPrepareV2 prepare{};
    prepare.header.type = FFX_API_DISPATCH_DESC_TYPE_FRAMEGENERATION_PREPARE_V2;
    prepare.frameID = frame;
    prepare.commandList = commands;
    prepare.renderSize = {in->depth.width, in->depth.height};
    prepare.jitterOffset = {0, 0};
    // (from where a thing is now to where it was, in traced pixels: as AMD's library wants them)
    prepare.motionVectorScale = {1, 1};
    prepare.frameTimeDelta = milliseconds;
    prepare.reset = in->reset != 0;
    prepare.cameraNear = in->near_;
    prepare.cameraFar = in->far_;
    prepare.cameraFovAngleVertical = in->fov;
    // (Source units are inches)
    prepare.viewSpaceToMetersFactor = 0.0254f;
    prepare.depth = resource(in->depth, false);
    prepare.motionVectors = resource(in->motion, false);
    std::memcpy(prepare.cameraPosition, in->position, sizeof prepare.cameraPosition);
    std::memcpy(prepare.cameraUp, in->up, sizeof prepare.cameraUp);
    std::memcpy(prepare.cameraRight, in->right, sizeof prepare.cameraRight);
    std::memcpy(prepare.cameraForward, in->forward, sizeof prepare.cameraForward);
    result = calls.Dispatch(&feature->context, &prepare.header);
    if (result != FFX_API_RETURN_OK) return result;

    ffxDispatchDescFrameGeneration run{};
    run.header.type = FFX_API_DISPATCH_DESC_TYPE_FRAMEGENERATION;
    run.commandList = commands;
    run.presentColor = resource(in->frame, false);
    run.outputs[0] = resource(in->out, true);
    run.numGeneratedFrames = 1;
    run.reset = in->reset != 0;
    run.backbufferTransferFunction = FFX_API_BACKBUFFER_TRANSFER_FUNCTION_SRGB;
    run.minMaxLuminance[0] = 0.0f;
    run.minMaxLuminance[1] = 1.0f;
    run.generationRect = configure.generationRect;
    run.frameID = frame;
    return calls.Dispatch(&feature->context, &run.header);
}

} // extern "C"
