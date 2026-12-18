-- Specter together: friends join your game (yours, from the main menu, or any server) without waiting for what they do
-- not need, and play in it without lag. For Garry's Mod; Specter itself is not needed for it, nor does it need this.
--
-- The network: the game sends a friend 30 pictures of the world a second by default, takes 30 of their moves, and shows
-- them the world 100 ms late. Here the server sends one every tick (66 a second) and takes every move, a friend's game
-- shows the world two ticks late (30 ms), and what is big (the map, when a friend has to get it from you, and the game's
-- Lua) goes at 256 KB a second or more instead of a trickle. Sprays are not passed around when one joins.
--
-- Content: a friend gets the Workshop add-ons whose models or materials are in the world now, and no other: when they
-- join, before they come in, and while they play, as soon as something of another add-on is spawned. What the game has
-- itself, and the map, need nothing from here.
--
-- Q menu, Utilities, Specter, Together: on or off, and what was sent.
AddCSLuaFile()

specter_together = specter_together or {}
local T = specter_together

local on = CreateConVar("specter_together", "1", { FCVAR_ARCHIVE, FCVAR_REPLICATED },
    "1: quicker network settings and only the add-ons in use sent to friends; 0: the game's own")

-- The server's ticks a second (66 unless it was started with -tickrate)
local function ticks()
    return math.Round(1 / engine.TickInterval())
end

-- Settings as they were before, to give back when the game ends or this is turned off
local kept = {}
local function set(name, value)
    local cv = GetConVar(name)
    if not cv then return end
    value = tostring(value)
    if kept[name] == nil then kept[name] = cv:GetString() end
    if cv:GetString() ~= value then RunConsoleCommand(name, value) end
end
local function give_back()
    for name, value in pairs(kept) do RunConsoleCommand(name, value) end
    kept = {}
end

-- Workshop add-ons that are mounted here, read again at most every 30 seconds
local mounted, read_at = nil, -math.huge
local function workshop()
    if not mounted or RealTime() > read_at + 30 then
        mounted, read_at = {}, RealTime()
        for _, addon in ipairs(engine.GetAddons()) do
            local wsid = tostring(addon.wsid or "0")
            if addon.mounted and wsid ~= "0" then mounted[#mounted + 1] = { wsid = wsid, title = addon.title } end
        end
    end
    return mounted
end

if SERVER then
    util.AddNetworkString("specter_together_need")
    util.AddNetworkString("specter_together_ask")

    function T.Network()
        if game.SinglePlayer() then return end
        if not on:GetBool() then return give_back() end
        local rate = ticks()
        set("sv_maxrate", 0)
        set("sv_minrate", 262144)
        set("sv_maxupdaterate", rate)
        set("sv_minupdaterate", rate)
        set("sv_maxcmdrate", rate)
        set("sv_mincmdrate", rate)
        set("sv_client_min_interp_ratio", 1)
        set("sv_client_max_interp_ratio", 2)
        set("net_splitpacket_maxrate", 1048576)
        set("sv_allowupload", 0)
    end

    -- Which Workshop add-on a file of the world comes from (false: none, as the game's own)
    local owner = {}
    function T.From(path)
        path = string.lower(path)
        if owner[path] ~= nil then return owner[path] end
        local found = false
        for _, addon in ipairs(workshop()) do
            if file.Exists(path, addon.title) then
                found = addon.wsid
                break
            end
        end
        owner[path] = found
        return found
    end

    -- The add-ons whose content is in the world, in the order they were first needed
    T.needed, T.order = T.needed or {}, T.order or {}
    local function send(list, to)
        net.Start("specter_together_need")
        net.WriteUInt(#list, 16)
        for _, wsid in ipairs(list) do net.WriteString(wsid) end
        if to then net.Send(to) else net.Broadcast() end
    end
    local function need(wsid)
        if not wsid or T.needed[wsid] then return end
        T.needed[wsid] = true
        T.order[#T.order + 1] = wsid
        -- (a friend who joins from now on gets it before coming in; one who is here, now)
        resource.AddWorkshop(wsid)
        if on:GetBool() then send({ wsid }) end
    end

    -- What an entity shows: its model, a material put over it, and a weapon's model in the hands
    local seen = {}
    function T.Look(ent)
        if not IsValid(ent) then return end
        local model, material = ent:GetModel() or "", ent:GetMaterial() or ""
        local key = model .. "|" .. material
        if seen[key] then return end
        seen[key] = true
        if model ~= "" and string.sub(model, 1, 1) ~= "*" then need(T.From(model)) end
        if material ~= "" then need(T.From("materials/" .. material .. ".vmt")) end
        if ent:IsWeapon() and isstring(ent.ViewModel) and ent.ViewModel ~= "" then need(T.From(ent.ViewModel)) end
    end

    hook.Add("OnEntityCreated", "specter_together", function(ent)
        timer.Simple(0, function() T.Look(ent) end)
    end)
    -- (models and materials changed later, as by the material tool)
    timer.Create("specter_together_look", 3, 0, function()
        for _, ent in ents.Iterator() do T.Look(ent) end
    end)

    net.Receive("specter_together_ask", function(_, ply)
        if #T.order > 0 and on:GetBool() then send(T.order, ply) end
    end)

    hook.Add("Initialize", "specter_together", function() T.Network() end)
    hook.Add("ShutDown", "specter_together", give_back)
    cvars.AddChangeCallback("specter_together", function() T.Network() end, "specter_together")
    T.Network()
end

if CLIENT then
    -- A friend's game: shows the world two of the server's ticks late, and sends a move every tick
    function T.Network()
        if game.SinglePlayer() then return end
        if not on:GetBool() then return give_back() end
        local rate = ticks()
        set("rate", 1048576)
        set("cl_updaterate", rate)
        set("cl_cmdrate", rate)
        set("cl_interp", 0)
        set("cl_interp_ratio", 2)
    end

    -- Add-ons the server says are in use: got from the Workshop and mounted, one after another as they come
    T.got, T.asked = T.got or {}, T.asked or {}
    local function have(wsid)
        for _, addon in ipairs(workshop()) do
            if addon.wsid == wsid then return true end
        end
        return false
    end

    -- What was spawned before its add-on was here: shown again with it
    local function show_again(files)
        local listed = {}
        for _, name in ipairs(files or {}) do listed[string.lower(name)] = true end
        for _, ent in ents.Iterator() do
            local model = ent:GetModel()
            if isstring(model) and listed[string.lower(model)] then ent:SetModel(model) end
            local material = ent:GetMaterial()
            if material ~= "" and listed["materials/" .. string.lower(material) .. ".vmt"] then
                ent:SetMaterial(material)
            end
        end
    end

    function T.Get(wsid)
        if T.got[wsid] or T.asked[wsid] then return end
        if have(wsid) then
            T.got[wsid] = true
            return
        end
        T.asked[wsid] = true
        local id = "specter_together_" .. wsid
        notification.AddProgress(id, "Getting an add-on in use here")
        steamworks.FileInfo(wsid, function(info)
            if info and info.title then notification.AddProgress(id, "Getting " .. info.title) end
        end)
        steamworks.DownloadUGC(wsid, function(path)
            notification.Kill(id)
            if not path then
                print("Specter together: Workshop add-on " .. wsid .. " could not be got")
                return
            end
            local ok, files = game.MountGMA(path)
            if not ok then
                print("Specter together: Workshop add-on " .. wsid .. " could not be mounted")
                return
            end
            T.got[wsid] = true
            read_at = -math.huge
            show_again(files)
        end)
    end

    net.Receive("specter_together_need", function()
        for _ = 1, net.ReadUInt(16) do T.Get(net.ReadString()) end
    end)

    hook.Add("InitPostEntity", "specter_together", function()
        T.Network()
        net.Start("specter_together_ask")
        net.SendToServer()
    end)
    hook.Add("ShutDown", "specter_together", give_back)
    cvars.AddChangeCallback("specter_together", function() T.Network() end, "specter_together")

    hook.Add("PopulateToolMenu", "specter_together", function()
        spawnmenu.AddToolMenuOption("Utilities", "Specter", "specter_together", "Together", "", "", function(panel)
            panel:ClearControls()
            panel:CheckBox("Quick network, only add-ons in use", "specter_together")
            panel:Help("For friends in your game: one picture of the world every tick, shown 30 ms late; the map and "
                .. "Lua sent quickly; of your Workshop add-ons, only those whose content is in the world, at once, "
                .. "and the rest as they are spawned.")
            local sent = panel:Help("")
            sent.Think = function(self)
                if (self.next or 0) > RealTime() then return end
                self.next = RealTime() + 1
                local count = 0
                for _ in pairs(T.got) do count = count + 1 end
                self:SetText(string.format("This game: %d ticks a second; %d add-on(s) got while here.", ticks(), count))
            end
        end)
    end)
end
