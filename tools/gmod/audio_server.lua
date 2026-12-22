-- A local listen server shares Specter's mixer with exactly one listener.
if not SERVER or not game.SinglePlayer() or not system.IsWindows() or jit.arch ~= "x64" then return end
if not file.Exists("lua/bin/gmsv_specter_audio_win64.dll", "GAME") then return end
local loaded, message = pcall(require, "specter_audio")
if not loaded then print("Specter local audio unavailable", message) end
