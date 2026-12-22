-- Use accepted discharges, independent of the tracer or the muzzle sprite animation.
if SERVER then
    AddCSLuaFile()
    util.AddNetworkString("specter_muzzle")
    local last = setmetatable({}, {__mode="k"})
    hook.Add("PostEntityFireBullets","SpecterDischarge",function(ent,shot)
        local trace = shot.Trace
        if not IsValid(ent) or not trace or not trace.StartPos or not trace.Normal then return end
        -- A shotgun reports one event per pellet.
        local tick = engine.TickCount()
        if last[ent] == tick then return end
        last[ent] = tick
        net.Start("specter_muzzle")
        net.WriteEntity(ent)
        net.WriteVector(trace.StartPos)
        net.WriteNormal(trace.Normal)
        net.SendPVS(trace.StartPos)
    end)
    return
end

net.Receive("specter_muzzle",function()
    local ent, src, dir = net.ReadEntity(), net.ReadVector(), net.ReadNormal()
    if not IsValid(ent) then return end
    local gun = ent
    if ent:IsPlayer() or ent:IsNPC() then gun = ent:GetActiveWeapon() end
    if ent == LocalPlayer() and not ent:ShouldDrawLocalPlayer() then gun = ent:GetViewModel() end
    local muzzle = src + dir*24
    if IsValid(gun) then
        local id = gun:LookupAttachment("muzzle")
        local at = id > 0 and gun:GetAttachment(id)
        if at and at.Pos:DistToSqr(src)<96*96 then muzzle = at.Pos end
    end
    local light = DynamicLight(65536+ent:EntIndex())
    if not light then return end
    light.pos = muzzle
    light.r, light.g, light.b = 255, 176, 96
    light.brightness, light.size = 3, 144
    light.decay, light.dietime = 1200, CurTime()+0.08
end)
