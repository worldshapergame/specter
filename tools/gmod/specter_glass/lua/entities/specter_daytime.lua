-- Specter glass: what a map says to the time of day, and is told by it. Place a point entity of class
-- "specter_daytime" in the map (Hammer: type the class name in by hand; it needs no FGD), give it a name, and:
--
--   inputs   SetTime <time>       the time of day: 18:30, 18.5, midnight, morning, noon, evening, day or night
--            SetMinutes <minutes> 1 day = so many real minutes (0: the time stands still)
--            (also Advance <hours>, and Stop and Go: the time stands still, or goes on)
--   outputs  OnDawn, OnDay, OnDusk, OnNight   as the part of the day changes (and once when the map starts)
--   keys     time <hours>      the time the map starts at, instead of the one its own sun is seen at
--
-- A button that makes it evening: func_button, output OnPressed, target the entity's name, input SetTime, value
-- evening. Who pressed it is told what it did, in the chat.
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
    if key == "time" and SpecterDaytime and SpecterDaytime.Parse(value) then
        self.start = SpecterDaytime.Parse(value)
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
    return string.format("Time of day %s, %s", D.Clock(D.Hour()), D.Pace())
end

function ENT:AcceptInput(name, activator, caller, data)
    local D = SpecterDaytime
    if not D then return false end
    name = name:lower()
    if name == "settime" then
        local hour = D.Parse(data)
        if not hour then return false end
        D.Visit(tostring(data):lower(), hour)
    elseif name == "setphase" then
        local phase = D.PHASES[tostring(data):lower()]
        if not phase then return false end
        SetGlobal2Int("specter_moon_phase", phase)
        D.Apply(true)
        if IsValid(activator) and activator:IsPlayer() then
            activator:ChatPrint("Moon phase: " .. data)
        end
        return true
    elseif name == "advance" then
        D.Set(D.Hour() + (tonumber(data) or 1))
    elseif name == "setminutes" and D.SetMinutes then
        D.SetMinutes(data)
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
