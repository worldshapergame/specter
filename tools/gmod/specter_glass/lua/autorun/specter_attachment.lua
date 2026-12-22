-- Supply the world attachment in a colour- and depth-write-disabled pass.
-- First-person geometry never enters the player's third-person skeleton.
if SERVER then AddCSLuaFile() return end

local prop, weapon, ownerModel, modelPath, bind, joint
local function release()
    if IsValid(prop) then prop:Remove() end
    prop, weapon, ownerModel, modelPath, bind, joint = nil,nil,nil,nil,nil,nil
end
hook.Add("ShutDown","SpecterAttachment",release)

local function prepare(ply,gun,path)
    release()
    weapon,ownerModel,modelPath=gun,ply:GetModel(),path
    prop=ClientsideModel(path,RENDERGROUP_OPAQUE)
    if not IsValid(prop) then return end
    prop:SetNoDraw(true)
    prop:DrawShadow(false)
    prop:SetPos(vector_origin)
    prop:SetAngles(angle_zero)
    prop:SetupBones()
    -- The world model supplies the grip offset in its bind pose.
    -- Match by shared skeleton, never by weapon or character name.
    for i=0,prop:GetBoneCount()-1 do
        local name=prop:GetBoneName(i)
        local other=name and ply:LookupBone(name)
        local matrix=other and prop:GetBoneMatrix(i)
        if matrix then
            joint,bind=other,matrix:GetInverse()
            break
        end
    end
end

hook.Add("PreDrawEffects","SpecterWorldAttachment",function()
    local ply=LocalPlayer()
    if not IsValid(ply) or not ply:Alive() or ply:ShouldDrawLocalPlayer() or GetViewEntity()~=ply then return end
    local gun=ply:GetActiveWeapon()
    if not IsValid(gun) then return end
    local path=gun:GetWeaponWorldModel()
    -- Native weapons can leave the script-facing world model blank.
    if not path or path=="" then path=gun:GetModel() end
    local view=ply:GetViewModel()
    if not path or path=="" or (IsValid(view) and path==view:GetModel()) then return end
    if weapon~=gun or ownerModel~=ply:GetModel() or path~=modelPath or not IsValid(prop) then
        prepare(ply,gun,path)
    end
    if not bind or not IsValid(prop) then return end
    ply:SetupBones()
    local anchor=ply:GetBoneMatrix(joint)
    if not anchor then return end
    local transform=anchor*bind
    prop:SetPos(transform:GetTranslation())
    prop:SetAngles(transform:GetAngles())
    prop:InvalidateBoneCache()
    prop:SetSkin(gun:GetSkin())
    prop:SetupBones()
    render.OverrideDepthEnable(true,false)
    render.OverrideColorWriteEnable(true,false)
    render.OverrideAlphaWriteEnable(true,false)
    render.DepthRange(1/32,31/32)
    local ok,err=pcall(prop.DrawModel,prop)
    render.DepthRange(0,1)
    render.OverrideAlphaWriteEnable(false)
    render.OverrideColorWriteEnable(false)
    render.OverrideDepthEnable(false)
    if not ok then ErrorNoHaltOnce(tostring(err)) end
end)
