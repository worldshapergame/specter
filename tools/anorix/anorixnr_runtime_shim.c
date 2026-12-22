// Anorix runtime shim: forwards the runtime's exports to the real runtime saved beside it as
// `anorixnr_runtime_real.dll`, and does what the helper and its bridge have no way to ask for:
//  - Depth. The bridge carries no depth picture, and the runtime's queued ("linear") path wants one to tell what was
//    hidden in the frame before. Specter marks that in the motion picture itself (a motion that leads out of the
//    picture), so the runtime gets a flat depth: no pixel is thrown away for its depth. (Its motion picture was put
//    there once: that read how far a pixel moved as how far away it is, and dropped good history whenever anything
//    moved.)
//  - The runtime's queued path resets its history every frame until its queue/present counter moves; the counter is
//    advanced after each queued frame (the runtime's `present` is never called by the helper).
//  - What Specter tells through a small shared memory, named after this process (`SpecterAnorix-<process id>`): how much
//    of Anorix's detail and colour is kept, how often each picture goes through the network, and when the view jumped.
//    Without it the helper's own settings stay. Passes after the first run here, on the card, without another trip of the
//    picture through the CPU.
//  - Anorix's preset from `ANORIX_PRESET` (1 to 8; 1 is the trained appearance network), put into the settings.
//  - The helper waits with Sleep(1), which is up to 16 ms where nobody asked for a finer clock: asked for here.
#define COBJMACROS
#define WIDL_EXPLICIT_AGGREGATE_RETURNS
#include <windows.h>
#include <d3d12.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static HMODULE g_self;
static HMODULE g_real;
static void *g_fn[15];

static const char *g_names[15] = {
    "anorixnr_create",
    "anorixnr_default_settings",
    "anorixnr_destroy",
    "anorixnr_get_status",
    "anorixnr_loader_thread",
    "anorixnr_present",
    "anorixnr_process",
    "anorixnr_process_queue",
    "anorixnr_set_settings",
    "anorixnr_upscaler_create",
    "anorixnr_upscaler_destroy",
    "anorixnr_upscaler_evaluate",
    "anorixnr_upscaler_get_status",
    "anorixnr_upscaler_last_error",
    "anorixnr_upscaler_loader_thread",
};

static void fine_clock(void) {
    HMODULE ntdll = GetModuleHandleW(L"ntdll.dll");
    if (!ntdll) return;
    typedef LONG(NTAPI * set_t)(ULONG, BOOLEAN, PULONG);
    set_t set = (set_t)(void *)GetProcAddress(ntdll, "NtSetTimerResolution");
    ULONG now = 0;
    if (set) set(5000, TRUE, &now);  // (half a millisecond)
}

static void load_real(void) {
    if (g_real) return;
    wchar_t path[MAX_PATH];
    DWORD n = GetModuleFileNameW(g_self, path, MAX_PATH);
    if (n == 0 || n >= MAX_PATH - 32) return;
    wchar_t *slash = wcsrchr(path, L'\\');
    if (!slash) return;
    wcscpy(slash + 1, L"anorixnr_runtime_real.dll");
    g_real = LoadLibraryW(path);
    if (!g_real) return;
    for (int i = 0; i < 15; i++) g_fn[i] = (void *)GetProcAddress(g_real, g_names[i]);
    fine_clock();
}

BOOL WINAPI DllMain(HINSTANCE h, DWORD reason, LPVOID reserved) {
    (void)reserved;
    if (reason == DLL_PROCESS_ATTACH) {
        g_self = h;
        DisableThreadLibraryCalls(h);
    }
    return TRUE;
}

typedef int64_t (*long_fn_t)(int64_t, int64_t, int64_t, int64_t, int64_t, int64_t, int64_t, int64_t);
static int64_t call_idx(int idx, int64_t a, int64_t b, int64_t c, int64_t d, int64_t e, int64_t f, int64_t g, int64_t h) {
    load_real();
    long_fn_t fn = (long_fn_t)g_fn[idx];
    if (!fn) return -1000;
    return fn(a, b, c, d, e, f, g, h);
}

#define FWD(name, idx) \
    __declspec(dllexport) int64_t name(int64_t a, int64_t b, int64_t c, int64_t d, int64_t e, int64_t f, int64_t g, int64_t h) { \
        return call_idx(idx, a, b, c, d, e, f, g, h); \
    }
FWD(anorixnr_create, 0)
FWD(anorixnr_default_settings, 1)
FWD(anorixnr_get_status, 3)
FWD(anorixnr_loader_thread, 4)
FWD(anorixnr_present, 5)
FWD(anorixnr_process, 6)
FWD(anorixnr_upscaler_create, 9)
FWD(anorixnr_upscaler_destroy, 10)
FWD(anorixnr_upscaler_evaluate, 11)
FWD(anorixnr_upscaler_get_status, 12)
FWD(anorixnr_upscaler_last_error, 13)
FWD(anorixnr_upscaler_loader_thread, 14)

// ------------------------------------------------------------------------------------------------ what Specter tells

typedef struct {
    uint32_t size;             // of this, as Specter knows it
    volatile uint32_t shim;    // 1 for the original pair, 2 for arbitrary stacks
    volatile uint32_t passes;  // total calls for this picture
    volatile uint32_t reset;   // nothing of the frames before is in the next picture; set back to 0 here
    volatile float detail;     // 0 the given picture, 1 the network's
    volatile float colour;     // 0 the given picture's hue, 1 the network's, more makes it stronger
} Told;

static Told *told(void) {
    static Told *view;
    static int tries;
    if (view || tries > 2000) return view;
    tries++;
    wchar_t name[64];
    swprintf(name, 64, L"Local\\SpecterAnorix-%lu", GetCurrentProcessId());
    HANDLE map = OpenFileMappingW(FILE_MAP_ALL_ACCESS, FALSE, name);
    if (!map) return NULL;
    Told *there = MapViewOfFile(map, FILE_MAP_ALL_ACCESS, 0, 0, sizeof(Told));
    CloseHandle(map);
    if (!there) return NULL;
    if (there->size < sizeof(Told)) {
        UnmapViewOfFile(there);
        return NULL;
    }
    if (there->size >= sizeof(Told)) there->shim = 2;
    view = there;
    return view;
}

// -------------------------------------------------------------------------------------------------------- settings

#define SETTINGS 0x5c
#define DETAIL_AT 0x20
#define COLOUR_AT 0x30
#define PRESET_AT 0x58

static unsigned char g_settings[SETTINGS];
static int g_have_settings;
static float g_detail = -1, g_colour = -1;  // as last given to the runtime

static int get_preset(void) {
    char buf[32];
    DWORD n = GetEnvironmentVariableA("ANORIX_PRESET", buf, sizeof buf);
    if (n == 0 || n >= sizeof buf) return 0;
    int preset = atoi(buf);
    return preset >= 1 && preset <= 8 ? preset : 0;
}

__declspec(dllexport) int64_t anorixnr_set_settings(int64_t handle, int64_t settings) {
    if (!settings) return call_idx(8, handle, settings, 0, 0, 0, 0, 0, 0);
    int preset = get_preset();
    memcpy(g_settings, (const void *)(uintptr_t)settings, SETTINGS);
    if (preset > 0) memcpy(g_settings + PRESET_AT, &preset, 4);
    g_have_settings = 1;
    memcpy(&g_detail, g_settings + DETAIL_AT, 4);
    memcpy(&g_colour, g_settings + COLOUR_AT, 4);
    return call_idx(8, handle, (int64_t)(uintptr_t)g_settings, 0, 0, 0, 0, 0, 0);
}

static void set_look(int64_t handle, float detail, float colour) {
    if (!g_have_settings || (detail == g_detail && colour == g_colour)) return;
    memcpy(g_settings + DETAIL_AT, &detail, 4);
    memcpy(g_settings + COLOUR_AT, &colour, 4);
    g_detail = detail;
    g_colour = colour;
    call_idx(8, handle, (int64_t)(uintptr_t)g_settings, 0, 0, 0, 0, 0, 0);
}

// -------------------------------------------------------------------------------------------------- pictures of its own

// The runtime's frame, where it is known.
#define COLOUR_PICTURE 0x10
#define COLOUR_STATE 0x18
#define OUT_PICTURE 0x20
#define OUT_STATE 0x28
#define DEPTH_PICTURE 0x38
#define DEPTH_STATE 0x40
#define MOTION_PICTURE 0x48
#define MOTION_STATE 0x50
#define RESET_AT 0x84
#define FRAME 0x88

static const D3D12_RESOURCE_STATES READ = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
static const D3D12_RESOURCE_STATES WRITE = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;

static struct {
    UINT64 width;
    UINT height;
    ID3D12Resource *depth;    // flat
    ID3D12Resource *still;    // no motion anywhere
    ID3D12Resource *between;  // what the first pass made
} g_own;

static void drop_own(void) {
    ID3D12Resource **all[3] = {&g_own.depth, &g_own.still, &g_own.between};
    for (int i = 0; i < 3; i++)
        if (*all[i]) {
            ID3D12Resource_Release(*all[i]);
            *all[i] = NULL;
        }
    g_own.width = g_own.height = 0;
}

static ID3D12Resource *picture(ID3D12Device *device, const D3D12_RESOURCE_DESC *like, DXGI_FORMAT format,
                               D3D12_RESOURCE_FLAGS flags, D3D12_RESOURCE_STATES state) {
    D3D12_HEAP_PROPERTIES heap = {.Type = D3D12_HEAP_TYPE_DEFAULT, .CreationNodeMask = 1, .VisibleNodeMask = 1};
    D3D12_RESOURCE_DESC desc = *like;
    desc.Alignment = 0;
    desc.Format = format;
    desc.Flags = flags;
    desc.MipLevels = 1;
    ID3D12Resource *made = NULL;
    // (new memory is all 0 unless it is asked not to be)
    if (FAILED(ID3D12Device_CreateCommittedResource(device, &heap, D3D12_HEAP_FLAG_NONE, &desc, state, NULL,
                                                    &IID_ID3D12Resource, (void **)&made)))
        return NULL;
    return made;
}

// Its own pictures, as large as the one given back. (The helper has waited for the card before it comes again, so those
// of another size are in no use any more.)
static int own(ID3D12Resource *out) {
    D3D12_RESOURCE_DESC desc;
    out->lpVtbl->GetDesc(out, &desc);
    if (g_own.depth && g_own.width == desc.Width && g_own.height == desc.Height) return 1;
    drop_own();
    ID3D12Device *device = NULL;
    if (FAILED(ID3D12Resource_GetDevice(out, &IID_ID3D12Device, (void **)&device))) return 0;
    g_own.depth = picture(device, &desc, DXGI_FORMAT_R32_FLOAT, D3D12_RESOURCE_FLAG_NONE, READ);
    g_own.still = picture(device, &desc, DXGI_FORMAT_R16G16_FLOAT, D3D12_RESOURCE_FLAG_NONE, READ);
    g_own.between = picture(device, &desc, desc.Format, desc.Flags, WRITE);
    ID3D12Device_Release(device);
    if (!g_own.depth || !g_own.still || !g_own.between) {
        drop_own();
        return 0;
    }
    g_own.width = desc.Width;
    g_own.height = desc.Height;
    return 1;
}

static void put(unsigned char *frame, int at, ID3D12Resource *picture, int state_at, D3D12_RESOURCE_STATES state) {
    uint32_t in = (uint32_t)state;
    memcpy(frame + at, &picture, sizeof picture);
    memcpy(frame + state_at, &in, 4);
}

static int64_t one_pass(int64_t handle, int64_t queue, unsigned char *frame, int64_t d, int64_t e, int64_t f, int64_t g, int64_t h) {
    int64_t rc = call_idx(7, handle, queue, (int64_t)(uintptr_t)frame, d, e, f, g, h);
    if (rc == 0) {
        uint64_t *counter = (uint64_t *)(uintptr_t)(handle + 0x1c0);
        *counter = *counter + 1;
    }
    return rc;
}

static int64_t process(int64_t handle, int64_t queue, int64_t given, int64_t d, int64_t e, int64_t f, int64_t g, int64_t h) {
    if (!handle || !given || *(uint32_t *)(uintptr_t)given < FRAME)
        return call_idx(7, handle, queue, given, d, e, f, g, h);
    unsigned char frame[FRAME];
    memcpy(frame, (const void *)(uintptr_t)given, FRAME);
    ID3D12Resource *out = *(ID3D12Resource **)(frame + OUT_PICTURE);
    uint32_t out_state = *(uint32_t *)(frame + OUT_STATE);
    int mine = out && own(out);
    if (mine && *(void **)(frame + DEPTH_PICTURE) == NULL)
        put(frame, DEPTH_PICTURE, g_own.depth, DEPTH_STATE, READ);
    Told *t = told();
    if (!t) return one_pass(handle, queue, frame, d, e, f, g, h);
    float detail = t->detail, colour = t->colour;
    if (t->reset) {
        uint32_t yes = 1;
        memcpy(frame + RESET_AT, &yes, 4);
        t->reset = 0;
    }
    uint32_t count = t->passes;
    if (count < 1) count = 1; // initial handshake, before the first tell
    if ((!mine && count > 1) || count > 32) return -1;
    // The helper owns both textures until the queue fence. Choose the first
    // destination by parity so the final pass always writes the shared output.
    // The runtime restores each resource to its declared state after each call.
    for (uint32_t i = 0; i < count; ++i) {
        int last = i + 1 == count;
        int to_out = ((count - i) & 1) != 0;
        ID3D12Resource *dst = to_out ? out : g_own.between;
        D3D12_RESOURCE_STATES state = to_out ? (D3D12_RESOURCE_STATES)out_state : WRITE;
        put(frame, OUT_PICTURE, dst, OUT_STATE, state);
        set_look(handle, detail, last || colour < 1 ? colour : 1);
        int64_t rc = one_pass(handle, queue, frame, d, e, f, g, h);
        if (rc != 0 || last) return rc;
        // These calls are all for the same instant, in the same model session.
        put(frame, COLOUR_PICTURE, dst, COLOUR_STATE, state);
        put(frame, MOTION_PICTURE, g_own.still, MOTION_STATE, READ);
        memset(frame + RESET_AT, 0, 4);
    }
    return -1;
}


// Optional GPU transport. The normal helper opens the runtime and warms the network.
// After that Specter can send the exact same frame via three shared D3D12 textures.
// Only one request may be outstanding. The Vulkan submission has completed before
// request, and the D3D queue must complete before we acknowledge it.
typedef struct {
    Told options;
    volatile LONG generation;
    uint32_t width, height;
    volatile LONG result;
    HANDLE handles[5]; // input, motion, output, request, completion
    volatile LONG frames;
} Link;
_Static_assert(offsetof(Link, handles) == 40, "Specter protocol");

static struct {
    ID3D12Resource *images[3];
    ID3D12Fence *fence;
    ID3D12CommandQueue *queue;
    HANDLE done, thread, stop;
    Link *link;
    int64_t runtime;
    unsigned char frame[FRAME];
} shared;

static DWORD WINAPI serve(void *unused) {
    Link *link = shared.link;
    HANDLE wait[] = {shared.stop, link->handles[3]};
    UINT64 serial = 0;
    while (WaitForMultipleObjects(2, wait, FALSE, INFINITE) == WAIT_OBJECT_0+1) {
        unsigned char frame[FRAME];
        memcpy(frame,shared.frame,FRAME);
        put(frame,COLOUR_PICTURE,shared.images[0],COLOUR_STATE,D3D12_RESOURCE_STATE_COMMON);
        put(frame,MOTION_PICTURE,shared.images[1],MOTION_STATE,D3D12_RESOURCE_STATE_COMMON);
        put(frame,OUT_PICTURE,shared.images[2],OUT_STATE,D3D12_RESOURCE_STATE_COMMON);
        memset(frame + RESET_AT,0,4);
        int64_t rc = process(shared.runtime,(intptr_t)shared.queue,(intptr_t)frame,0,0,0,0,0);
        ++serial;
        if (FAILED(ID3D12CommandQueue_Signal(shared.queue, shared.fence, serial)) ||
            FAILED(ID3D12Fence_SetEventOnCompletion(shared.fence, serial, shared.done)) ||
            WaitForSingleObject(shared.done,5000) != WAIT_OBJECT_0 ||
            ID3D12Fence_GetCompletedValue(shared.fence) == UINT64_MAX) rc = -1;
        if (rc == 0) InterlockedIncrement(&link->frames);
        InterlockedExchange(&link->result, rc == 0 ? 1 : -1);
        SetEvent(link->handles[4]);
        if (rc != 0) break;
    }
    return 0;
}

static LONG generation;
static int warm;
static void disconnect(void) {
    Link *link = shared.link;
    warm = 0;
    if (!link) return;
    InterlockedExchange(&link->generation,0);
    if (shared.thread) {
        SetEvent(shared.stop);
        WaitForSingleObject(shared.thread, INFINITE);
        CloseHandle(shared.thread);
    }
    if (shared.stop) CloseHandle(shared.stop);
    if (shared.done) CloseHandle(shared.done);
    if (shared.fence) ID3D12Fence_Release(shared.fence);
    if (shared.queue) ID3D12CommandQueue_Release(shared.queue);
    for (int i=0;i<5;i++) {
        if (i<3 && shared.images[i]) ID3D12Resource_Release(shared.images[i]);
        if (link->handles[i]) CloseHandle(link->handles[i]);
        link->handles[i] = NULL;
    }
    memset(&shared,0,sizeof shared);
}

static void connect_gpu(int64_t handle, ID3D12CommandQueue *queue, unsigned char *frame) {
    Told *options = told();
    if (!options || options->size < sizeof(Link) || !queue || !g_own.depth) return;
    ID3D12Device *dev = NULL;
    if (FAILED(ID3D12CommandQueue_GetDevice(queue,&IID_ID3D12Device,(void **)&dev))) return;
    Link *link = (Link *)options;
    shared.link = link;
    shared.runtime = handle;
    shared.queue = queue;
    ID3D12CommandQueue_AddRef(queue);
    memcpy(shared.frame,frame,FRAME);
    D3D12_HEAP_PROPERTIES heap = {.Type=D3D12_HEAP_TYPE_DEFAULT, .CreationNodeMask=1, .VisibleNodeMask=1};
    D3D12_RESOURCE_DESC desc;
    g_own.between->lpVtbl->GetDesc(g_own.between,&desc);
    desc.Flags = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
    if (desc.Format != DXGI_FORMAT_R16G16B16A16_FLOAT) goto fail;
    for (int i=0;i<3;i++) {
        desc.Format = i==1 ? DXGI_FORMAT_R16G16_FLOAT : DXGI_FORMAT_R16G16B16A16_FLOAT;
        if (FAILED(ID3D12Device_CreateCommittedResource(dev,&heap,D3D12_HEAP_FLAG_SHARED,&desc,
            D3D12_RESOURCE_STATE_COMMON,NULL,&IID_ID3D12Resource,(void **)&shared.images[i]))) goto fail;
        if (FAILED(ID3D12Device_CreateSharedHandle(dev,(ID3D12DeviceChild *)shared.images[i],NULL,
            GENERIC_ALL,NULL,&link->handles[i]))) goto fail;
    }
    if (FAILED(ID3D12Device_CreateFence(dev,0,D3D12_FENCE_FLAG_NONE,&IID_ID3D12Fence,(void **)&shared.fence))) goto fail;
    shared.stop = CreateEventW(NULL,TRUE,FALSE,NULL);
    shared.done = CreateEventW(NULL,FALSE,FALSE,NULL);
    link->handles[3] = CreateEventW(NULL,FALSE,FALSE,NULL);
    link->handles[4] = CreateEventW(NULL,FALSE,FALSE,NULL);
    if (!shared.stop || !shared.done || !link->handles[3] || !link->handles[4]) goto fail;
    link->width = (UINT)desc.Width;
    link->height = desc.Height;
    link->frames = 0;
    shared.thread = CreateThread(NULL,0,serve,NULL,0,NULL);
    if (!shared.thread) goto fail;
    ID3D12Device_Release(dev);
    InterlockedExchange(&link->generation,++generation);
    return;
fail:
    ID3D12Device_Release(dev);
    disconnect();
}

__declspec(dllexport) int64_t anorixnr_process_queue(int64_t handle, int64_t queue, int64_t given, int64_t d, int64_t e, int64_t f, int64_t g, int64_t h) {
    unsigned char *frame=(unsigned char *)(uintptr_t)given;
    if (shared.link && (handle!=shared.runtime || !frame ||
        *(uint32_t *)(frame+0x2c)!=shared.link->width || *(uint32_t *)(frame+0x30)!=shared.link->height))
        disconnect();
    int64_t rc=process(handle,queue,given,d,e,f,g,h);
    if (rc==0 && frame && *(uint32_t *)frame==FRAME && !shared.link && ++warm==64)
        connect_gpu(handle,(ID3D12CommandQueue *)(uintptr_t)queue,frame);
    return rc;
}

__declspec(dllexport) int64_t anorixnr_destroy(int64_t a, int64_t b, int64_t c, int64_t d, int64_t e, int64_t f, int64_t g, int64_t h) {
    disconnect();
    int64_t rc = call_idx(2, a, b, c, d, e, f, g, h);
    drop_own();
    g_have_settings = 0;
    return rc;
}
