// The calls into NVIDIA's NGX library that Ray Reconstruction and Frame Generation take, in plain C for src/ngx.rs and
// src/generation.rs. Everything here answers with NGX's own result number. The two run on different threads (cleaning
// on the renderer's, frame generation on the present thread), and NGX asks for one caller at a time: one lock for all.
#include <cstring>
#include <filesystem>
#include <mutex>
#include <string>
#include <vector>

#include <vulkan/vulkan.h>

#include <nvsdk_ngx_vk.h>

#include <nvsdk_ngx_helpers_vk.h>

#include <nvsdk_ngx_helpers_dlssd_vk.h>

#include <nvsdk_ngx_helpers_dlssg_vk.h>

namespace {
const char PROJECT[] = "cf667fae-e654-49b1-b46a-7df5a2cb4f3b";
std::mutex one_at_a_time;
} // namespace

extern "C" {

struct SpecterImage {
    VkImage image;
    VkImageView view;
    VkFormat format;
    uint32_t width, height;
};

struct SpecterSizes {
    uint32_t width, height; // traced
    uint32_t to_width, to_height;
    uint32_t model;
};

struct SpecterInputs {
    SpecterImage color, diffuse, specular, normals, depth, motion, mirrored, out;
    float jitter[2];
    uint32_t reset;
    float milliseconds;
};

typedef void (*SpecterLog)(const char* text, int level, int part);

// Starts NGX. `folders` are where its feature libraries may be, `data` where it may write; `there` says whether the card
// and its driver have Ray Reconstruction, whether they have Frame Generation, and how many frames it makes between two
// at most.
uint32_t specter_ngx_start(VkInstance instance, VkPhysicalDevice physical, VkDevice device, PFN_vkGetInstanceProcAddr get_instance,
                           PFN_vkGetDeviceProcAddr get_device, const char* const* folders, uint32_t count, const char* data,
                           SpecterLog log, uint32_t* there) {
    std::vector<std::wstring> wide;
    for (uint32_t i = 0; i < count; i++) wide.push_back(std::filesystem::u8path(folders[i]).wstring());
    std::vector<const wchar_t*> paths;
    for (const std::wstring& folder : wide) paths.push_back(folder.c_str());
    const std::wstring into = std::filesystem::u8path(data).wstring();
    NVSDK_NGX_FeatureCommonInfo common{};
    common.PathListInfo.Path = paths.data();
    common.PathListInfo.Length = count;
    common.LoggingInfo.LoggingCallback = reinterpret_cast<NVSDK_NGX_AppLogCallback>(log);
    common.LoggingInfo.MinimumLoggingLevel = log ? NVSDK_NGX_LOGGING_LEVEL_ON : NVSDK_NGX_LOGGING_LEVEL_OFF;
    common.LoggingInfo.DisableOtherLoggingSinks = log != nullptr;
    std::lock_guard<std::mutex> held(one_at_a_time);
    there[0] = there[1] = there[2] = 0;
    NVSDK_NGX_Result result =
        NVSDK_NGX_VULKAN_Init_with_ProjectID(PROJECT, NVSDK_NGX_ENGINE_TYPE_CUSTOM, "1.0", into.c_str(), instance, physical, device,
                                             get_instance, get_device, &common, NVSDK_NGX_Version_API);
    if (NVSDK_NGX_FAILED(result)) return result;
    NVSDK_NGX_Parameter* known = nullptr;
    result = NVSDK_NGX_VULKAN_GetCapabilityParameters(&known);
    if (NVSDK_NGX_SUCCEED(result) && known) {
        int answer = 0;
        NVSDK_NGX_Parameter_GetI(known, NVSDK_NGX_Parameter_SuperSamplingDenoising_Available, &answer);
        there[0] = answer != 0;
        answer = 0;
        NVSDK_NGX_Parameter_GetI(known, NVSDK_NGX_Parameter_FrameGeneration_Available, &answer);
        there[1] = answer != 0;
        unsigned int most = 0;
        NVSDK_NGX_Parameter_GetUI(known, NVSDK_NGX_DLSSG_Parameter_MultiFrameCountMax, &most);
        there[2] = there[1] ? (most > 1 ? most : 1) : 0;
        NVSDK_NGX_VULKAN_DestroyParameters(known);
    }
    return result;
}

// The device extensions Frame Generation wants on this card, to be asked for when the device is made: their names one
// after another, each ended by a 0, into `names` (`size` bytes). Answers how many, 0 where NGX says none or cannot tell.
uint32_t specter_ngx_generation_extensions(VkInstance instance, VkPhysicalDevice physical, const char* const* folders,
                                           uint32_t count, const char* data, char* names, uint32_t size) {
    std::vector<std::wstring> wide;
    for (uint32_t i = 0; i < count; i++) wide.push_back(std::filesystem::u8path(folders[i]).wstring());
    std::vector<const wchar_t*> paths;
    for (const std::wstring& folder : wide) paths.push_back(folder.c_str());
    const std::wstring into = std::filesystem::u8path(data).wstring();
    NVSDK_NGX_FeatureCommonInfo common{};
    common.PathListInfo.Path = paths.data();
    common.PathListInfo.Length = count;
    NVSDK_NGX_FeatureDiscoveryInfo discovery{};
    discovery.SDKVersion = NVSDK_NGX_Version_API;
    discovery.FeatureID = NVSDK_NGX_Feature_FrameGeneration;
    discovery.Identifier.IdentifierType = NVSDK_NGX_Application_Identifier_Type_Project_Id;
    discovery.Identifier.v.ProjectDesc.ProjectId = PROJECT;
    discovery.Identifier.v.ProjectDesc.EngineType = NVSDK_NGX_ENGINE_TYPE_CUSTOM;
    discovery.Identifier.v.ProjectDesc.EngineVersion = "1.0";
    discovery.ApplicationDataPath = into.c_str();
    discovery.FeatureInfo = &common;
    std::lock_guard<std::mutex> held(one_at_a_time);
    uint32_t found = 0;
    VkExtensionProperties* wanted = nullptr;
    const NVSDK_NGX_Result result =
        NVSDK_NGX_VULKAN_GetFeatureDeviceExtensionRequirements(instance, physical, &discovery, &found, &wanted);
    if (NVSDK_NGX_FAILED(result) || !wanted) return 0;
    uint32_t written = 0, at = 0;
    for (uint32_t i = 0; i < found; i++) {
        const size_t length = strnlen(wanted[i].extensionName, VK_MAX_EXTENSION_NAME_SIZE);
        if (at + length + 1 > size) break;
        std::memcpy(names + at, wanted[i].extensionName, length);
        names[at + length] = 0;
        at += uint32_t(length) + 1;
        written++;
    }
    return written;
}

void specter_ngx_stop(VkDevice device) {
    std::lock_guard<std::mutex> held(one_at_a_time);
    NVSDK_NGX_VULKAN_Shutdown1(device);
}

struct SpecterFeature {
    NVSDK_NGX_Parameter* parameters;
    NVSDK_NGX_Handle* handle;
};

void specter_ngx_free(SpecterFeature* feature) {
    if (!feature) return;
    std::lock_guard<std::mutex> held(one_at_a_time);
    if (feature->handle) NVSDK_NGX_VULKAN_ReleaseFeature(feature->handle);
    if (feature->parameters) NVSDK_NGX_VULKAN_DestroyParameters(feature->parameters);
    delete feature;
}

// Makes Ray Reconstruction for one pair of sizes; part of the work is recorded into `commands`.
uint32_t specter_ngx_make(VkDevice device, VkCommandBuffer commands, const SpecterSizes* sizes, SpecterFeature** out) {
    std::unique_lock<std::mutex> held(one_at_a_time);
    SpecterFeature* feature = new SpecterFeature{};
    NVSDK_NGX_Result result = NVSDK_NGX_VULKAN_AllocateParameters(&feature->parameters);
    if (NVSDK_NGX_SUCCEED(result)) {
        for (const char* key : {NVSDK_NGX_Parameter_RayReconstruction_Hint_Render_Preset_DLAA,
                                NVSDK_NGX_Parameter_RayReconstruction_Hint_Render_Preset_Quality,
                                NVSDK_NGX_Parameter_RayReconstruction_Hint_Render_Preset_Balanced,
                                NVSDK_NGX_Parameter_RayReconstruction_Hint_Render_Preset_Performance,
                                NVSDK_NGX_Parameter_RayReconstruction_Hint_Render_Preset_UltraPerformance,
                                NVSDK_NGX_Parameter_RayReconstruction_Hint_Render_Preset_UltraQuality})
            NVSDK_NGX_Parameter_SetUI(feature->parameters, key, sizes->model);
        // (any ratio goes; the name only picks its tuning)
        const float ratio = float(sizes->width) / float(sizes->to_width);
        NVSDK_NGX_DLSSD_Create_Params make{};
        make.InDenoiseMode = NVSDK_NGX_DLSS_Denoise_Mode_DLUnified;
        make.InRoughnessMode = NVSDK_NGX_DLSS_Roughness_Mode_Packed;
        make.InUseHWDepth = NVSDK_NGX_DLSS_Depth_Type_HW;
        make.InWidth = sizes->width;
        make.InHeight = sizes->height;
        make.InTargetWidth = sizes->to_width;
        make.InTargetHeight = sizes->to_height;
        make.InPerfQualityValue = ratio > 0.95f   ? NVSDK_NGX_PerfQuality_Value_DLAA
                                  : ratio > 0.62f ? NVSDK_NGX_PerfQuality_Value_MaxQuality
                                  : ratio > 0.54f ? NVSDK_NGX_PerfQuality_Value_Balanced
                                  : ratio > 0.40f ? NVSDK_NGX_PerfQuality_Value_MaxPerf
                                                  : NVSDK_NGX_PerfQuality_Value_UltraPerformance;
        make.InFeatureCreateFlags = NVSDK_NGX_DLSS_Feature_Flags_IsHDR | NVSDK_NGX_DLSS_Feature_Flags_MVLowRes |
                                    NVSDK_NGX_DLSS_Feature_Flags_DepthInverted;
        result = NGX_VULKAN_CREATE_DLSSD_EXT1(device, commands, 1, 1, &feature->handle, feature->parameters, &make);
    }
    if (NVSDK_NGX_FAILED(result) || !feature->handle) {
        held.unlock();
        specter_ngx_free(feature);
        return NVSDK_NGX_FAILED(result) ? result : NVSDK_NGX_Result_Fail;
    }
    *out = feature;
    return result;
}

// Records the cleaning of one frame. It binds pipelines and sets of its own.
uint32_t specter_ngx_run(VkCommandBuffer commands, SpecterFeature* feature, const SpecterInputs* in) {
    std::lock_guard<std::mutex> held(one_at_a_time);
    auto resource = [](const SpecterImage& image, bool written) {
        const VkImageSubresourceRange whole{VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1};
        return NVSDK_NGX_Create_ImageView_Resource_VK(image.view, image.image, whole, image.format, image.width, image.height, written);
    };
    NVSDK_NGX_Resource_VK color = resource(in->color, false), diffuse = resource(in->diffuse, false),
                          specular = resource(in->specular, false), normals = resource(in->normals, false),
                          depth = resource(in->depth, false), motion = resource(in->motion, false), mirrored = resource(in->mirrored, false),
                          out = resource(in->out, true);
    NVSDK_NGX_VK_DLSSD_Eval_Params run{};
    run.pInColor = &color;
    run.pInOutput = &out;
    run.pInDiffuseAlbedo = &diffuse;
    run.pInSpecularAlbedo = &specular;
    run.pInNormals = &normals;
    run.pInRoughness = &normals;
    run.pInDepth = &depth;
    run.pInMotionVectors = &motion;
    run.pInMotionVectorsReflections = &mirrored;
    run.InJitterOffsetX = in->jitter[0];
    run.InJitterOffsetY = in->jitter[1];
    run.InRenderSubrectDimensions = {in->diffuse.width, in->diffuse.height};
    run.InReset = in->reset;
    run.InMVScaleX = 1;
    run.InMVScaleY = 1;
    run.InFrameTimeDeltaInMsec = in->milliseconds;
    return NGX_VULKAN_EVALUATE_DLSSD_EXT(commands, feature->handle, feature->parameters, &run);
}

// Frame Generation: what it makes frames between.
struct SpecterBetween {
    // the game's frame as it is shown, what Specter drew of it before the game's panels (a null image where there is
    // none), the depth and motion of the traced picture, and where the frame made is written
    SpecterImage frame, scene, depth, motion, out;
    // row by row, a point as a row on the left: from the camera's space to the picture's, back, and from the picture's
    // to the one before and back
    float to_picture[16], from_picture[16], to_before[16], from_before[16];
    float position[3], up[3], right[3], forward[3];
    float near_, far_, fov, aspect;
    uint32_t count, index, reset;
};

// Makes Frame Generation for frames of one size and format.
uint32_t specter_ngx_make_between(VkCommandBuffer commands, uint32_t width, uint32_t height, VkFormat format, SpecterFeature** out) {
    std::unique_lock<std::mutex> held(one_at_a_time);
    SpecterFeature* feature = new SpecterFeature{};
    NVSDK_NGX_Result result = NVSDK_NGX_VULKAN_AllocateParameters(&feature->parameters);
    if (NVSDK_NGX_SUCCEED(result)) {
        NVSDK_NGX_DLSSG_Create_Params make{};
        make.Width = width;
        make.Height = height;
        make.NativeBackbufferFormat = format;
        result = NGX_VK_CREATE_DLSSG(commands, 1, 1, &feature->handle, feature->parameters, &make);
    }
    if (NVSDK_NGX_FAILED(result) || !feature->handle) {
        held.unlock();
        specter_ngx_free(feature);
        return NVSDK_NGX_FAILED(result) ? result : NVSDK_NGX_Result_Fail;
    }
    *out = feature;
    return result;
}

// Records the making of one frame between the game's last two.
uint32_t specter_ngx_between(VkCommandBuffer commands, SpecterFeature* feature, const SpecterBetween* in) {
    std::lock_guard<std::mutex> held(one_at_a_time);
    auto resource = [](const SpecterImage& image, bool written) {
        const VkImageSubresourceRange whole{VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1};
        return NVSDK_NGX_Create_ImageView_Resource_VK(image.view, image.image, whole, image.format, image.width, image.height, written);
    };
    NVSDK_NGX_Resource_VK frame = resource(in->frame, false), scene = resource(in->scene, false), depth = resource(in->depth, false),
                          motion = resource(in->motion, false), out = resource(in->out, true);
    NVSDK_NGX_VK_DLSSG_Eval_Params run{};
    run.pBackbuffer = &frame;
    run.pDepth = &depth;
    run.pMVecs = &motion;
    run.pHudless = in->scene.image ? &scene : nullptr;
    run.pOutputInterpFrame = &out;
    NVSDK_NGX_DLSSG_Opt_Eval_Params more{};
    more.multiFrameCount = in->count;
    more.multiFrameIndex = in->index;
    std::memcpy(more.cameraViewToClip, in->to_picture, sizeof more.cameraViewToClip);
    std::memcpy(more.clipToCameraView, in->from_picture, sizeof more.clipToCameraView);
    std::memcpy(more.clipToPrevClip, in->to_before, sizeof more.clipToPrevClip);
    std::memcpy(more.prevClipToClip, in->from_before, sizeof more.prevClipToClip);
    for (int i = 0; i < 4; i++)
        for (int j = 0; j < 4; j++) more.clipToLensClip[i][j] = i == j ? 1.0f : 0.0f;
    // (DLSS-G reads motion in parts of the picture, -1 to 1; Specter's is in pixels of the traced picture)
    more.mvecScale[0] = 1.0f / static_cast<float>(in->motion.width);
    more.mvecScale[1] = 1.0f / static_cast<float>(in->motion.height);
    std::memcpy(more.cameraPos, in->position, sizeof more.cameraPos);
    std::memcpy(more.cameraUp, in->up, sizeof more.cameraUp);
    std::memcpy(more.cameraRight, in->right, sizeof more.cameraRight);
    std::memcpy(more.cameraFwd, in->forward, sizeof more.cameraFwd);
    more.cameraNear = in->near_;
    more.cameraFar = in->far_;
    more.cameraFOV = in->fov;
    more.cameraAspectRatio = in->aspect;
    more.depthInverted = true;
    more.cameraMotionIncluded = true;
    more.reset = in->reset != 0;
    more.mvecsSubrectSize = {in->motion.width, in->motion.height};
    more.depthSubrectSize = {in->depth.width, in->depth.height};
    if (in->scene.image) more.hudLessSubrectSize = {in->scene.width, in->scene.height};
    more.backbufferSubrectSize = {in->frame.width, in->frame.height};
    more.outputInterpSubrectSize = {in->out.width, in->out.height};
    return NGX_VK_EVALUATE_DLSSG(commands, feature->handle, feature->parameters, &run, &more);
}

} // extern "C"
