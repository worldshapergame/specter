-- Automatic ceramic clapper in the Whispering Gallery. Only Source's real
-- VPhysics contact can make a knock. No sound events are issued here.
local mechanism = {}
local board, ram, home, axis
local cycle, nextStroke, deadline, hit
local origin = Vector(-4156,-4412,0)
local major, minor = 1664

local function park()
    cycle, hit = nil, false
    if not IsValid(ram) then return end
    local body = ram:GetPhysicsObject()
    if not IsValid(body) then return end
    body:SetVelocityInstantaneous(vector_origin)
    body:SetAngleVelocityInstantaneous(vector_origin)
    body:SetPos(home)
    body:SetAngles(axis)
    body:EnableMotion(false)
end

function mechanism.setup(parts)
    ram, board = parts.whisper_ram, parts.whisper_face
    if not IsValid(ram) or not IsValid(board) then return false end
    local body, fixed = ram:GetPhysicsObject(), board:GetPhysicsObject()
    if not IsValid(body) or not IsValid(fixed) then return false end
    home, axis = ram:GetPos(), ram:GetAngles()
    minor = math.sqrt(major^2 - (board:GetPos().y-origin.y)^2)
    fixed:EnableMotion(false)
    body:SetMass(24) -- sliding carriage and its ceramic head
    body:EnableGravity(false)
    body:EnableDrag(false)
    -- Ignore players walking beside the guides. The two props still collide.
    ram:SetCollisionGroup(COLLISION_GROUP_WEAPON)
    ram:AddCallback("PhysicsCollide", function(_, data)
        if data.HitEntity == board then hit = true end
    end)
    park()
    nextStroke = nil
    return true
end

local function occupied()
    for _,p in ipairs(player.GetHumans()) do
        local d = p:GetPos()-origin
        if d.z >= -10 and d.z < 384 and (d.x/minor)^2+(d.y/major)^2 < 1 then
            return true
        end
    end
    return false
end

function mechanism.tick(enabled)
    if not IsValid(ram) or not IsValid(board) then return end
    local body = ram:GetPhysicsObject()
    if not IsValid(body) then return end
    local now = CurTime()
    if cycle == "release" then
        -- Source clears the frozen prop's velocity when it wakes. Give
        -- the solver a tick to release it before driving the stroke.
        body:SetVelocity(Vector(-360,0,0))
        cycle, deadline = "out", now+0.28
    elseif cycle == "out" then
        -- Retract on the first tick *after* contact, never during the
        -- collision callback. A jammed piston times out without a knock.
        if hit or now >= deadline then
            body:SetAngleVelocityInstantaneous(vector_origin)
            body:SetVelocityInstantaneous(Vector(100,0,0))
            cycle, deadline = "back", now+0.65
        end
    elseif cycle == "back" then
        if body:GetPos().x >= home.x or now >= deadline then park() end
    end
    if not enabled then
        if cycle then park() end
        nextStroke = nil
    elseif not cycle and (not nextStroke or now >= nextStroke) then
        if not occupied() then
            nextStroke = now+0.35
            return
        end
        body:EnableMotion(true)
        body:Wake()
        hit, cycle, nextStroke = false, "release", now+6
    end
end

-- Keep the museum mechanism in its guides across repeated impacts.
local function protect(e)
    if IsValid(e) and (e==ram or e==board) then return true end
end
hook.Add("EntityTakeDamage", "Specter.Whisper", protect)
hook.Add("PhysgunPickup", "Specter.Whisper", function(_,e)
    if protect(e) then return false end
end)
hook.Add("GravGunPickupAllowed", "Specter.Whisper", function(_,e)
    if protect(e) then return false end
end)
return mechanism
