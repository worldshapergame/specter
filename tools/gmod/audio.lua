-- Client-only. Graphics-only builds and other platforms keep the game's own mix.
if system.IsWindows() and jit.arch == "x64" and file.Exists("lua/bin/gmcl_specter_audio_win64.dll", "GAME") then
    local ok, err = pcall(require, "specter_audio")
    if not ok then print("Specter audio unavailable", err) end
end
