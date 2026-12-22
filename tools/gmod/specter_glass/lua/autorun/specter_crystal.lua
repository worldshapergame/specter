-- The same optical declaration is used by the glass entity and painted models.
if SERVER then AddCSLuaFile() end
SpecterCrystal = {}
local C = SpecterCrystal
local material, tag = "specter/crystal", "Specter.Crystal"
list.Add("OverrideMaterials", material)

local function value(x, default, lo, hi)
    x = tonumber(x)
    if not x or x ~= x or math.abs(x) == math.huge then x = default end
    return math.Clamp(x, lo, hi)
end

function C.Properties(o)
    o = o or {}
    local t = o.tint or Vector(0.96, 0.99, 0.97)
    local n = tonumber(o.ior) or 15168
    if n >= 1 and n <= 3 then n = n * 10000 end
    return {
        ior = math.Round(value(n,15168,10000,30000)),
        dispersion = value(o.dispersion,1,0,4),
        saturation = value(o.saturation,1,0,1),
        tint = Vector(value(t[1],0.96,0,1),value(t[2],0.99,0,1),value(t[3],0.97,0,1)),
        depth = value(o.depth,400,1,2000),
        roughness = value(o.roughness,0.02,0,1)
    }
end

local function encode(p)
    local t = p.tint
    return string.format("%d %.8g %.8g %.8g %.8g %.8g %.8g %.8g",
        p.ior,p.dispersion,p.saturation,t.x,t.y,t.z,p.depth,p.roughness)
end

local function decode(s)
    local a = string.Explode(" ", s)
    return C.Properties({ior=a[1], dispersion=a[2], saturation=a[3], tint={a[4],a[5],a[6]},
        depth=a[7], roughness=a[8]})
end

function C.Get(e)
    if not IsValid(e) then return end
    if e.GetCrystalProperties then return e:GetCrystalProperties() end
    if e:GetMaterial() ~= material then return end
    return decode(e:GetNW2String(tag,""))
end

if SERVER then
    function C.Set(e, options)
        if not IsValid(e) or e:IsWorld() then return end
        local p = C.Properties(options)
        if e.SetCrystalProperties then
            e:SetCrystalProperties(p)
        else
            e:SetMaterial(material)
            e:SetNW2String(tag, encode(p))
            duplicator.StoreEntityModifier(e,tag,{recipe=encode(p)})
        end
        return p
    end
    duplicator.RegisterEntityModifier(tag,function(_,e,data)
        if isstring(data.recipe) then C.Set(e,decode(data.recipe)) end
    end)
else
    -- Exact binary fractions in the tiny near-depth interval [2^-22,2^-21).
    -- This leaves the actual colour, alpha and Fresnel value free for ordinary Source rendering.
    -- Only a new recipe writes anything. Identical pieces share a token.
    local ranges, recipes = {}, {}
    local path = "specter_crystals.txt"
    file.Write(path,"")
    function C.Range(p)
        local line = encode(p)
        if ranges[line] then return ranges[line] end
        local key = tonumber(util.CRC(line)) % 8388608
        while recipes[key] and recipes[key] ~= line do key = (key + 1) % 8388608 end
        recipes[key] = line
        file.Append(path,string.format("%d %s\n",key,line))
        ranges[line] = (8388608 + key) / 35184372088832
        return ranges[line]
    end

    local bound = setmetatable({}, {__mode="k"})
    local function bind(e, recipe)
        if not IsValid(e) or e.GetCrystalProperties then return end
        local old = bound[e]
        if old then
            if old.recipe ~= recipe then
                old.recipe, old.range = recipe, C.Range(decode(recipe))
            end
            return
        end
        local state = {draw=e.RenderOverride, recipe=recipe, range=C.Range(decode(recipe))}
        bound[e] = state
        e.RenderOverride = function(ent, flags)
            if ent:GetMaterial() ~= material then
                return (state.draw or ent.DrawModel)(ent,flags)
            end
            -- Initial baseline properties can arrive after NetworkEntityCreated.
            local current = ent:GetNW2String(tag,"")
            if current ~= state.recipe then bind(ent,current) end
            render.DepthRange(state.range,1)
            local ok, err = pcall(state.draw or ent.DrawModel,ent,flags)
            render.DepthRange(0,1)
            if not ok then ErrorNoHaltOnce(tostring(err)) end
        end
    end
    hook.Add("EntityNetworkedVarChanged",tag,function(e,key,_,recipe)
        if key == tag and isstring(recipe) then bind(e,recipe) end
    end)
    local function onVisible(e)
        if not IsValid(e) or e.GetCrystalProperties then return end
        local recipe = e:GetNW2String(tag,"")
        if recipe ~= "" or e:GetMaterial() == material then bind(e,recipe) end
    end
    hook.Add("NotifyShouldTransmit",tag,function(e,visible)
        if visible then onVisible(e) end
    end)
    hook.Add("NetworkEntityCreated",tag,function(e)
        timer.Simple(0,function() onVisible(e) end)
    end)
end

-- Extend the stock Material tool, keeping its own permissions, whitelist,
-- attachments, duplication, other materials and normal undo/reset behaviour.
local controls = {
    {"ior", "Index × 10,000", 15168, 10000, 30000, 0},
    {"dispersion", "Spectral spread", 1, 0, 4, 2},
    {"saturation", "Tint saturation", 1, 0, 1, 2},
    {"red", "Red transmitted", 0.96, 0, 1, 3},
    {"green", "Green transmitted", 0.99, 0, 1, 3},
    {"blue", "Blue transmitted", 0.97, 0, 1, 3},
    {"depth", "Absorption depth", 400, 1, 2000, 1},
    {"roughness", "Roughness", 0.02, 0, 1, 3}
}
local prefix = "specter_crystal_"
local copy = tag..".Copy"
local brushPath = "specter_crystal_brush.txt"

-- Read only this player's active brush. The saved client recipe is never
-- authoritative for the server and never updates already painted objects.
local function activeBrush(player)
    local values = {}
    for _,v in ipairs(controls) do
        local name = prefix..v[1]
        local x = player and player:GetInfoNum(name,v[3]) or GetConVar(name):GetFloat()
        values[v[1]] = value(x,v[3],v[4],v[5])
    end
    values.tint = Vector(values.red,values.green,values.blue)
    return C.Properties(values)
end

if SERVER then
    util.AddNetworkString(copy)
else
    for _,v in ipairs(controls) do
        CreateClientConVar(prefix..v[1],tostring(v[3]),true,true,v[2],v[4],v[5])
    end
    local function loadBrush(p)
        p.red, p.green, p.blue = p.tint:Unpack()
        for _,v in ipairs(controls) do
            RunConsoleCommand(prefix..v[1],tostring(p[v[1]]))
        end
    end
    -- Archived Lua convars can reset on a fresh launch. Restore an explicitly
    -- saved brush without changing the active stock material or tool.
    local saved = file.Read(brushPath,"DATA")
    if saved and #string.Explode(" ",saved) == #controls then loadBrush(decode(saved)) end
    net.Receive(copy,function()
        loadBrush(decode(net.ReadString()))
        RunConsoleCommand("material_override",material)
    end)
end

local function target(trace)
    local e = trace.Entity
    if IsValid(e) and IsValid(e.AttachedEntity) then return e.AttachedEntity end
    return e
end

local function clear(e)
    if IsValid(e) and e:GetNW2String(tag,"") ~= "" then
        e:SetNW2String(tag,"")
        duplicator.ClearEntityModifier(e,tag)
    end
end

local function extend(tool, mode)
    if mode ~= "material" or not tool or tool.SpecterOptions then return end
    tool.SpecterOptions = true
    if CLIENT then
        local panel = tool.BuildCPanel
        tool.BuildCPanel = function(p,...)
            p:Button("Use crystal", "material_override", material)
            p:Help("Enter to apply. Left click to paint. Right click to copy all crystal settings.")
            for _,v in ipairs(controls) do
                p:NumSlider(v[2],prefix..v[1],v[4],v[5],v[6])
            end
            local save = p:Button("Save crystal settings")
            save.DoClick = function()
                local recipe = encode(activeBrush())
                file.Write(brushPath,recipe)
                if file.Read(brushPath,"DATA") == recipe then
                    notification.AddLegacy("Crystal settings saved", NOTIFY_GENERIC, 2)
                else
                    notification.AddLegacy("Could not save crystal settings", NOTIFY_ERROR, 4)
                end
            end
            return panel(p,...)
        end
        return
    end
    local left, right, reset = tool.LeftClick, tool.RightClick, tool.Reload
    function tool:LeftClick(trace)
        local done = left(self,trace)
        if not done then return done end
        local e = target(trace)
        if not IsValid(e) then return done end
        if self:GetClientInfo("override") == material and e:GetMaterial() == material then
            C.Set(e,activeBrush(self:GetOwner()))
        elseif e:GetMaterial() ~= material then
            clear(e)
        end
        return done
    end
    function tool:RightClick(trace)
        local p = C.Get(target(trace))
        if not p then return right(self,trace) end
        net.Start(copy)
        net.WriteString(encode(p))
        net.Send(self:GetOwner())
        return true
    end
    function tool:Reload(trace)
        local done = reset(self,trace)
        if done then clear(target(trace)) end
        return done
    end
end

hook.Add("PreRegisterTOOL",tag,extend)
hook.Add("CanTool",tag,function(_,_,mode,tool) extend(tool,mode) end)
local function existing()
    local w = weapons.GetStored("gmod_tool")
    if w and w.Tool then extend(w.Tool.material,"material") end
end
existing()
hook.Add("Initialize",tag,existing)
