-- Only a singleplayer listen server shares an endpoint with its sole listener.
-- Never change recipients, networking or playback on a multiplayer server.
if game.SinglePlayer() and system.IsWindows() and jit.arch == "x64"
        and file.Exists("lua/bin/gmsv_specter_audio_win64.dll", "GAME") then
    local ok, err = pcall(require, "specter_audio")
    if not ok then print("Specter local audio unavailable", err) end
end
