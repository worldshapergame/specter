-- Specter glass: day and night. The sun goes round over any map, and the time of day goes on by itself. Two things are
-- set: the time, and how many real minutes a whole day takes. In the spawn menu (Q, Utilities, Specter, Time of day),
-- from the console:
--   time 18:30          (or 18.5, or midnight, morning, noon, evening)
--   day_minutes 10      (a whole day in 10 real minutes; 0: the time stands still)
-- or by the map itself, through the specter_daytime entity (its inputs SetTime and SetMinutes; its outputs OnDawn,
-- OnDay, OnDusk and OnNight).
--
-- It moves what the engine draws the sun and the sky from: env_sun (the sun's disc and its glare), env_skypaint (the
-- painted sky: its colours by the sun's height, the dusk, the stars) and shadow_control (which way things' shadows
-- fall), and if asked, how bright the map's baked light is. Anything that draws the game sees the sun where it is: none
-- of this is told to a renderer by any other way.
--
-- Where the map has a sun of its own, the day is turned so that the sun passes through where the map has it, at the
-- time it starts at; and the day is taken back to the map's own when it is turned off.
AddCSLuaFile()

SpecterDaytime = SpecterDaytime or {}
local D = SpecterDaytime

local SHARED = { FCVAR_ARCHIVE, FCVAR_REPLICATED, FCVAR_NOTIFY }
local on = CreateConVar("specter_daytime", "1", SHARED, "Day and night go round (Specter glass)", 0, 1)
local minutes = CreateConVar("specter_day_minutes", "24", SHARED, "1 day = so many real minutes (0: the time stands still)", 0, 10080)
local painted = CreateConVar("specter_daytime_sky", "1", SHARED, "Paint the sky by the time of day", 0, 1)
local shining = CreateConVar("specter_daytime_sun", "1", SHARED, "The sun shines (0: it is not drawn, as if behind clouds)", 0, 1)
local baked = CreateConVar("specter_daytime_baked", "0", SHARED, "Dim baked map light at night (static props keep their lighting)", 0, 1)

-- The time of day, in hours from midnight: where it stood at a moment, and whether it stands still
local function hour_at(per)
    local h0 = GetGlobal2Float("specter_daytime_h0", 12)
    if GetGlobal2Bool("specter_daytime_still", false) or per <= 0 then return h0 % 24 end
    local since = GetGlobal2Float("specter_daytime_since", 0)
    return (h0 + (CurTime() - since) * 24 / (per * 60)) % 24
end

function D.Hour()
    return hour_at(minutes:GetFloat())
end

-- Times of day by name, as the buttons have them
D.NAMED = { midnight = 0, sunrise = 6, morning = 8, noon = 12, evening = 17, sunset = 18 }
-- Eighths of a synodic month. Positive elongation trails the sun.
D.PHASES = { new = 0, crescent = 1, waxingcrescent = 1, first = 2, quarter = 2,
    firstquarter = 2, gibbous = 3, waxinggibbous = 3, full = 4,
    waninggibbous = 5, last = 6, lastquarter = 6, waningcrescent = 7 }

function D.Phase()
    local n = GetGlobal2Int("specter_moon_phase", 0)
    return (n > 4 and n - 8 or n) * math.pi / 4
end

function D.MoonAt(hour)
    return D.SunAt(hour - D.Phase() * 12 / math.pi)
end

-- A time of day as people write it: 18:30, 18.5, 6:15pm, or a name above. `nil`: none
function D.Parse(text)
    text = tostring(text or ""):lower():gsub("%s", "")
    -- Day is the first exact alignment of the full direction (including
    -- azimuth), not the earlier crossing of the same elevation. Without
    -- a designed sun use the first full daylight on the painted sky curve.
    local latitude = math.rad(GetGlobal2Float("specter_daytime_latitude", 40))
    local function crossing(degrees)
        return math.deg(math.acos(math.Clamp(math.sin(math.rad(degrees)) / math.cos(latitude), -1, 1))) / 15
    end
    if text == "day" then return GetGlobal2Float("specter_daytime_alignment", 12 - crossing(30)) end
    if text == "night" then return 12 + crossing(-18) end
    if D.NAMED[text] then return D.NAMED[text] end
    local h, m, half = text:match("^(%d+):?(%d*)([ap]?)m?$")
    if not h then return tonumber(text) end
    h, m = tonumber(h), tonumber(m) or 0
    if m >= 60 or h > 24 or (h == 24 and m ~= 0)
        or (half ~= "" and (h == 0 or h > 12)) then return nil end
    if half == "p" and h < 12 then h = h + 12 elseif half == "a" and h == 12 then h = 0 end
    return h + m / 60
end

-- "14:05"
function D.Clock(hour)
    local h = math.floor(hour)
    return string.format("%d:%02d", h, math.floor((hour - h) * 60))
end

-- "1 day = 24 real minutes"
function D.Pace(m)
    m = m or minutes:GetFloat()
    if m <= 0 or GetGlobal2Bool("specter_daytime_still", false) then return "the time stands still" end
    if m == 60 then return "1 day = 1 real hour" end
    return string.format("1 day = %s real minute%s", string.format("%.4g", m), m == 1 and "" or "s")
end

-- ---------------------------------------------------------------------------------------------------------------------
-- The sun's way. In a map, x is east, y north and z up. The day is one at the equinox, `latitude` degrees north, turned
-- about the up by `turn` radians

function D.SunAt(hour)
    local H = math.rad((hour - 12) * 15)
    local phi = math.rad(GetGlobal2Float("specter_daytime_latitude", 40))
    local east, north, up = -math.sin(H), -math.cos(H) * math.sin(phi), math.cos(H) * math.cos(phi)
    local turn = GetGlobal2Float("specter_daytime_turn", 0)
    local c, s = math.cos(turn), math.sin(turn)
    return Vector(east * c - north * s, east * s + north * c, up)
end

-- How high the sun is, in degrees above the horizon
function D.Height(hour)
    return math.deg(math.asin(math.Clamp(D.SunAt(hour or D.Hour()).z, -1, 1)))
end

-- What part of the day it is: night (the sun more than 6 degrees under), dawn and dusk (6 under to 6 over), day
local function part(hour)
    local height = D.Height(hour)
    if height < -6 then return "Night" end
    if height > 6 then return "Day" end
    return (hour % 24) < 12 and "Dawn" or "Dusk"
end
D.Part = part

if SERVER then
    util.AddNetworkString("specter_daytime_baked")

    -- -----------------------------------------------------------------------------------------------------------------
    -- The map's own sun and sky

    -- The map's entities as its file has them: a list of tables of keys and values
    local function entities_of_map()
        local f = file.Open("maps/" .. game.GetMap() .. ".bsp", "rb", "GAME")
        if not f then return {} end
        local found = {}
        if f:Read(4) == "VBSP" then
            f:Seek(8)
            local at, length = f:ReadLong(), f:ReadLong()
            f:Seek(at)
            local text = length > 0 and f:Read(length) or ""
            -- (some games pack it)
            if text:sub(1, 4) ~= "LZMA" then
                for block in text:gmatch("%b{}") do
                    local keys = {}
                    for k, v in block:gmatch('"([^"]*)"%s*"([^"]*)"') do keys[k:lower()] = v end
                    found[#found + 1] = keys
                end
            end
        end
        f:Close()
        return found
    end

    local function vector_of(text)
        local x, y, z = (text or ""):match("([%-%d%.e]+)%s+([%-%d%.e]+)%s+([%-%d%.e]+)")
        return x and Vector(tonumber(x), tonumber(y), tonumber(z)) or nil
    end

    -- Which way the map's sunlight comes from, as its compiler took it (vrad: "pitch" before the angles' own)
    local function map_sun()
        for _, keys in ipairs(entities_of_map()) do
            if keys.classname == "light_environment" then
                local angles = vector_of(keys.angles) or Vector()
                local pitch = tonumber(keys.pitch or "") or 0
                if pitch == 0 then pitch = angles.x end
                local yaw = tonumber(keys.angle or "") or 0
                if yaw == 0 then yaw = angles.y end
                local p, y = math.rad(pitch), math.rad(yaw)
                local goes = Vector(math.cos(p) * math.cos(y), math.cos(p) * math.sin(y), math.sin(p))
                return -goes
            end
        end
    end

    -- The day that passes through the map's own sun: how far north, how far turned, and at what hour it is there
    local function fit(sun)
        if not sun or sun.z <= 0.02 then return 40, 0, 12 end
        local height = math.asin(math.Clamp(sun.z, -1, 1))
        -- (a sun higher than the day's noon has one that is as high, further south)
        local latitude = math.min(40, 90 - math.deg(height))
        local H = math.acos(math.Clamp(math.sin(height) / math.cos(math.rad(latitude)), -1, 1))
        local hour = 12 + math.deg(H) / 15
        SetGlobal2Float("specter_daytime_latitude", latitude)
        SetGlobal2Float("specter_daytime_turn", 0)
        local plain = D.SunAt(hour)
        local turn = math.atan2(sun.y, sun.x) - math.atan2(plain.y, plain.x)
        return latitude, turn, hour
    end

    -- What the engine had before this took it over, to give back
    local before = {}

    local SKY_KEYS = { "TopColor", "BottomColor", "FadeBias", "HDRScale", "DuskColor", "DuskIntensity", "DuskScale",
        "SunNormal", "SunColor", "SunSize", "DrawStars", "StarFade", "StarScale", "StarSpeed", "StarTexture" }

    local function sky_paint()
        local paint = ents.FindByClass("env_skypaint")[1]
        if IsValid(paint) then
            if not before.sky then
                before.sky = {}
                for _, key in ipairs(SKY_KEYS) do
                    local get = paint["Get" .. key]
                    if get then before.sky[key] = get(paint) end
                end
            end
            return paint
        end
        paint = ents.Create("env_skypaint")
        if not IsValid(paint) then return end
        paint:Spawn()
        paint:Activate()
        before.made_paint = paint
        return paint
    end

    -- -----------------------------------------------------------------------------------------------------------------
    -- The sky by the sun's height (degrees): from deep night through dusk to full day. Clear air scatters the blue of
    -- sunlight most, and low sunlight loses its blue on its long way through the air

    local SKIES = {
        { height = -18, top = Vector(0.002, 0.003, 0.008), bottom = Vector(0.004, 0.006, 0.014), dusk = Vector(0, 0, 0), dusk_by = 0, sun = Vector(0, 0, 0), stars = 1 },
        { height = -6, top = Vector(0.015, 0.025, 0.07), bottom = Vector(0.10, 0.07, 0.10), dusk = Vector(0.5, 0.15, 0.08), dusk_by = 0.8, sun = Vector(0, 0, 0), stars = 0.4 },
        { height = 0, top = Vector(0.09, 0.16, 0.36), bottom = Vector(1.0, 0.48, 0.20), dusk = Vector(1.0, 0.25, 0.0), dusk_by = 2.0, sun = Vector(1.0, 0.40, 0.08), stars = 0 },
        { height = 8, top = Vector(0.15, 0.33, 0.75), bottom = Vector(0.90, 0.80, 0.65), dusk = Vector(1.0, 0.30, 0.0), dusk_by = 0.7, sun = Vector(0.8, 0.50, 0.15), stars = 0 },
        { height = 30, top = Vector(0.20, 0.50, 1.00), bottom = Vector(0.80, 1.00, 1.00), dusk = Vector(1.0, 0.20, 0.0), dusk_by = 0, sun = Vector(0.5, 0.35, 0.15), stars = 0 },
    }

    -- How much brighter the painted sun is than its colour in the table, and how wide its glow
    local SUN_BRIGHT, SUN_SIZE = 30, 0.3

    local function sky_at(height)
        if height <= SKIES[1].height then return SKIES[1] end
        for i = 2, #SKIES do
            local a, b = SKIES[i - 1], SKIES[i]
            if height <= b.height then
                local t = (height - a.height) / (b.height - a.height)
                local mix = {}
                for key, value in pairs(a) do
                    mix[key] = isvector(value) and LerpVector(t, value, b[key]) or Lerp(t, value, b[key])
                end
                return mix
            end
        end
        return SKIES[#SKIES]
    end

    -- -----------------------------------------------------------------------------------------------------------------
    -- Setting it

    local shown = {}

    function D.Set(hour)
        SetGlobal2Float("specter_daytime_h0", (tonumber(hour) or 12) % 24)
        SetGlobal2Float("specter_daytime_since", CurTime())
        D.Apply(true)
    end

    -- A precision stop must stay aligned long enough to visit the exhibit.
    -- Remember only pauses made by a cue. Manual pause and day length win.
    local heldByCue = false
    function D.Visit(text, hour)
        local cue = text == "day" or text == "night"
        if heldByCue or not GetGlobal2Bool("specter_daytime_still", false) then
            SetGlobal2Bool("specter_daytime_still", cue)
            heldByCue = cue
        end
        D.Set(hour)
    end

    function D.Still(still)
        heldByCue = false
        D.Set(D.Hour())
        SetGlobal2Bool("specter_daytime_still", still and true or false)
        if not still and minutes:GetFloat() <= 0 then D.SetMinutes(24) end
    end

    -- How fast the day goes: 1 day = so many real minutes (0: it stands still). It goes on from where it is
    function D.SetMinutes(m)
        m = math.Clamp(tonumber(m) or 24, 0, 10080)
        RunConsoleCommand("specter_day_minutes", string.format("%.4g", m))
        if m > 0 and GetGlobal2Bool("specter_daytime_still", false) then D.Still(false) end
    end

    -- The entities of the map that want to know when the part of the day changes
    local function tell(which)
        for _, relay in ipairs(ents.FindByClass("specter_daytime")) do
            if relay.Told then relay:Told(which) end
        end
    end

    local function put(paint, key, value)
        local set = paint["Set" .. key]
        if set then set(paint, value) end
    end

    -- The map's own sky again
    local function sky_back()
        if before.sky_name then RunConsoleCommand("sv_skyname", before.sky_name) end
        if IsValid(before.made_paint) then before.made_paint:Remove() end
        local paint = ents.FindByClass("env_skypaint")[1]
        if IsValid(paint) and before.sky then
            for key, value in pairs(before.sky) do put(paint, key, value) end
        end
        before.sky, before.made_paint, before.sky_name = nil, nil, nil
    end

    -- All of the map's own day again
    local function give_back()
        for _, sun in ipairs(ents.FindByClass("env_sun")) do
            if before.sun_dir then sun:SetKeyValue("sun_dir", tostring(before.sun_dir)) end
            sun:Fire("TurnOn")
        end
        for _, control in ipairs(ents.FindByClass("shadow_control")) do
            if before.shadows then control:Fire("SetAngles", before.shadows) end
        end
        sky_back()
        if shown.style and shown.style ~= "m" then
            engine.LightStyle(0, "m")
            net.Start("specter_daytime_baked")
            net.Broadcast()
        end
        shown = {}
    end

    function D.Apply(now)
        if not on:GetBool() then
            if shown.on then give_back() end
            return
        end
        shown.on = true
        local hour = D.Hour()
        local way = D.SunAt(hour)
        local height = math.deg(math.asin(math.Clamp(way.z, -1, 1)))

        -- The sun: its disc and glare, where it is; none under the ground, or while it is turned off
        local up = way.z > -0.02 and shining:GetBool()
        for _, sun in ipairs(ents.FindByClass("env_sun")) do
            sun:SetKeyValue("sun_dir", tostring(way))
            if up ~= shown.sun_up or now then sun:Fire(up and "TurnOn" or "TurnOff") end
        end
        shown.sun_up = up

        -- Things' shadows fall away from it, and straight down while it is low or gone: turned on with it in every
        -- tick, by however little it went on (in steps, every shadow would jump at once, and whatever follows the sun
        -- by them with it)
        local falls = way.z > 0.17 and -way or Vector(0, 0, -1)
        if not shown.falls or shown.falls ~= falls or now then
            local angles = falls:Angle()
            for _, control in ipairs(ents.FindByClass("shadow_control")) do
                control:Fire("SetAngles", string.format("%.2f %.2f %.2f", angles.p, angles.y, angles.r))
            end
            shown.falls = falls
        end

        -- The sky
        if painted:GetBool() then
            local name = GetConVar("sv_skyname"):GetString()
            if name ~= "painted" then
                before.sky_name = before.sky_name or name
                RunConsoleCommand("sv_skyname", "painted")
            end
            local paint = sky_paint()
            if IsValid(paint) then
                local sky = sky_at(height)
                put(paint, "TopColor", sky.top)
                put(paint, "BottomColor", sky.bottom)
                put(paint, "FadeBias", 1)
                put(paint, "HDRScale", 0.66)
                put(paint, "DuskColor", sky.dusk)
                put(paint, "DuskIntensity", sky.dusk_by)
                put(paint, "DuskScale", 1)
                put(paint, "SunNormal", way)
                -- (a small disc far brighter than the sky round it, as the sun is: so it is seen to be the sun, by
                -- Specter too, which follows the sun it finds in a sky)
                put(paint, "SunColor", sky.sun * SUN_BRIGHT)
                put(paint, "SunSize", up and SUN_SIZE or 0)
                put(paint, "DrawStars", sky.stars > 0)
                put(paint, "StarTexture", "skybox/starfield")
                put(paint, "StarFade", 1.5)
                put(paint, "StarScale", 0.5)
                put(paint, "StarSpeed", 0.01)
            end
        elseif before.sky_name or before.sky or before.made_paint then
            sky_back()
        end

        -- The map's baked light: as much as a clear sky gives by the sun's height, from a twentieth at night
        local style = "m"
        if baked:GetBool() then
            local day = math.Clamp((height + 6) / 18, 0.05, 1)
            style = string.char(string.byte("a") + math.Round(day * 12))
        end
        if style ~= (shown.style or "m") then
            engine.LightStyle(0, style)
            net.Start("specter_daytime_baked")
            net.Broadcast()
        end
        shown.style = style

        local now_part = part(hour)
        if now_part ~= shown.part then
            shown.part = now_part
            tell(now_part)
        end
    end

    hook.Add("InitPostEntity", "specter_daytime", function()
        local sun = map_sun()
        local env_sun = ents.FindByClass("env_sun")[1]
        if IsValid(env_sun) then
            local dir = env_sun:GetInternalVariable("m_vDirection")
            if isvector(dir) and dir:LengthSqr() > 0 then before.sun_dir = dir end
        end
        local control = ents.FindByClass("shadow_control")[1]
        if IsValid(control) then
            local dir = control:GetInternalVariable("m_shadowDirection")
            if isvector(dir) and dir:LengthSqr() > 0 then
                local angles = dir:Angle()
                before.shadows = string.format("%.2f %.2f %.2f", angles.p, angles.y, angles.r)
            end
        end
        local latitude, turn, hour = fit(sun)
        SetGlobal2Float("specter_daytime_latitude", latitude)
        SetGlobal2Float("specter_daytime_turn", turn)
        if sun and sun.z > 0.02 then SetGlobal2Float("specter_daytime_alignment", hour) end
        -- (a map that says what time it starts at has said so by now, through its specter_daytime)
        if not D.started then D.Set(hour) end
        -- (in every tick, so the sun and the sky go on as smoothly as the game goes)
        hook.Add("Tick", "specter_daytime", function() D.Apply(false) end)
    end)

    cvars.AddChangeCallback("specter_day_minutes", function(_, old, new)
        heldByCue = false
        -- (the time goes on from where it was)
        local was = hour_at(tonumber(old) or 0)
        SetGlobal2Float("specter_daytime_h0", was)
        SetGlobal2Float("specter_daytime_since", CurTime())
        -- (a day that goes again goes on from where it stood)
        if (tonumber(new) or 0) > 0 and GetGlobal2Bool("specter_daytime_still", false) then
            SetGlobal2Bool("specter_daytime_still", false)
        end
    end, "specter_daytime")

    local function allowed(ply)
        return not IsValid(ply) or ply:IsAdmin() or game.SinglePlayer()
    end

    local function setTime(ply, command, args)
        if not allowed(ply) then return end
        -- RunConsoleCommand quotes its arguments. The parsed words also work
        -- for console input such as time 6:15 pm.
        local text = table.concat(args, ""):lower()
        local phase
        for first = 2, #args do
            local suffix = table.concat(args, "", first):lower():gsub("[-_]", "")
            if D.PHASES[suffix] then
                phase = D.PHASES[suffix]
                text = table.concat(args, "", 1, first-1):lower()
                break
            end
        end
        if text == "pause" or text == "resume" then
            D.Still(text == "pause")
            return
        end
        local hour = D.Parse(text)
        if not hour or not (hour >= 0 and hour <= 24) then
            if IsValid(ply) then ply:PrintMessage(HUD_PRINTCONSOLE, command .. " day, night full, sunrise, morning, noon, evening, sunset, midnight full, 18:30, pause or resume\n") end
            return
        end
        if phase then SetGlobal2Int("specter_moon_phase", phase) end
        D.Visit(text, hour)
    end
    for _, name in ipairs({"specter_time", "time"}) do
        concommand.Add(name, setTime, function(command)
            local choices = {}
            for _, word in ipairs({"day","night","sunrise","morning","noon","evening","sunset","midnight full","night new","pause","resume"}) do
                choices[#choices + 1] = command .. " " .. word
            end
            return choices
        end, "Set the time of day or pause and resume the clock")
    end
    concommand.Add("day_minutes", function(ply, _, args)
        if not allowed(ply) then return end
        local value = tonumber(args[1])
        if value and value >= 0 and value <= 10080 then D.SetMinutes(value) end
    end, nil, "Real minutes per day, 0 to pause")
end

if CLIENT then
    -- Publish the actual direction rather than asking the renderer to
    -- infer time from an animated or paused painted sky. No disk traffic
    -- per frame. Expiry protects the next map if the game stops abruptly.
    local skyFile = "specter_sky.txt"
    local lastSky, refreshed
    local function clearSky()
        lastSky = nil
        if file.Exists(skyFile,"DATA") then file.Delete(skyFile) end
    end
    hook.Add("ShutDown", "specter_sky", clearSky)
    timer.Create("specter_sky", 0.2, 0, function()
        if not (on:GetBool() and painted:GetBool() and shining:GetBool()) then
            clearSky()
            return
        end
        local hour = D.Hour()
        local s, m = D.SunAt(hour), D.MoonAt(hour)
        local sky = string.format("%s %.7f %.7f %.7f %.7f %.7f %.7f %.7f",
            game.GetMap(), s.x,s.y,s.z,m.x,m.y,m.z,D.Phase())
        if sky == lastSky and RealTime() - refreshed < 1 then return end
        file.Write(skyFile, sky)
        lastSky, refreshed = sky, RealTime()
    end)

    net.Receive("specter_daytime_baked", function()
        -- One rebuild for a burst of time changes. Updating every static
        -- prop synchronously was the costly part on large maps.
        timer.Create("specter_refresh_baked", 0.25, 1, function()
            render.RedownloadAllLightmaps(false, false)
        end)
    end)

    hook.Add("PopulateToolMenu", "specter_daytime", function()
        spawnmenu.AddToolMenuOption("Utilities", "Specter", "specter_daytime", "Time of day", "", "", function(panel)
            panel:ClearControls()
            panel:CheckBox("Day and night go round", "specter_daytime")

            local now = panel:Help("")
            local slider = panel:NumSlider("Time of day (hours)", nil, 0, 24, 2)
            slider:SetValue(D.Hour())
            local setting = false
            slider.OnValueChanged = function(_, value)
                if setting then return end
                -- (sent once it has rested a moment)
                timer.Create("specter_daytime_slider", 0.15, 1, function()
                    RunConsoleCommand("specter_time", string.format("%.3f", value))
                end)
            end
            -- (the slider and the line above it follow the time while it is not being moved)
            now.Think = function()
                local hour = D.Hour()
                now:SetText(string.format("Now %s (%s, the sun %d degrees high), %s", D.Clock(hour), part(hour):lower(), math.Round(D.Height(hour)), D.Pace()))
                if slider:IsEditing() or timer.Exists("specter_daytime_slider") then return end
                if math.abs(slider:GetValue() - hour) > 0.01 then
                    setting = true
                    slider:SetValue(hour)
                    setting = false
                end
            end

            -- A row of buttons, each as wide as the others
            local function buttons(list)
                local row = vgui.Create("DPanel", panel)
                row:SetTall(24)
                row:SetPaintBackground(false)
                for i, it in ipairs(list) do
                    local button = vgui.Create("DButton", row)
                    button:SetText(it[1])
                    button.DoClick = it[2]
                    button.PerformLayout = function(self)
                        local w = row:GetWide() / #list
                        self:SetPos((i - 1) * w, 0)
                        self:SetSize(w - 2, 24)
                    end
                end
                panel:AddItem(row)
            end
            local function at(name)
                return { string.format("%s (%s)", name:sub(1, 1):upper() .. name:sub(2), D.Clock(D.NAMED[name])),
                    function() RunConsoleCommand("specter_time", name) end }
            end
            buttons({ at("midnight"), at("morning"), at("noon"), at("evening") })
            buttons({ at("sunrise"), at("sunset") })

            panel:NumSlider("1 day = real minutes (0: stands still)", "specter_day_minutes", 0, 1440, 1)
            buttons({
                { "1 day = 1 minute", function() RunConsoleCommand("specter_day_minutes", "1") end },
                { "1 day = 1 hour", function() RunConsoleCommand("specter_day_minutes", "60") end },
            })
            panel:CheckBox("The sun shines", "specter_daytime_sun")
            panel:CheckBox("Paint the sky by the time of day", "specter_daytime_sky")
            panel:CheckBox("Dim baked map light at night (static props keep their lighting)", "specter_daytime_baked")
            panel:Help("Use time day to align the sun, time night full for darkness with a full moon, time resume to continue, time sunrise, time sunset, time midnight full, time evening new, time 18:30, time pause, time resume or day_minutes 10. Phases: new, crescent, first, gibbous, full, waninggibbous, last, waningcrescent. Maps: a button's output to a specter_daytime entity, input SetTime 18:30 or SetMinutes 10.")
        end)
    end)
end
