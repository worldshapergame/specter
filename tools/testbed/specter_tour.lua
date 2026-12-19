-- The test tour. tools/testbed/tour.py puts this in the GMod test copy's lua/autorun and writes data/specter/tour.json;
-- without that file it does nothing. At each stop it waits for the picture to settle, saves it, and times frames.
-- A stop with `film` saves so many pictures more, one frame after the other; with `to` the camera goes there meanwhile.
-- A stop with `turn` turns so many degrees a frame, and one with `from` comes from there, to end as the others stand.
-- A stop with `outside` is wherever the map shows most of its sky over open ground, the same in every run.
-- A thing of kind `lamp` is the lamp tool's: `texture`, `fov`, `far` and `brightness` as it has them.
-- A stop with `changes` does something to its things at given frames after settling: moves, turns, colours, sets a value
-- of theirs (`set`) or takes away;
-- or `fire`s an input at the map's own things of a `class` (doors by default) `within` so far of `near`.
-- A thing with `material` is painted with it, as the game's material tool does.
-- A stop with `play` is seen through the player's own eyes, hands and panels included, and `press` holds keys down there;
-- with `walk` the player has their feet on the ground, and walks where `press` (8: forward) sends them; `behind` sees them
-- from so far behind. `after` is the frame the keys and the turning begin at.
local PLAN = "specter/tour.json"
if not file.Exists(PLAN, "DATA") then return end
local plan = util.JSONToTable(file.Read(PLAN, "DATA"))

if SERVER then
    util.AddNetworkString("specter_stop")
    util.AddNetworkString("specter_change")

    -- Things to look at, standing still so that every run shows the same
    local placed = {}
    local function place(thing)
        local pos, ang = Vector(unpack(thing.pos)), Angle(thing.pitch or 0, thing.yaw or 0, 0)
        if thing.kind == "decal" then return util.Decal(thing.name, pos, Vector(unpack(thing.to))) end
        local class = ({ prop = "prop_physics", ragdoll = "prop_ragdoll", fire = "env_fire", sprite = "env_sprite", walker = "prop_dynamic", lamp = "gmod_lamp" })[thing.kind]
        local ent = ents.Create(class or thing.class)
        if thing.model then ent:SetModel(thing.model) end
        ent:SetPos(pos)
        ent:SetAngles(ang)
        if thing.color then ent:SetColor(Color(unpack(thing.color))) end
        if thing.material then ent:SetMaterial(thing.material) end
        for key, value in pairs(thing.keys or {}) do ent:SetKeyValue(key, tostring(value)) end
        if thing.kind == "fire" then
            for key, value in pairs({ health = 1000, firesize = 64, fireattack = 1, damagescale = 0, StartDisabled = 0, spawnflags = 1 + 2 + 4 + 128 }) do
                ent:SetKeyValue(key, value)
            end
        elseif thing.kind == "sprite" then
            for key, value in pairs({ model = "sprites/light_glow02_add.vmt", rendermode = 9, rendercolor = "255 220 120", scale = 1, spawnflags = 1 }) do
                ent:SetKeyValue(key, tostring(value))
            end
        elseif thing.kind == "npc" then
            ent:SetKeyValue("spawnflags", tostring(SF_NPC_WAIT_FOR_SCRIPT + SF_NPC_GAG))
        elseif thing.kind == "lamp" then
            -- As the lamp tool makes one: a map's projected texture underneath, with its `texture`
            ent:SetModel(thing.model or "models/lamps/torch.mdl")
            ent:SetFlashlightTexture(thing.texture or "effects/flashlight001")
            ent:SetLightFOV(thing.fov or 90)
            ent:SetDistance(thing.far or 1024)
            ent:SetBrightness(thing.brightness or 4)
            ent:Switch(true)
        end
        ent:Spawn()
        if thing.kind == "lamp" then
            local body = ent:GetPhysicsObject()
            if IsValid(body) then body:EnableMotion(false) end
        end
        ent:Activate()
        placed[#placed + 1] = ent
        if thing.kind == "prop" then
            -- Down to the ground, by its own lowest point
            local ground = util.TraceLine({ start = pos, endpos = pos - Vector(0, 0, 500), filter = ent }).HitPos
            local mins, maxs = ent:GetRotatedAABB(ent:OBBMins(), ent:OBBMaxs())
            ent:SetPos(ground - Vector(0, 0, math.min(mins.z, maxs.z)))
            local body = ent:GetPhysicsObject()
            if IsValid(body) then body:EnableMotion(false) end
        elseif thing.kind == "fire" then
            ent:Fire("StartFire")
        elseif thing.kind == "npc" then
            ent:SetSchedule(SCHED_NPC_FREEZE)
        elseif thing.kind == "walker" then
            -- To and fro across its place, walking all the while
            ent:Fire("SetDefaultAnimation", thing.walk)
            ent:Fire("SetAnimation", thing.walk)
            local side, reach, speed = ang:Forward(), thing.reach or 60, thing.speed or 70
            hook.Add("Tick", ent, function()
                local at = (CurTime() * speed / reach) % 4
                local there = at < 2
                ent:SetPos(pos + side * reach * (there and at - 1 or 3 - at))
                ent:SetAngles(there and ang or ang + Angle(0, 180, 0))
            end)
        end
    end

    -- Where most of the sky is seen, and something of the ground: of many places the best, looking the best way
    local function outside()
        local least, most = game.GetWorld():GetModelBounds()
        local room = ents.FindByClass("sky_camera")[1]
        local starts = ents.FindByClass("info_player_*")
        local best, where, way = -1, vector_origin, angle_zero
        math.randomseed(1)
        for i = 1, 20000 do
            local start = starts[i]
            local pos = IsValid(start) and start:GetPos() + Vector(0, 0, 64)
                or Vector(math.Rand(least.x, most.x), math.Rand(least.y, most.y), math.Rand(least.z, most.z))
            local function look(along, far)
                return util.TraceLine({ start = pos, endpos = pos + along * far, mask = MASK_SOLID_BRUSHONLY })
            end
            if util.IsInWorld(pos) and look(vector_up, 3e4).HitSky then
                local ground = look(-vector_up, 4000)
                pos = ground.HitPos + Vector(0, 0, 64)
                -- (the room of the surroundings has a sky as well)
                if ground.Hit and not ground.HitSky and util.IsInWorld(pos) and not (room and room:TestPVS(pos)) then
                    local yaw = math.random(0, 11) * 30
                    local found = IsValid(start) and 1 or 0
                    for pitch = -40, 10, 10 do
                        for aside = -40, 40, 20 do
                            local hit = look(Angle(pitch, yaw + aside, 0):Forward(), 4000)
                            if hit.HitSky or not hit.Hit then found = found + 1 end
                        end
                    end
                    if found > best then best, where, way = found, pos, Angle(-12, yaw, 0) end
                end
            end
        end
        return where, way
    end

    net.Receive("specter_change", function()
        if not game.SinglePlayer() then return end
        local change = plan.stops[net.ReadUInt(16)].changes[net.ReadUInt(16)]
        if change.fire then
            -- The map's own things of a class near a place get an input, as doors `Open`
            for _, ent in ipairs(ents.FindInSphere(Vector(unpack(change.near)), change.within or 128)) do
                if ent:GetClass() == (change.class or "prop_door_rotating") then ent:Fire(change.fire) end
            end
            return
        end
        local ent = placed[change.thing]
        if not IsValid(ent) then return end
        if change.move then ent:SetPos(ent:GetPos() + Vector(unpack(change.move))) end
        if change.turn then ent:SetAngles(ent:GetAngles() + Angle(0, change.turn, 0)) end
        if change.color then ent:SetColor(Color(unpack(change.color))) end
        -- (a value of its own, as { Tint = { 1, 0.3, 0.3 } } calls its SetTint with that as a vector)
        for key, value in pairs(change.set or {}) do
            ent["Set" .. key](ent, istable(value) and Vector(unpack(value)) or value)
        end
        if change.model then ent:SetModel(change.model) end
        if change.remove then ent:Remove() end
    end)

    local ready = false
    net.Receive("specter_stop", function(_, ply)
        if not game.SinglePlayer() then return end
        local s = plan.stops[net.ReadUInt(16)]
        if not s then return end
        local pos, ang
        if s.outside then
            pos, ang = outside()
            net.Start("specter_stop")
            net.WriteVector(pos)
            net.WriteAngle(ang)
            net.Send(ply)
        else
            pos, ang = Vector(unpack(s.pos)), Angle(s.ang[1], s.ang[2], 0)
        end
        if not ready then
            ready = true
            for _, thing in ipairs(plan.things or {}) do place(thing) end
        end
        ply:SetMoveType(s.walk and MOVETYPE_WALK or MOVETYPE_NOCLIP)
        ply:SetNoTarget(true)
        ply:SetVelocity(-ply:GetVelocity())
        -- So near to what is ahead
        if s.near then
            local ahead = util.TraceLine({ start = pos, endpos = pos + ang:Forward() * 4096, filter = ply })
            pos = ahead.HitPos - ang:Forward() * s.near
        end
        ply:SetPos(pos - Vector(0, 0, 64))
        ply:SetEyeAngles(ang)
        ply:StripWeapons()
        if s.weapon then
            local weapon = ply:Give(s.weapon)
            if IsValid(weapon) then
                if weapon:GetPrimaryAmmoType() >= 0 then ply:GiveAmmo(9999, weapon:GetPrimaryAmmoType(), true) end
                ply:SelectWeapon(s.weapon)
            end
        end
        if ply:FlashlightIsOn() ~= (s.flashlight or false) then ply:Flashlight(s.flashlight or false) end
        -- Switches of the map's own, such as { "ColourRoomLights", "TurnOn" }, or with a value: { "daytime", "SetTime", "18" }
        for _, switch in ipairs(s.switches or {}) do
            for _, ent in ipairs(ents.FindByName(switch[1])) do ent:Fire(switch[2], switch[3] or "") end
        end
    end)
    return
end

local out = "specter/out/"
local stop, frame, times, ticks, last, results = 0, 0, {}, {}, 0, {}
local origin, angles
local thrown = {}

-- A stop's own lights: `flare` is what muzzle flashes are, `projector` what lamps and flashlights are
local function lights(of)
    for _, old in ipairs(thrown) do old:Remove() end
    thrown = {}
    for _, light in ipairs(of) do
        if light.kind == "projector" then
            local one = ProjectedTexture()
            one:SetTexture(light.texture or "effects/flashlight001")
            one:SetPos(Vector(unpack(light.pos)))
            one:SetAngles(Angle(light.ang[1], light.ang[2], 0))
            one:SetFOV(light.fov or 90)
            one:SetFarZ(light.far or 1000)
            one:SetBrightness(light.brightness or 1)
            one:SetColor(Color(unpack(light.color or { 255, 255, 255 })))
            one:Update()
            thrown[#thrown + 1] = one
        end
    end
end

hook.Add("Think", "specter_tour_flares", function()
    local s = plan.stops[stop]
    for number, light in ipairs(s and s.lights or {}) do
        if light.kind == "flare" then
            local one = DynamicLight(4000 + number)
            if one then
                one.pos = Vector(unpack(light.pos))
                one.r, one.g, one.b = unpack(light.color or { 255, 255, 255 })
                one.brightness = light.brightness or 1
                one.size = light.size or 256
                one.decay = 0
                one.dietime = CurTime() + 0.5
            end
        end
    end
end)

local function go(n)
    stop, frame, times = n, 0, {}
    local s = plan.stops[n]
    lights(s and s.lights or {})
    if not s then
        file.Write(out .. "times.json", util.TableToJSON(results, true))
        file.Write(out .. "done.txt", "done")
        hook.Remove("PostRender", "specter_tour")
        return
    end
    if s.outside then
        origin, angles = origin or vector_origin, angles or angle_zero
    else
        origin, angles = Vector(s.pos[1], s.pos[2], s.pos[3]), Angle(s.ang[1], s.ang[2], 0)
    end
    net.Start("specter_stop")
    net.WriteUInt(n, 16)
    net.SendToServer()
end

net.Receive("specter_stop", function() origin, angles = net.ReadVector(), net.ReadAngle() end)

hook.Add("CalcView", "specter_tour", function(_, eyes, way)
    local behind = stop > 0 and plan.stops[stop] and plan.stops[stop].behind
    if behind then return { origin = eyes - way:Forward() * behind, angles = way, fov = plan.fov or 90, drawviewer = true } end
    if stop > 0 and plan.stops[stop] and not plan.stops[stop].play then
        -- A stop that turns ends where it would stand
        local left = plan.settle + plan.frames + 1 - (frame + 1)
        local turned = Angle(angles.p, angles.y - (plan.stops[stop].turn or 0) * left, 0)
        -- And one with `to` goes there while it is filmed
        local s, at = plan.stops[stop], origin
        if s.to then
            local way = math.Clamp((frame - plan.settle - plan.frames - 1) / (s.film or 1), 0, 1)
            at = LerpVector(way, origin, Vector(unpack(s.to)))
        elseif s.from then
            at = LerpVector(math.Clamp(left / (plan.settle + plan.frames), 0, 1), origin, Vector(unpack(s.from)))
        end
        return { origin = at, angles = turned, fov = plan.fov or 90, drawviewer = false }
    end
end)
hook.Add("HUDShouldDraw", "specter_tour", function()
    local s = plan.stops[stop]
    if not (s and s.play) then return false end
end)
hook.Add("CreateMove", "specter_tour", function(cmd)
    local s = plan.stops[stop]
    if not (s and s.play) then return end
    cmd:SetViewAngles(Angle(angles.p, angles.y + (s.turn or 0) * math.max(frame - (s.after or 30), 0), 0))
    -- (a key that is down already when a weapon comes to hand does nothing)
    if frame > (s.after or 30) then
        cmd:SetButtons(bit.bor(cmd:GetButtons(), s.press or 0))
        if bit.band(s.press or 0, IN_FORWARD) ~= 0 then cmd:SetForwardMove(10000) end
    end
end)

-- The sandbox's hints would lie over the pictures
hook.Add("InitPostEntity", "specter_tour_hints", function()
    notification.AddLegacy = function() end
    notification.AddProgress = function() end
end)

-- So that whoever sits before the screen knows that this game is not for them; the pictures are without it
hook.Add("DrawOverlay", "specter_tour_sign", function()
    if stop > 0 and frame >= plan.settle + plan.frames - 1 then return end
    draw.SimpleTextOutlined("TEST", "DermaLarge", 16, 12, Color(255, 90, 60), TEXT_ALIGN_LEFT, TEXT_ALIGN_TOP, 2, color_black)
end)

hook.Add("PostRender", "specter_tour", function()
    if stop == 0 then return end
    local now = SysTime()
    frame = frame + 1
    for number, change in ipairs(plan.stops[stop].changes or {}) do
        if frame == plan.settle + change.at then
            net.Start("specter_change")
            net.WriteUInt(stop, 16)
            net.WriteUInt(number, 16)
            net.SendToServer()
        end
    end
    if frame == plan.settle then
        times, ticks = {}, {}
    elseif frame > plan.settle and frame <= plan.settle + plan.frames then
        times[#times + 1] = (now - last) * 1000
        ticks[#ticks + 1] = engine.TickCount()
    elseif frame == plan.settle + plan.frames + 1 then
        local s = plan.stops[stop]
        local sum = 0
        file.Write(out .. s.name .. ".frames.txt", table.concat(times, " ") .. "\n" .. table.concat(ticks, " "))
        for _, t in ipairs(times) do sum = sum + t end
        table.sort(times)
        local slow, count = 0, math.max(1, math.floor(#times / 100))
        for i = #times - count + 1, #times do slow = slow + times[i] end
        -- (the engine makes dark places brighter and bright ones darker by this much)
        local exposure = render.GetToneMappingScaleLinear().x
        results[#results + 1] = { name = s.name, mean_ms = sum / #times, slowest_1pct_ms = slow / count, exposure = exposure, hdr = render.GetHDREnabled() }
        file.Write(out .. s.name .. ".png", render.Capture({
            format = "png", x = 0, y = 0, w = ScrW(), h = ScrH(), alpha = false,
        }))
        if not s.film then go(stop + 1) end
    elseif frame > plan.settle + plan.frames + 1 then
        -- And as many pictures more, one after the other
        local s = plan.stops[stop]
        local number = frame - plan.settle - plan.frames - 1
        file.Write(string.format("%s%s_%02d.png", out, s.name, number), render.Capture({
            format = "png", x = 0, y = 0, w = ScrW(), h = ScrH(), alpha = false,
        }))
        if number >= s.film then go(stop + 1) end
    end
    last = now
end)

hook.Add("InitPostEntity", "specter_tour", function()
    gui.EnableScreenClicker(true) -- (leaves the mouse to whoever works beside it)
    file.CreateDir("specter/out")
    for _, command in ipairs(plan.console or {}) do LocalPlayer():ConCommand(command) end
    -- (NVIDIA's driver tries other versions of each new shader in the first seconds, and is slow then: `wait` is to be
    -- longer than that where times count)
    timer.Simple(plan.wait or 5, function() go(1) end)
end)
