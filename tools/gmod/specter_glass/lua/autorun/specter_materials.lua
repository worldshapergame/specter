-- Match the Material tool's visual override with the real collision surface.
-- Only this map opts in. Leave the stock stool and other exhibits alone.
if SERVER then AddCSLuaFile() end
if game.GetMap() ~= "specter_showcase" then return end

local id = "Specter.PaintYard"
local catalogue,modulation = {},{}
local screen = "models/screenspace"
local camera = "models/rendertarget"
local displays = {paint_display_screen=screen, paint_display_camera=camera}
local surfaces = {
    ["debug/env_cubemap_model"]="metal",
    ["models/shiny"]="metal",
    ["models/props_c17/frostedglass_01a"]="glass",
    ["models/props_lab/tank_glass001"]="glass",
    ["brick/brick_model"]="brick",
    ["models/props_pipes/guttermetal01a"]="metal",
    ["models/props_pipes/pipesystem01a_skin3"]="metal",
    ["models/props_wasteland/wood_fence01a"]="wood",
    ["models/props_foliage/tree_deciduous_01a_trunk"]="wood",
    ["models/props_c17/furniturefabric003a"]="carpet",
    ["models/props_c17/furnituremetal001a"]="metal",
    ["models/props_c17/paper01"]="paper",
    ["models/flesh"]="flesh",
    ["hunter/myplastic"]="plastic",
    ["models/xqm/lightlinesred_tool"]="metal",
    ["models/player/shared/gold_player"]="metal",
    ["models/player/shared/ice_player"]="ice",
}
-- Several PHX VMTs omit their surface or declare another one entirely.
for _,name in ipairs({"metalset_1-2","metalfloor_2-3","bluemetal","cube","dome","gear","stripes"}) do
    surfaces["phoenix_storms/"..name] = "metal"
end
for _,colour in ipairs({"green","red","blue"}) do
    surfaces["phoenix_storms/wire/pcb_"..colour] = "computer"
end
surfaces["phoenix_storms/plastic"] = "plastic"
surfaces["phoenix_storms/wood"] = "wood"

if SERVER then AddCSLuaFile("specter/paint_catalogue.lua") end
for _,entry in ipairs(include("specter/paint_catalogue.lua")) do
    local path,prop = entry[1],entry[2]
    surfaces[path] = prop
    catalogue[#catalogue+1] = path
    -- Many wall finishes share one base image. Model overrides in the live
    -- view can lose the brush tint, so carry it on the plate itself.
    local vmt=file.Read("materials/"..path..".vmt","GAME") or ""
    local rgb=vmt:match('"%$color"%s+"%[([^%]]+)%]"')
    local alpha=tonumber(vmt:match('"%$alpha"%s+"([%d%.]+)"')) or 1
    if rgb or alpha<1 then
        local tint=Vector(rgb or "1 1 1")
        local function channel(c) return math.Round(255*math.Clamp(c,0,1)^.45455) end
        modulation[path]=Color(channel(tint.x),channel(tint.y),channel(tint.z),math.Round(alpha*255))
    end
    if not list.Contains("OverrideMaterials",path) then list.Add("OverrideMaterials",path) end
end

if SERVER then
    local original = setmetatable({}, {__mode="k"})
    local fixtures = setmetatable({}, {__mode="k"})
    local function apply(e)
        if not IsValid(e) then return end
        local phys = e:GetPhysicsObject()
        if not IsValid(phys) then return end
        local finish = e:GetMaterial():lower()
        local surface = surfaces[finish]
        if not original[e] then
            original[e]={surface=phys:GetMaterial(), colour=e:GetColor(), mode=e:GetRenderMode()}
        end
        -- A render effect (wireframe, camera feed, force field) has no
        -- physical substance. Revert to the unpainted substrate on those
        -- and on reload, even after cycling through several materials.
        local base = original[e]
        local target = surface or base.surface
        local fixture=fixtures[e]
        if fixture then
            -- A live screen needs one UV square, even on the large sound
            -- strip. Repainting or reloading restores the normal UV pitch.
            local shape=fixture.shape
            if finish==screen or finish==camera then shape="frame_"..shape end
            local path="models/specter_showcase/paint/"..shape.."_"..target..".mdl"
            -- Footstep and bullet traces use the model's compiled surface.
            -- Change only the substrate. Keep the tool's material override.
            if e:GetModel()~=path then
                e:SetModel(path)
                e:SetPos(fixture.pos)
                e:SetAngles(fixture.ang)
                e:PhysicsInit(SOLID_VPHYSICS)
                phys=e:GetPhysicsObject()
                if not IsValid(phys) then return end
            end
            e:SetMoveType(MOVETYPE_NONE)
            phys:EnableMotion(false)
        end
        local tint=modulation[finish]
        if tint or base.tinted then
            e:SetRenderMode(tint and tint.a<255 and RENDERMODE_TRANSALPHA or base.mode)
            e:SetColor(tint or base.colour)
            base.tinted=tint~=nil
        end
        phys:SetMaterial(target)
        if not fixture then e:SetNWString(id,target) end
    end
    hook.Add("CanTool",id,function(_,tr,mode,_,button)
        if mode~="material" or button==2 then return end
        local e=tr.Entity
        if not IsValid(e) then return end
        if IsValid(e.AttachedEntity) then e=e.AttachedEntity end
        if not fixtures[e] and (e:CreatedByMap() or e:GetClass()~="prop_physics") then return end
        -- CanTool runs before the stool and other permission hooks. Observe
        -- the actual result on the next tick without replacing LeftClick.
        local before=e:GetMaterial()
        timer.Simple(0,function()
            if IsValid(e) and before~=e:GetMaterial() then apply(e) end
        end)
    end)
    local function setup()
        for _,e in ipairs(ents.FindByName("paint_*")) do
            local body=e:GetPhysicsObject()
            if IsValid(body) then
                fixtures[e]={shape=e:GetName():match("^paint_(%a+)"),pos=e:GetPos(),ang=e:GetAngles()}
                body:EnableMotion(false)
                local i=tonumber(e:GetName():match("^paint_sample_(%d+)$"))
                local finish=displays[e:GetName()] or catalogue[i]
                if finish then e:SetMaterial(finish) end
                apply(e)
            end
        end
    end
    hook.Add("InitPostEntity",id,setup)
    hook.Add("PostCleanupMap",id,function() timer.Simple(0,setup) end)
    hook.Add("PhysgunPickup",id,function(_,e) if fixtures[e] then return false end end)
    hook.Add("GravGunPickupAllowed",id,function(_,e) if fixtures[e] then return false end end)
    hook.Add("EntityTakeDamage",id,function(e) if fixtures[e] then return true end end)
    return
end

-- Supply an actual second view to the stock Camera material while the
-- visitor is looking at this rack. Leave the shared target alone elsewhere.
-- Centre of the right-hand fixture in showcase_materials.build. A global
-- entity reference can arrive long after the plate is already visible.
local mount=Vector(-2232,617.25,64)
local drawing,panel
hook.Add("PreRender",id,function()
    if drawing then return end
    local viewer=LocalPlayer()
    if not IsValid(viewer) then return end
    local delta=mount-viewer:EyePos()
    if delta.y<=0 or delta:LengthSqr()>650^2 or delta:Dot(viewer:EyeAngles():Forward())<=0 then return end
    if not IsValid(panel) then
        for _,e in ipairs(ents.FindInSphere(mount,4)) do
            if e:GetClass()=="prop_physics" and e:GetPos():DistToSqr(mount)<1 then
                panel=e
                break
            end
        end
    end
    if not IsValid(panel) or panel:IsDormant() or panel:GetMaterial():lower()~=camera then return end
    local target=Material(camera):GetTexture("$basetexture")
    if not target or target:GetName():lower()~="_rt_camera" then return end
    drawing=true
    render.PushRenderTarget(target)
    -- Frame the joint between the two paintable surfaces. Both finishes
    -- stay visible even when the visitor is standing at the screen rack.
    render.RenderView({origin=Vector(-3185,423,71),angles=Angle(8,80,0),fov=30,
        x=0,y=0,w=target:Width(),h=target:Height(),aspectratio=16/9,
        drawviewmodel=false,drawhud=false})
    render.PopRenderTarget()
    drawing=false
end)

-- A networked prop_physics often has no local physics body. Build its own
-- model's collision mesh on the client so tracing and Specter see the same
-- surface as the server. Never replace a live collision mesh with a box.
local function sync(e)
    if not IsValid(e) or e:GetClass()~="prop_physics" then return end
    local surface=e:GetNWString(id,"")
    if surface=="" then return end
    local phys=e:GetPhysicsObject()
    if not IsValid(phys) then
        e:PhysicsInit(SOLID_VPHYSICS)
        phys=e:GetPhysicsObject()
        if not IsValid(phys) then return end
        phys:EnableMotion(false)
    end
    phys:SetMaterial(surface)
end
local function refresh(e)
    timer.Simple(0,function() sync(e) end)
end
hook.Add("EntityNetworkedVarChanged",id,function(e,key)
    if key==id then refresh(e) end
end)
hook.Add("NetworkEntityCreated",id,refresh)
hook.Add("NotifyShouldTransmit",id,function(e,visible)
    if visible then refresh(e) end
end)
