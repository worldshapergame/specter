-- The test tour. tools/testbed/tour.py puts this in the GMod test copy's lua/autorun and writes data/specter/tour.json;
-- without that file it does nothing. At each stop it waits for the picture to settle, saves it, and times frames.
local PLAN = "specter/tour.json"
if not file.Exists(PLAN, "DATA") then return end

if SERVER then
    util.AddNetworkString("specter_stop")
    net.Receive("specter_stop", function(_, ply)
        if not game.SinglePlayer() then return end
        local pos, ang = net.ReadVector(), net.ReadAngle()
        ply:SetMoveType(MOVETYPE_NOCLIP)
        ply:SetVelocity(-ply:GetVelocity())
        ply:SetPos(pos - Vector(0, 0, 64))
        ply:SetEyeAngles(ang)
        ply:StripWeapons()
    end)
    return
end

local plan = util.JSONToTable(file.Read(PLAN, "DATA"))
local out = "specter/out/"
local stop, frame, times, last, results = 0, 0, {}, 0, {}
local origin, angles

local function go(n)
    stop, frame, times = n, 0, {}
    local s = plan.stops[n]
    if not s then
        file.Write(out .. "times.json", util.TableToJSON(results, true))
        file.Write(out .. "done.txt", "done")
        hook.Remove("PostRender", "specter_tour")
        return
    end
    origin, angles = Vector(s.pos[1], s.pos[2], s.pos[3]), Angle(s.ang[1], s.ang[2], 0)
    net.Start("specter_stop")
    net.WriteVector(origin)
    net.WriteAngle(angles)
    net.SendToServer()
end

hook.Add("CalcView", "specter_tour", function()
    if stop > 0 and plan.stops[stop] then
        return { origin = origin, angles = angles, fov = plan.fov or 90, drawviewer = false }
    end
end)
hook.Add("HUDShouldDraw", "specter_tour", function() return false end)

hook.Add("PostRender", "specter_tour", function()
    if stop == 0 then return end
    local now = SysTime()
    frame = frame + 1
    if frame == plan.settle then
        times = {}
    elseif frame > plan.settle and frame <= plan.settle + plan.frames then
        times[#times + 1] = (now - last) * 1000
    elseif frame == plan.settle + plan.frames + 1 then
        local s = plan.stops[stop]
        local sum = 0
        for _, t in ipairs(times) do sum = sum + t end
        table.sort(times)
        local slow, count = 0, math.max(1, math.floor(#times / 100))
        for i = #times - count + 1, #times do slow = slow + times[i] end
        results[#results + 1] = { name = s.name, mean_ms = sum / #times, slowest_1pct_ms = slow / count }
        file.Write(out .. s.name .. ".png", render.Capture({
            format = "png", x = 0, y = 0, w = ScrW(), h = ScrH(), alpha = false,
        }))
        go(stop + 1)
    end
    last = now
end)

hook.Add("InitPostEntity", "specter_tour", function()
    file.CreateDir("specter/out")
    timer.Simple(plan.wait or 5, function() go(1) end)
end)
