-- The live game's sign. tools/live/game.py puts this in the GMod test copy's lua/autorun and takes it out again, so whoever
-- sits before the screen knows that this game is not for them. `specter_live_sign 0` hides it for a picture.
if SERVER then return end
local sign = CreateClientConVar("specter_live_sign", "1", false, false)
-- The mouse and the keys do not move the player, so that pictures taken one after the other show the same place even
-- while somebody uses the desktop; `setpos` and `setang` still do. `specter_live_still 0` gives them back.
local still = CreateClientConVar("specter_live_still", "1", false, false)

hook.Add("InputMouseApply", "specter_live_still", function(cmd)
    if not still:GetBool() then return end
    cmd:SetMouseX(0)
    cmd:SetMouseY(0)
    return true
end)

hook.Add("CreateMove", "specter_live_still", function(cmd)
    if not still:GetBool() then return end
    cmd:ClearMovement()
    cmd:ClearButtons()
end)

hook.Add("InitPostEntity", "specter_live_hints", function()
    -- (leaves the mouse to whoever works beside it: without this the game takes it, even from behind other windows)
    gui.EnableScreenClicker(true)
    notification.AddLegacy = function() end
    notification.AddProgress = function() end
end)

hook.Add("DrawOverlay", "specter_live_sign", function()
    if not sign:GetBool() then return end
    draw.SimpleTextOutlined("TEST  live", "DermaLarge", 16, 12, Color(255, 90, 60), TEXT_ALIGN_LEFT, TEXT_ALIGN_TOP, 2, color_black)
end)
