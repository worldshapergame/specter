-- Specter glass: what a map says to the time of day, and is told by it. Place a point entity of class
-- "specter_daytime" in the map (Hammer: type the class name in by hand; it needs no FGD), give it a name, and:
--
--   inputs   SetTime <hours>      the time of day: 6 is dawn, 12 noon, 18.5 half past six in the evening
--            Advance <hours>      on by so many hours (less than 0: back)
--            SetMinutes <minutes> how fast it goes: so many real minutes for a whole day (0: it stands still)
--            SetSpeed <times>     or so many times as fast as real time: 60 is an hour of the day in a real minute
--            Faster, Slower       twice or half as fast
--            Stop, Go             the time stands still, or goes on
--   outputs  OnDawn, OnDay, OnDusk, OnNight   as the part of the day changes (and once when the map starts)
--   keys     time <hours>      the time the map starts at, instead of the one its own sun is seen at
--
-- A button that makes it dusk: func_button, output OnPressed, target the entity's name, input SetTime, value 18. Who
-- pressed it is told what it did, in the chat.
AddCSLuaFile()

ENT.Type = "point"
ENT.Base = "base_point"
ENT.PrintName = "Time of day"
ENT.Author = "Specter"
ENT.Spawnable = false

function ENT:KeyValue(key, value)
    if key:sub(1, 2) == "On" then
        self:StoreOutput(key, value)
        return true
    end
    if key == "time" and tonumber(value) then
        self.start = tonumber(value)
        return true
    end
end

function ENT:Initialize()
    if self.start and SpecterDaytime and SpecterDaytime.Set then
        SpecterDaytime.started = true
        SpecterDaytime.Set(self.start)
    end
end

-- What the day is now, in words
local function said()
    local D = SpecterDaytime
    local hour = D.Hour()
    local h = math.floor(hour)
    local m = GetConVar("specter_daytime_minutes"):GetFloat()
    local still = GetGlobal2Bool("specter_daytime_still", false) or m <= 0
    local pace = still and "the time stands still" or string.format("a whole day in %s real minutes", string.format("%.4g", m))
    return string.format("Time of day %02d:%02d, %s", h, math.floor((hour - h) * 60), pace)
end

function ENT:AcceptInput(name, activator, caller, data)
    local D = SpecterDaytime
    if not D then return false end
    name = name:lower()
    if name == "settime" then
        local text = tostring(data or "")
        local h, m = text:match("^(%d+):(%d+)$")
        D.Set(h and tonumber(h) + tonumber(m) / 60 or tonumber(text) or 12)
    elseif name == "advance" then
        D.Set(D.Hour() + (tonumber(data) or 1))
    elseif name == "setminutes" and D.SetMinutes then
        D.SetMinutes(data)
    elseif name == "setspeed" and D.SetSpeed then
        D.SetSpeed(data)
    elseif name == "faster" and D.Faster then
        D.Faster(2)
    elseif name == "slower" and D.Faster then
        D.Faster(0.5)
    elseif name == "stop" then
        D.Still(true)
    elseif name == "go" then
        D.Still(false)
    else
        return false
    end
    -- (the convar takes its new value in the next frame)
    if IsValid(activator) and activator:IsPlayer() then
        timer.Simple(0.05, function()
            if IsValid(activator) then activator:ChatPrint(said()) end
        end)
    end
    return true
end

-- The part of the day became `which`: "Dawn", "Day", "Dusk" or "Night"
function ENT:Told(which)
    self:TriggerOutput("On" .. which, self)
end

function ENT:UpdateTransmitState()
    return TRANSMIT_NEVER
end
