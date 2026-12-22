-- Only the map operates these props. Sounds are ordinary, dry, positional
-- game events. Neither the gallery nor its controls call the Specter mixer.
if SERVER then AddCSLuaFile() end
if game.GetMap() ~= "specter_showcase" then return end
if SERVER then AddCSLuaFile("specter/flight.lua") end
local flight = include("specter/flight.lua")

local finishes = {
    lining = {"carpet", Vector(144,192,3)},
    metal = {"metal", Vector(96,96,0.125)},
    wood = {"wood", Vector(96,96,0.125)},
    disc = {"metal"}
}
local function finish(e, tag)
    local f = finishes[tag]
    if not f then return end
    local size = f[2]
    if SERVER and size then e:SetMaterial("specter_showcase/sheet_"..tag) end
    -- A networked prop_dynamic does not always have a client physics object.
    if size then
        -- Fit the single UV island of the 47.45 x 47.45 x 3 Hunter plate
        -- to each exposed surface. The two test sheets are 1/8 inch thick.
        local lo, hi = size * -0.5, size * 0.5
        if CLIENT then
            local matrix = Matrix()
            matrix:Scale(Vector(size.x/47.45,size.y/47.45,size.z/3))
            e:EnableMatrix("RenderMultiply", matrix)
            e:SetRenderBounds(lo, hi)
        end
        e:PhysicsInitBox(lo, hi)
        e:SetCollisionBounds(lo, hi)
        e:SetSolid(SOLID_VPHYSICS)
        e:SetMoveType(MOVETYPE_NONE)
    elseif CLIENT and not IsValid(e:GetPhysicsObject()) then
        e:PhysicsInitBox(e:OBBMins(), e:OBBMaxs())
        e:SetSolid(SOLID_VPHYSICS)
    end
    local body = e:GetPhysicsObject()
    if IsValid(body) then
        body:EnableMotion(false)
        body:SetMaterial(f[1])
    end
end

local doorCenter = Vector(96,-1944,54)
local strike = "SpecterGalleryStrike"
local id = "Specter.SoundGallery"
local radio = "specter_showcase/radio.wav"
local pulse = "SpecterYardPulse"
local knock = "physics/wood/wood_plank_impact_hard3.wav"
local clips = {
    bowl = knock, shell = knock,
    knock = "physics/wood/wood_box_impact_hard6.wav",
    bell = "buttons/bell1.wav",
    clap = "physics/metal/metal_solid_impact_hard1.wav"
}
for _, clip in pairs(clips) do util.PrecacheSound(clip) end
util.PrecacheSound(radio)
if SERVER then
    util.AddNetworkString(strike)
    util.AddNetworkString(pulse)
    local inserts = "models/specter_showcase/signs/"
    local whisper = include("specter/whisper.lua")
    local active, selected, paired, piston
    local switches, rail, phase = {}, nil, 0
    local door, disc, closed, slide, opening, lastHit
    local function power(s, enabled)
        s.playing = enabled
        SetGlobalBool(id.."."..s.tag, enabled)
        for _, control in ipairs(s.controls) do
            if IsValid(control.state) and IsValid(control.button) then
                control.state:SetModel(s.insert..(enabled and "_on.mdl" or "_off.mdl"))
                control.button:SetPos(enabled and control.rest - control.travel or control.rest)
            end
        end
        -- Only one repeat clock in the yard. The two remote buttons
        -- operate the very same sources and indicators as the local pair.
        if s.clip then
            active = enabled and s or nil
            s.nextStrike = 0
        end
    end
    local function releaseRail()
        if selected then power(selected, false) end
        if paired then power(paired, false) end
        selected, paired = nil, nil
    end
    local function prepare()
        flight.clear()
        selected, paired = nil, nil
        switches, rail, phase, active = {}, nil, 0, nil
        local parts = {}
        SetGlobalBool(id, IsValid(ents.FindByName("gallery_door")[1]))
        for _,e in ipairs(ents.FindByName("gallery_*")) do
            local tag = string.sub(e:GetName(), 9)
            parts[tag] = e
            e:SetNWString(id, tag)
            finish(e, tag)
            if tag == "door" then
                door = e
                closed = e:GetPos() + doorCenter - e:WorldSpaceCenter()
                door:SetPos(closed)
                slide, opening = 0, false
            elseif tag == "disc" then
                disc, lastHit = e, -1
            end
        end
        local function connect(s, key)
            local button, plate, state = parts["button_"..key], parts["plate_"..key], parts["state_"..key]
            if not (IsValid(button) and IsValid(plate) and IsValid(state)) then return end
            table.insert(s.controls, {state=state, button=button, rest=button:GetPos(),
                                     travel=button:GetAngles():Up()*1.5})
            switches[button], switches[plate] = s, s
        end
        piston = nil
        if whisper.setup(parts) then
            piston = {tag="ram", controls={}, insert=inserts.."ram"}
            util.PrecacheModel(piston.insert.."_on.mdl")
            connect(piston, "ram")
            power(piston, true)
        end
        for tag, speaker in pairs(parts) do
            local keyAir = tag:match("^button_air_(.+)$")
            if keyAir then
                local name = "air_"..keyAir
                local s = {tag=name, controls={}, air=keyAir, insert=inserts..name}
                util.PrecacheModel(s.insert.."_on.mdl")
                connect(s, name)
                power(s, false)
            end
            local key = tag:match("^speaker_(.+)$") or tag:match("^pulse_(.+)$")
            if key then
                local s = {tag=tag, speaker=speaker, controls={}, clip=clips[key],
                           insert=inserts..(clips[key] and key or "music")}
                util.PrecacheModel(s.insert.."_on.mdl")
                connect(s, key)
                connect(s, "compare_"..key)
                if key == "rail" then rail = s end
                power(s, false)
            end
        end
    end
    hook.Add("InitPostEntity", id, prepare)
    hook.Add("PostCleanupMap", id, function() timer.Simple(0, prepare) end)

    local function tap()
        if not IsValid(disc) or CurTime() - lastHit < 0.1 then return end
        lastHit = CurTime()
        net.Start(strike)
        net.WriteEntity(disc)
        net.SendPAS(disc:GetPos())
    end
    hook.Add("EntityTakeDamage", id, function(e)
        if e == disc then tap() return true end
    end)
    hook.Add("PostEntityFireBullets", id, function(_, shot)
        if IsValid(disc) and shot.Trace and shot.Trace.Entity == disc then tap() end
    end)
    hook.Add("KeyPress", id, function(p, key)
        if key ~= IN_USE or not p:Alive() then return end
        local eye, hit = p:EyePos(), p:GetEyeTrace()
        local s = switches[hit.Entity]
        if s then
            if eye:DistToSqr(hit.HitPos) >= 96^2 then return end
            if s == piston then
                power(s, not s.playing)
            elseif s.air then
                if flight.pair(s.air) then
                    paired = s
                    power(s, true)
                    return
                end
                local cancel = selected == s or paired == s
                if selected then
                    flight.clear()
                    releaseRail()
                end
                if not cancel and flight.arm(s.air) then
                    selected = s
                    power(s, true)
                end
            elseif IsValid(s.speaker) then
                if s.clip and active and active ~= s then power(active, false) end
                power(s, not s.playing)
            end
        elseif hit.Entity == disc and IsValid(disc) and eye:DistToSqr(disc:GetPos()) < 96^2 then
            tap()
        elseif IsValid(door) and eye:DistToSqr(doorCenter) < 112^2 then
            opening = not opening
        end
    end)
    hook.Add("Think", id, function()
        if piston then whisper.tick(piston.playing) end
        if selected and flight.tick() then releaseRail() end
        if active and CurTime() >= active.nextStrike then
            if IsValid(active.speaker) then
                active.nextStrike = CurTime() + 3
                -- One dry hit in open air at the mouth, never a delayed copy.
                local mouth = active.speaker:GetPos() +
                    (active.clip == clips.bell and Vector(0,0,-6) or Vector(0,18,0))
                net.Start(pulse)
                net.WriteString(active.clip)
                net.WriteVector(mouth)
                net.SendPAS(mouth)
            else
                power(active, false)
            end
        end
        if rail and rail.playing and IsValid(rail.speaker) then
            phase = phase + FrameTime()*math.pi/1.94
            rail.speaker:SetPos(Vector(746*math.sin(phase), -2800, 100))
        end
        if not IsValid(door) or slide == (opening and 62 or 0) then return end
        if not opening then
            for _,e in ipairs(ents.FindInBox(doorCenter-Vector(26,10,54), doorCenter+Vector(26,10,54))) do
                if e:IsPlayer() or e:IsNPC() then opening = true break end
            end
        end
        slide = math.Approach(slide, opening and 62 or 0, FrameTime()*112)
        door:SetPos(closed + Vector(slide,0,0))
    end)
    return
end

net.Receive(pulse, function()
    local clip = net.ReadString()
    sound.Play(clip, net.ReadVector(), 89, 100, 1)
end)

-- Reapply the physical surface when a panel comes back into visibility.
local tagged, speakers = {}, {}
hook.Add("Think", id..".Materials", function()
    if not GetGlobalBool(id) or (tagged.nextScan or 0) > CurTime() then return end
    tagged.nextScan = CurTime()+0.35
    for _,e in ipairs(ents.FindByClass("prop_dynamic*")) do
        if not e:IsDormant() then
            local tag = e:GetNWString(id)
            if tag:StartWith("speaker_") and not speakers[e] then
                speakers[e] = {key=id.."."..tag, playing=false}
            end
            if finishes[tag] and (not tagged[e] or tagged[e] ~= e:GetPhysicsObject()) then
                finish(e, tag)
                tagged[e] = e:GetPhysicsObject()
            end
        else
            tagged[e] = nil
        end
    end
end)
-- The WAV has a sample loop. One start and one matching channel stop per
-- switch cycle, even if a listener walks away or the prop leaves their PVS.
-- Use the networked horn itself, so its real pose drives the moving source.
local function play(e, enabled)
    e:EmitSound(radio, 86, 100, 1, CHAN_ITEM, enabled and SND_NOFLAGS or SND_STOP)
end
-- Source precaching alone doesn't start asynchronous positional decoders.
-- Prime the clip once on an idle horn, below a single volume step, and stop
-- in the same frame. The first real press then uses the decoded loop too.
local primed = false
hook.Add("Think", id..".Music", function()
    for e, s in pairs(speakers) do
        local enabled = GetGlobalBool(s.key, false)
        if not primed and not enabled and IsValid(e) and not e:IsDormant()
                and IsValid(LocalPlayer()) and LocalPlayer():Alive() and not gui.IsGameUIVisible() then
            primed = true
            e:EmitSound(radio, 1, 100, 0.0001, CHAN_ITEM)
            play(e, false)
        end
        if IsValid(e) and s.playing ~= enabled then
            play(e, enabled)
            s.playing = enabled
        end
    end
end)
hook.Add("EntityRemoved", id, function(e)
    if speakers[e] and speakers[e].playing then play(e, false) end
    tagged[e], speakers[e] = nil, nil
end)
hook.Add("ShutDown", id, function()
    for e, s in pairs(speakers) do
        if s.playing and IsValid(e) then play(e, false) end
    end
end)

local click = "physics/metal/metal_solid_impact_hard1.wav"
net.Receive(strike, function()
    local disc = net.ReadEntity()
    if not IsValid(disc) then return end
    -- The game handles the hit. Excite the rear face so the traced path crosses the steel.
    local here = disc:WorldSpaceCenter()
    sound.Play(click, here - Vector(0,1.5,0), 84, 100, 0.72)
end)
