// The calls into NVIDIA's NGX library that Ray Reconstruction takes, in plain C for src/ngx.rs. Everything here answers
// with NGX's own result number.
#include <filesystem>
#include <string>
#include <vector>

#include <vulkan/vulkan.h>

#include <nvsdk_ngx_vk.h>

#include <nvsdk_ngx_helpers_vk.h>

#include <nvsdk_ngx_helpers_dlssd_vk.h>

namespace {
const char PROJECT[] = "cf667fae-e654-49b1-b46a-7df5a2cb4f3b";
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
// and its driver have Ray Reconstruction.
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
    *there = 0;
    NVSDK_NGX_Result result =
        NVSDK_NGX_VULKAN_Init_with_ProjectID(PROJECT, NVSDK_NGX_ENGINE_TYPE_CUSTOM, "1.0", into.c_str(), instance, physical, device,
                                             get_instance, get_device, &common, NVSDK_NGX_Version_API);
    if (NVSDK_NGX_FAILED(result)) return result;
    NVSDK_NGX_Parameter* known = nullptr;
    result = NVSDK_NGX_VULKAN_GetCapabilityParameters(&known);
    if (NVSDK_NGX_SUCCEED(result) && known) {
        int answer = 0;
        NVSDK_NGX_Parameter_GetI(known, NVSDK_NGX_Parameter_SuperSamplingDenoising_Available, &answer);
        *there = answer != 0;
        NVSDK_NGX_VULKAN_DestroyParameters(known);
    }
    return result;
}

void specter_ngx_stop(VkDevice device) { NVSDK_NGX_VULKAN_Shutdown1(device); }

struct SpecterFeature {
    NVSDK_NGX_Parameter* parameters;
    NVSDK_NGX_Handle* handle;
};

void specter_ngx_free(SpecterFeature* feature) {
    if (!feature) return;
    if (feature->handle) NVSDK_NGX_VULKAN_ReleaseFeature(feature->handle);
    if (feature->parameters) NVSDK_NGX_VULKAN_DestroyParameters(feature->parameters);
    delete feature;
}

// Makes Ray Reconstruction for one pair of sizes; part of the work is recorded into `commands`.
uint32_t specter_ngx_make(VkDevice device, VkCommandBuffer commands, const SpecterSizes* sizes, SpecterFeature** out) {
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
        specter_ngx_free(feature);
        return NVSDK_NGX_FAILED(result) ? result : NVSDK_NGX_Result_Fail;
    }
    *out = feature;
    return result;
}

// Records the cleaning of one frame. It binds pipelines and sets of its own.
uint32_t specter_ngx_run(VkCommandBuffer commands, SpecterFeature* feature, const SpecterInputs* in) {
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
    run.InRenderSubrectDimensions = {in->color.width, in->color.height};
    run.InReset = in->reset;
    run.InMVScaleX = 1;
    run.InMVScaleY = 1;
    run.InFrameTimeDeltaInMsec = in->milliseconds;
    return NGX_VULKAN_EVALUATE_DLSSD_EXT(commands, feature->handle, feature->parameters, &run);
}

} // extern "C"
