-- Map-only dressing. The trolley moves in the server world so it casts a
-- shadow and can be seen in the shop mirror even outside the camera view.
if SERVER then AddCSLuaFile() end
if game.GetMap() ~= "specter_showcase" then return end

if CLIENT then
    -- The stock sprite shader expects particles. Reuse its actual mask
    -- with a model shader so the falling spray also appears in reflections.
    CreateMaterial("quay_spray_stock", "VertexLitGeneric", {
        ["$basetexture"] = "particle/water/watersplash_001a",
        ["$translucent"] = "1", ["$nocull"] = "1", ["$model"] = "1",
        ["$color"] = "[.92 1.15 1.28]"
    })
    return
end

local id = "Specter.LanternQuay"
local function setup()
    hook.Remove("Think", id)
    for _, ent in ipairs(ents.FindByName("quay_frost")) do
        ent:SetMaterial("models/props_c17/frostedglass_01a")
    end
    for _, ent in ipairs(ents.FindByName("quay_fall")) do
        ent:SetMaterial("specter_showcase/quay_fall")
        -- The far edge of the disturbed water dips below the pool.
        if ent:GetPos().z < 0 then
            local pos = ent:GetPos()
            ent:SetPos(Vector(pos.x, pos.y, -14))
            ent:SetAngles(Angle(0, 0, 6))
        end
    end
    local spray = {}
    for i, ent in ipairs(ents.FindByName("quay_spray")) do
        ent:SetAngles(Angle(i % 5 - 2, 0, 76 + i % 7))
        ent:SetMaterial("!quay_spray_stock")
        local position = ent:GetPos()
        local offset = (position.z - 18) / 150 + (position.x % 17) / 17
        spray[i] = {ent, position, offset}
    end
    for _, ent in ipairs(ents.FindByName("quay_chrome")) do
        ent:SetMaterial("phoenix_storms/chrome")
    end
    for _, ent in ipairs(ents.FindByName("quay_plastic")) do
        ent:SetMaterial("phoenix_storms/plastic")
        ent:SetColor(Color(224, 51, 24))
    end

    local hookBlock = ents.FindByName("quay_hoist")[1]
    local load = ents.FindByName("quay_load")[1]
    local dinghy = ents.FindByName("quay_dinghy")[1]
    local mooring = IsValid(dinghy) and dinghy:GetPos()
    if not IsValid(hookBlock) then return end
    local start = hookBlock:GetPos()
    local epoch = CurTime()
    hook.Add("Think", id, function()
        if not IsValid(hookBlock) then hook.Remove("Think", id) return end
        local phase = (CurTime() - epoch) * 0.9
        local position = start + Vector(117 * math.sin(phase), 0, 0)
        hookBlock:SetPos(position)
        if IsValid(load) then load:SetPos(position - Vector(0, 0, 20)) end
        if IsValid(dinghy) and mooring then
            dinghy:SetPos(mooring + Vector(0, 0, 3 * math.sin(phase * 2.4)))
            dinghy:SetAngles(Angle(1.7 * math.cos(phase * 2.4), 68, 4 * math.sin(phase * 2)))
        end
        -- A short fall with outward velocity from the sluice. Only
        -- animate the stock splash models within sight of the east dock.
        local fall = spray[1]
        if not fall then return end
        for _, viewer in ipairs(player.GetHumans()) do
            if viewer:GetPos():DistToSqr(fall[2]) < 1900 * 1900 then
                for _, stream in ipairs(spray) do
                    local ent, lip, offset = unpack(stream)
                    if IsValid(ent) then
                        local t = ((CurTime() - epoch) * 1.48 + offset) % 1
                        ent:SetPos(Vector(lip.x, lip.y - 35*t, 98 - 55*t - 79*t*t))
                    end
                end
                break
            end
        end
    end)
end

hook.Add("InitPostEntity", id, setup)
hook.Add("PostCleanupMap", id, setup)
