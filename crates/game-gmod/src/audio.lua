-- Shared by the client and the in-process singleplayer server. Everything else belongs
-- to the portable mixer. Events not claimed here stay in the render stream.
local send = ...
if SERVER and not game.SinglePlayer() then return end
send(13,SERVER and 1 or 0)
local voices = {}
local volume = GetConVar("volume")
-- PointContents handles world brushes. Also test water on entities at the
-- exact sample point. A ray hitting a nearby surface or pool rim is not immersion.
local waterRay={mask=CONTENTS_WATER,ignoreworld=true,output={},endpos=Vector()}
local function wet(p)
    if bit.band(util.PointContents(p),CONTENTS_WATER)~=0 then return 1 end
    waterRay.start=p
    waterRay.endpos:Set(p)
    waterRay.endpos.z=p.z+0.01
    waterRay.output.StartSolid=false
    util.TraceLine(waterRay)
    return waterRay.output.StartSolid and 1 or 0
end
local function pose(p,v) return p.x,p.y,p.z,v.x,v.y,v.z,wet(p) end
local function center(e)
    if e:IsPlayer() and (SERVER or e == LocalPlayer()) then return e:EyePos() end
    return e:WorldSpaceCenter()
end
local mute = GetConVar("snd_mute_losefocus")
local function emit(d)
    local name=string.lower(d.SoundName or ""):gsub("^%)*","")
    local ent=IsValid(d.Entity) and not d.Entity:IsWorld() and d.Entity or nil
    local id=ent and ent:EntIndex() or 0
    local channel,flags=d.Channel or 0,d.Flags or 0
    local level,pitch=d.Volume or 1,d.Pitch or 100
    -- Change and stop can be sent with an empty name or no origin.
    if bit.band(flags,39)~=0 then
        send(2,name,id,channel,flags,level,pitch)
        return
    end
    local p=d.Pos or (ent and center(ent))
    if not p or (d.SoundLevel or 0)<=0 or level<=0 or #name>512
        or not name:find("^[%w_]") or name:find("..",1,true) or name:find(":",1,true) then return end
    -- An explicit world position is an emission point, even when the game
    -- also supplies its owner for channel and stop notifications.
    local follow=ent and not d.Pos
    local v=follow and ent:GetVelocity() or vector_origin
    local t=d.SoundTime or 0
    if t~=0 then t=t-CurTime() end
    -- The game can stop player ambience internally without dispatching
    -- another EntityEmitSound. Only a repeating, attached static sound
    -- started under water can acquire that lifetime (checked after lookup).
    local submerged=follow and ent:IsPlayer() and channel==CHAN_STATIC
        and (ent:WaterLevel()==3 or wet(p)==1)
    local status=send(2,name,id,channel,flags,level,pitch,t,follow and 1 or 0,
        submerged and 1 or 0,pose(p,v))
    if status==1 then
        if follow then
            local now=SysTime()
            local parent=ent:GetParent()
            local independent=not ent:IsPlayer() and not (IsValid(parent) and parent:IsPlayer())
            voices[id]={entity=ent,at=center(ent),last=now,born=now,air=independent and 1 or 0}
        end
        return false
    end
end
local function soundEvent(d)
    if send(12)==0 then return end
    local before=SysTime()
    local result=emit(d)
    send(11,SysTime()-before,result==false and 1 or 0)
    return result
end

local function follow(t)
    for id,info in pairs(voices) do
        local e=info.entity
        if not IsValid(e) then send(7,id) voices[id]=nil
        elseif t-info.born>0.3 and send(8,id)==0 then voices[id]=nil
        else
            local q=center(e)
            local velocity=e:GetVelocity()
            if velocity:LengthSqr()<0.01 and t-info.last>0.001 and q:DistToSqr(info.at)<256*256 then
                velocity=(q-info.at)/(t-info.last)
            end
            send(3,id,info.air,pose(q,velocity))
            info.at,info.last=q,t
        end
    end
end
hook.Add("EntityEmitSound","Specter.PhysicalSound",soundEvent)
if SERVER then
    -- Only the client publishes the listener, scene hulls and game volume.
    hook.Add("Think","Specter.PhysicalSources",function()
        if next(voices) and send(12)==1 then
            local start=SysTime()
            follow(start)
            send(9,SysTime()-start,1)
        end
    end)
    return
end

-- Query the declaration only when a whole-model override changes. The
-- physics object can still describe the substrate under a painted finish.
local function material(e,obj)
    local override=e:GetMaterial() or ""
    if obj.override~=override then
        obj.override=override
        obj.finish=nil
        if override~="" then
            local finish=Material(override)
            if finish and not finish:IsError() then
                local prop=finish:GetString("$surfaceprop")
                if prop and prop~="" and prop~="default" then obj.finish=prop end
            end
        end
    end
    if obj.finish then return obj.finish end
    local phys=e:GetPhysicsObject()
    local mat=IsValid(phys) and phys:GetMaterial() or ""
    if mat=="" or mat=="default" or string.sub(mat,1,1)=="$" then
        mat=(e:GetBoneCount()>0 and e:GetBoneSurfaceProp(0)) or ""
    end
    return mat
end
-- Keep a slot for each hull. Only changed bounds cross the Lua boundary.
-- Refresh membership and physical material separately from motion.
local nearby,known,scan,origin={}, {},0,nil
local queue,staged={},{}
local nextItem=1
local function rescan()
    scan=0
end
hook.Add("OnEntityCreated","Specter.HullAdded",rescan)
hook.Add("EntityRemoved","Specter.HullRemoved",rescan)
-- Native client transforms update the current hulls every frame.
-- Lua only refreshes membership and material, with a limited slice per tick.
local function hulls(p,t)
    if not queue[1] and t<scan and origin and origin:DistToSqr(p)<=128*128 then return end
    local changed=false
    -- Stagger expensive collision and surface queries. Continue using the
    -- previous complete set while preparing the next membership snapshot.
    if not queue[1] and (t>=scan or not origin or origin:DistToSqr(p)>128*128) then
        queue=ents.FindInSphere(p,1600)
        origin=p nextItem=1
    end
    if queue[1] then
        local me=LocalPlayer()
        local limit=math.min(nextItem+9,#queue)
        for i=nextItem,limit do
            local e=queue[i]
            if IsValid(e) and e~=me and not e:IsWorld() and e:IsSolid() and not e:IsWeapon()
                    and not e:IsPlayer() and not e:IsNPC() then
                local obj=known[e]
                local lo,hi=e:OBBMins(),e:OBBMaxs()
                if not obj or obj.lo~=lo or obj.hi~=hi then
                    local half=(hi-lo)*0.5
                    if math.min(half.x,half.y,half.z)>0.05 and half:LengthSqr()>64 then
                        obj={entity=e,id=e:EntIndex(),lo=lo,hi=hi,half=half,middle=e:OBBCenter()}
                    else obj=nil end
                end
                if obj then
                    local mat=material(e,obj)
                    if obj.mat~=mat then obj.position=nil obj.mat=mat end
                    staged[#staged+1]=obj
                end
            end
        end
        nextItem=limit+1
        if limit==#queue then
            if #staged>128 then
                for _,obj in ipairs(staged) do
                    obj.distance=IsValid(obj.entity) and obj.entity:GetPos():DistToSqr(p) or math.huge
                end
                table.sort(staged,function(a,b) return a.distance<b.distance end)
                for i=#staged,129,-1 do staged[i]=nil end
            end
            changed=#staged~=#nearby
            nearby,scan,known=staged,t+1.4,{}
            for _,obj in ipairs(nearby) do known[obj.entity]=obj end
            staged={} queue={}
        end
    end
    if queue[1] then return end
    local n=0
    for i=1,#nearby do
        local obj=nearby[i]
        local e=obj.entity
        if IsValid(e) then
            n=n+1
            if not obj.position or obj.slot~=n then
                local q,a=e:GetPos(),e:GetAngles()
                obj.position,obj.slot=q,n
                local m,h=obj.middle,obj.half
                local c=e:LocalToWorld(m)
                local f,r,u=e:GetForward(),e:GetRight(),e:GetUp()
                send(4,obj.id,c.x,c.y,c.z,h.x,h.y,h.z,
                    f.x,f.y,f.z,r.x,r.y,r.z,u.x,u.y,u.z,obj.mat,n,
                    m.x,m.y,m.z,q.x,q.y,q.z,a.p,a.y,a.r)
                changed=true
            end
        else
            changed=true scan=0
        end
    end
    if changed and send(5,n)==0 then
        for _,obj in ipairs(nearby) do obj.slot=nil end
        scan=0
    end
end
local last,at,nextHull,viewFrame
local function listen(player,p,a)
    if send(0)==0 then return end
    local t=SysTime()
    local v=vector_origin
    -- A camera cut is not physical motion.
    if last and p~=last and t>at and last:DistToSqr(p)<math.min(256,4096*(t-at))^2 then
        v=(p-last)/(t-at)
    end
    last,at=p,t
    local r,f=a:Right(),a:Forward()
    send(1,p.x,p.y,p.z,v.x,v.y,v.z,wet(p),r.x,r.y,r.z,f.x,f.y,f.z,
        system.HasFocus() and volume:GetFloat() or (mute and mute:GetBool() and 0 or volume:GetFloat()),
        (game.SinglePlayer() and gui.IsGameUIVisible()) and 1 or 0,CurTime(),player:EntIndex())
    follow(t)
    if not nextHull or t>=nextHull then hulls(p,t) nextHull=t+1/30 end
    send(9,SysTime()-t)
end
-- Use the primary rendered view after CalcView, including stair smoothing
-- and detached cameras. A second view in the same frame can be a reflection.
hook.Add("RenderScene","Specter.PhysicalView",function(p,a)
    local frame=FrameNumber()
    if frame==viewFrame then return end
    local player=LocalPlayer()
    if not IsValid(player) then return end
    viewFrame=frame
    listen(player,p,a)
end)
hook.Add("Think","Specter.PhysicalListener",function()
    -- Keep audio alive in the absence of renders. Never overwrite an active
    -- camera with the player's potentially submerged body on the next Think.
    if viewFrame and FrameNumber()-viewFrame<=1 then return end
    local player=LocalPlayer()
    if IsValid(player) then listen(player,player:EyePos(),player:EyeAngles()) end
end)
hook.Add("ShutDown","Specter.PhysicalStop",function() send(6) end)
