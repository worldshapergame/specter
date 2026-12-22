-- Slipstream Rail. The only inputs to the air model are ordinary entities,
-- their physics surfaces, transforms and, on the three lines, linked bodies.
local bounds = "SlipstreamBounds"
local blade = "models/props_lab/cleaver.mdl"
local polymer = "models/props_phx/construct/plastic/plastic_panel1x2.mdl"
local strip = "models/hunter/plates/plate025x1.mdl"
local ball = "models/props_phx/misc/soccerball.mdl"

if CLIENT then
    -- Wait for the first network update. Source can create a client prop
    -- before its NW values arrive. No per-frame search of the map.
    local pending = {}
    hook.Add("NetworkEntityCreated", "Specter.Slipstream", function(e)
        if e:GetClass() == "prop_dynamic" or e:GetClass() == "prop_dynamic_override" then
            pending[e] = CurTime() + 1
        end
    end)
    hook.Add("Think", "Specter.Slipstream", function()
        for e, deadline in pairs(pending) do
            if not IsValid(e) or CurTime() > deadline then
                pending[e] = nil
            else
                local d = e:GetNWVector(bounds)
                if d.x <= 0 then continue end
                local lo, hi = e:GetModelBounds()
                if not lo or not hi then continue end
                local b, target = hi-lo, d
                if math.min(b.x, b.y, b.z) <= 0 then continue end
                local matrix = Matrix()
                if e:GetModel() == blade then
                    matrix:Rotate(Angle(0,0,90))
                    target = Vector(d.x,d.z,d.y)
                else
                    matrix:Rotate(Angle(0,90,0))
                    target = Vector(d.y,d.x,d.z)
                end
                matrix:Scale(Vector(target.x/b.x, target.y/b.y, target.z/b.z))
                matrix:Translate((lo+hi)*-0.5)
                e:EnableMatrix("RenderMultiply", matrix)
                e:SetRenderBounds(d*-0.5, d*0.5)
                pending[e] = nil
            end
        end
    end)
    return
end

-- Source units, seconds. Facing south, +X is on the listener's left.
local passes = {
    steel   = {model=blade,   material="metal"},
    plastic = {model=polymer, material="plastic"},
    slow    = {line=true, speed=28/0.0254},
    fast    = {line=true, speed=44/0.0254},
    rope    = {line=true, speed=44/0.0254, uniform=true},
    spin    = {model="models/props_phx/misc/propeller3x_small.mdl", rotor=true},
    right   = {model=strip},
    left    = {model=strip, reverse=true},
    up_right= {model=strip, high=true},
    up_left = {model=strip, high=true, reverse=true},
    ball15  = {model=ball, speed=600},
    ball30  = {model=ball},
    saw     = {model="models/props_junk/sawblade001a.mdl", angle=Angle(90,90,0)},
    crate   = {model="models/props_junk/wood_crate001a.mdl"},
    plate   = {model="models/hunter/plates/plate1x1.mdl", angle=Angle(90,90,0)}
}
local station, bodies = {}, {}
local pass, start, key, paired
local halfRun = 760
local separation = Vector(72,0,0)
local function spawn(model, p, a, size, material)
    local e = ents.Create(size and "prop_dynamic_override" or "prop_physics")
    if not IsValid(e) then return end
    e:SetModel(model)
    local name = #bodies == 0 and key or paired or key.."_"..(#bodies+1)
    e:SetName("slipstream_"..name)
    e:SetPos(p)
    e:SetAngles(a or angle_zero)
    e:Spawn()
    e:Activate()
    if not IsValid(e) then return end
    bodies[#bodies+1] = e
    if size then
        local lo, hi = size*-0.5, size*0.5
        e:PhysicsInitBox(lo, hi)
        e:SetCollisionBounds(lo, hi)
        e:SetSolid(SOLID_VPHYSICS)
        e:SetNWVector(bounds, size)
    end
    -- Leave the crossing to Echo Yard open to players during a pass.
    e:SetCollisionGroup(COLLISION_GROUP_WEAPON)
    local ph = e:GetPhysicsObject()
    if not IsValid(ph) then return end
    if material then ph:SetMaterial(material) end
    if pass.rotor then
        ph:EnableGravity(false)
        ph:EnableDrag(false)
        ph:Wake()
        ph:AddAngleVelocity(Vector(0,0,2900))
        ph:SetVelocity(Vector(-1200,0,0))
    else
        ph:EnableMotion(false)
        e:SetMoveType(MOVETYPE_NONE)
    end
    return e
end

local function launchBlade(spec, p)
    return spawn(spec.model, p, Angle(-90,90,0), Vector(39.37,2.4,0.25), spec.material)
end

local function launch(p)
    if pass.line then
        for i=1,7 do
            local w = pass.uniform and 2.4 or 2.4*(1/12)^((i-1)/6)
            local e = spawn(strip, p, nil, Vector(11,w,w), "rubber")
            if not e then return false end
            if i>1 then e:SetParent(bodies[i-1]) end
        end
        return true
    elseif pass.material then
        if not launchBlade(pass, p) then return false end
        return not paired or launchBlade(passes[paired], p+separation)
    elseif pass.model == strip then
        return spawn(strip, p, Angle(-90,90,0), Vector(28,1,1), "metal")
    end
    return spawn(pass.model, p, pass.angle)
end

function station.clear()
    for i=#bodies,1,-1 do
        if IsValid(bodies[i]) then bodies[i]:Remove() end
        bodies[i] = nil
    end
    pass, paired = nil, nil
end

function station.arm(name)
    if not passes[name] then return false end
    key, pass = name, passes[name]
    start = CurTime()+1.25 -- let the visitor look back at the rail
    return true
end

-- A second material key during the countdown puts two strips abreast in
-- the field of view. Both use the same path, height and translation speed.
function station.pair(name)
    if not pass or not pass.material or paired or name == key or CurTime() >= start then return false end
    if not passes[name] or not passes[name].material then return false end
    paired, start = name, CurTime()+1.25
    return true
end

function station.tick()
    local t = CurTime()-start
    if t<0 then return end
    local distance = t*(pass.speed or 1200)
    if pass.line then
        -- All three start together at 28 m/s. Accelerate the two fast
        -- lines over 0.2 s, so the tip crosses near the listening mark.
        local initial = passes.slow.speed
        local dt = math.max(0, t-490/initial)
        local ramp = math.min(dt,0.2)
        distance = initial*t+(pass.speed-initial)*(ramp*ramp/0.4+dt-ramp)
    end
    local gap = paired and separation.x or 0
    local x = (halfRun-distance-gap)*(pass.reverse and -1 or 1)
    local p = pass.high and Vector(x,-3090,126) or Vector(x,-3220,66)
    if distance >= 2*halfRun-gap or (#bodies == 0 and not launch(p)) or not IsValid(bodies[1]) then
        station.clear()
        return true
    end
    if pass.line then
        -- Place adjacent centres half a segment each side of the joint.
        for i,e in ipairs(bodies) do
            if not IsValid(e) then station.clear() return true end
            local a = Angle(-48+39*math.sin(13*t-i*0.75),0,0)
            local half = a:Forward()*5.5
            if i>1 then p = p+half end
            e:SetAngles(a)
            e:SetPos(p)
            p = p+half
        end
    elseif not pass.rotor then
        bodies[1]:SetPos(p)
        if paired and IsValid(bodies[2]) then bodies[2]:SetPos(p+separation) end
    end
end

return station
