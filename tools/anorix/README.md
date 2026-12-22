# Play copy Anorix integration

This local wrapper is based on the two-pass shim in runs/anx/shim. It targets the
Windows x64 Anorix runtime delivered with this Play copy. The real runtime here
has SHA-256 EF4B115468C66E4D737AD93715EBC87ACDFCE6739926152904DEA9C51389038D.
Its frame, settings and counter offsets are version-specific. Check those before
changing the runtime. Never replace an unrelated runtime with this wrapper.

Build from the Specter root with MinGW-w64.

    gcc -shared -O2 -Wall tools/anorix/anorixnr_runtime_shim.c -o runs/play/native-perf/direct.dll -ld3d12 -ldxguid -luuid

The installed wrapper is anorixnr_runtime.dll in the Play bin/win64/anorix folder.
It loads anorixnr_runtime_real.dll alongside it. Keep the two separate. The original
Play wrapper and settings are saved in runs/play/native-perf as original-shim.dll
and original.txt. The desktop launcher does not need to be changed.

The first 24 bytes of the SpecterAnorix mapping still serve older wrappers. After
warm-up a compatible helper publishes three texture handles, two events and a
generation number. The renderer imports them once. It releases the inputs to D3D12
after the Vulkan transfers finish. The helper uses full precision as supplied by
the renderer (linear RGBA16F and RG16F motion), runs the selected number of passes in one session
and signals completion after its own queue fence. The shim reports protocol 2
in the existing mapping. After the first call the motion field is zero, the
input is the preceding result and reset stays clear. Parity selects the first
destination so that alternating the intermediate and output textures ends on
the output even for odd counts. Colour strength above one applies only on the
last pass. For zero the renderer bypasses the helper entirely.
The renderer consumes that result for the current frame. No previous result is
substituted. A size change retires the textures with the older frames.

If import is unavailable the regular host transfer path still works. A failed
in-flight request disables Anorix for the session instead of returning stale
pixels. Look for Anorix shared frame in specter.log and verify the pass count.
