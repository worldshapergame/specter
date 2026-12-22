-- The only game-specific part is reading entity and physics data. No model or
-- weapon names are involved. Server and client never report the same body.
do
local send=...
local realm=CLIENT and game.SinglePlayer() and 1 or 0
local live,pending={},{}
local function surface(s)
    s=string.lower(s or "")
    if s:find("alumin") then return 6 end
    if s:find("metal") or s:find("steel") or s:find("iron") then return 1 end
    if s:find("wood") then return 2 end
    if s:find("glass") then return 3 end
    if s:find("cloth") or s:find("carpet") or s:find("fabric") then return 4 end
    if s:find("plastic") then return 5 end
    if s:find("concrete") or s:find("rock") or s:find("tile") then return 7 end
    if s:find("rubber") then return 8 end
    if s:find("leather") then return 9 end
    if s:find("rope") or s:find("cable") then return 10 end
    if s:find("flesh") then return 11 end
    return 0
end
local function describe(e,b)
    local phys=e:GetPhysicsObject()
    local mat=IsValid(phys) and phys:GetMaterial() or ""
    if mat=="" or mat=="default" or mat:sub(1,1)=="$" then
        mat=(e:GetBoneCount()>0 and e:GetBoneSurfaceProp(0)) or mat
    end
    if b.raw~=mat then b.mat=surface(mat) b.raw=mat end
    local lo,hi=e:OBBMins(),e:OBBMaxs()
    local x,y,z=hi.x-lo.x,hi.y-lo.y,hi.z-lo.z
    -- Tiny non-physical projectile hit boxes can conceal the real aspect
    -- ratio. The model header provides local extents without loading a mesh.
    if b.held or (not IsValid(phys) and (x*y*z<=0 or math.max(x,y,z)<=4)) then
        local a,d=e:GetModelBounds()
        if a and d then
            local q=(d-a)*math.abs(e:GetModelScale() or 1)
            if math.min(q.x,q.y,q.z)>0 and (b.held or math.max(q.x,q.y,q.z)>math.max(x,y,z)) then
                b.mid=(d+a)*(0.5*math.abs(e:GetModelScale() or 1))
                x,y,z=q.x,q.y,q.z
            end
        end
    end
    if x*y*z<=0 then
        local r=e:BoundingRadius()*2
        x,y,z=r,r,r
    end
    b.x,b.y,b.z=x,y,z
    b.fill=IsValid(phys) and (phys:GetVolume() or 0)/math.max(0.001,x*y*z) or 0
    if b.fill==0 and IsValid(phys) and math.min(x,y,z)>0.96*math.max(x,y,z) then
        local inertia=phys:GetInertia()
        local k=(inertia.x+inertia.y+inertia.z)/math.max(0.001,phys:GetMass()*(x*x+y*y+z*z))
        if k>0.075 and k<0.124 then b.fill=math.pi/6 end
    end
    b.phys=IsValid(phys) and phys or nil
    b.fixed=e:GetMoveType()==MOVETYPE_NONE
    b.kinematic=b.fixed or not b.phys or not b.phys:IsMotionEnabled()
end
-- A chain of successively narrower, moving links supplies an actual outline.
-- An isolated bounding box contains no measurement of the far end's width.
local function outline(e,b)
    local links=b.links
    local prev=e:GetForward()
    local bend=0
    for i=1,#links do
        if not IsValid(links[i]) then b.links=nil return 0 end
        local axis=links[i]:GetForward()
        bend=math.max(bend,1-math.abs(axis:Dot(prev)))
        prev=axis
    end
    return bend
end
local function chain(e,b)
    local node=e
    local length=math.max(b.x,b.y,b.z)
    local width=math.min(b.x,b.y,b.z)
    if length<4*width or width<=0 then return end
    local links={}
    local last=width
    for i=1,16 do
        local children=node:GetChildren()
        if #children~=1 then break end
        node=children[1]
        local d=node:OBBMaxs()-node:OBBMins()
        local w=math.min(d.x,d.y,d.z)
        local l=math.max(d.x,d.y,d.z)
        if w<=0 or l<4*w or w>last*1.25 then break end
        links[i]=node last=w length=length+l
    end
    if #links>=2 then b.links=links b.length=length b.taper=width/last end
end
-- Count distinct solid arcs on a circle in the spinning plane. Query
-- collision, never the triangle mesh. Cache once per body, rate limit
-- for scenes with many rotating parts.
local nextRotor=0
local function blades(e,b,w,t)
    if b.blades or t<nextRotor or w:LengthSqr()<100000 then return end
    local x,y,z=b.x,b.y,b.z
    local axis,u,v,thin
    if x<y and x<z then axis,u,v,thin=e:GetForward(),e:GetRight(),e:GetUp(),x
    elseif y<z then axis,u,v,thin=e:GetRight(),e:GetForward(),e:GetUp(),y
    else axis,u,v,thin=e:GetUp(),e:GetForward(),e:GetRight(),z end
    local r=math.max(x,y,z)*0.32
    if r<1.2*thin then return end
    nextRotor=t+0.08
    local q=b.phys:LocalToWorld(b.phys:GetMassCenter())
    local h=axis*(thin+2)
    local pad=Vector(1,1,1)*(0.095*r)
    local trace={mins=-pad,maxs=pad,filter=function(obj) return obj==e end,ignoreworld=true}
    local first,last,count=false,false,0
    for i=0,31 do
        local a=i*math.pi/16
        local p=q+u*(r*math.cos(a))+v*(r*math.sin(a))
        trace.start=p-h trace.endpos=p+h
        local hit=util.TraceHull(trace).Entity==e
        if i==0 then first=hit elseif hit and not last then count=count+1 end
        last=hit
    end
    if first and not last then count=count+1 end
    b.blades=count>=2 and count or 0
end
-- Bounded rolling lists. Body slots and the outline cache are reused
-- for the lifetime of an entity. Do not query every dormant prop each frame.
local awake,cold={},{}
local cursor,hot=0,0
local crowded=0
local nextQuiet,urgent=0,0
local hands=0
-- Input can start an animation without changing the model or the player's
-- origin. Wake hand tracking immediately, independently of weapon type.
hook.Add("KeyPress","Specter.MotionGesture",function()
    hands=CurTime()+0.35
    urgent=math.max(urgent,hands)
end)
local function register(e)
    if not IsValid(e) or e:IsWorld() or e:IsPlayer() or e:IsNPC() or live[e] then return end
    if not e:GetModel() and e:GetSolid()==SOLID_NONE then return end
    local b={id=e:EntIndex(),birth=e:GetCreationID(),held=e:IsWeapon()}
    live[e]=b awake[#awake+1]=e
end
hook.Add("OnEntityCreated","Specter.MotionStart",function(e) pending[e]=true end)
hook.Add("EntityRemoved","Specter.MotionEnd",function(e)
    local b=live[e]
    if b and b.sent then send(16,b.id) end
    live[e]=nil pending[e]=nil
end)
local initial=true
local function sample(e,b,t)
    if not IsValid(e) or (CLIENT and e:IsDormant()) then return false end
    if b.native and t<b.refresh then return false end
    -- Removing an entry swaps in the tail. That entity may already have
    -- been visited in this tick. Zero elapsed time doesn't mean it stopped.
    if b.at==t then return true end
    local parent=e:GetParent()
    if IsValid(parent) then
        -- A camera model or rigid part of a character is already moving
        -- with its parent. Only a separately animated hand can swing past.
        if parent:IsPlayer() then
            if not b.held then return false end
        elseif live[parent] then return false end
    end
    local q,a,bone
    local owner=b.held and e:GetOwner()
    if owner and IsValid(owner) then
        if not owner:IsPlayer() or owner:GetActiveWeapon()~=e then return false end
        -- Avoid forcing a bone evaluation on every idle simulation tick.
        -- Animation changes, aiming and a moving hand defeat this cache.
        local seq,anim,aim=e:GetSequence(),owner:GetSequence(),owner:EyeAngles()
        if t>=hands and b.check and t<b.check and b.seq==seq and b.anim==anim and b.aim==aim
                and owner:GetVelocity():LengthSqr()<10000 then return true end
        if b.seq~=seq or b.anim~=anim then
            hands=t+0.25 urgent=math.max(urgent,hands)
        end
        b.seq,b.anim,b.aim=seq,anim,aim
        if e:GetBoneCount()<1 then return false end
        bone=e:GetBoneMatrix(0)
        if not bone then return false end
        q,a=bone:GetTranslation(),bone:GetAngles()
        if owner:GetPos():DistToSqr(q)>256*256 then return false end
    else
        q,a=e:GetPos(),e:GetAngles()
    end
    -- Compare metres per second, including rim motion, rather than a
    -- fixed displacement per tick. AngleDifference handles wraparound.
    if b.pos and not b.native then
        local dt=math.max(0.001,t-b.at)
        local turn=math.abs(math.AngleDifference(a.p,b.ang.p))+math.abs(math.AngleDifference(a.y,b.ang.y))+math.abs(math.AngleDifference(a.r,b.ang.r))
        local rim=turn*0.008726646*math.max(b.x or 1,b.y or 1,b.z or 1)
        local travel=240*dt
        if q:DistToSqr(b.pos)>travel*travel or rim>travel then
            urgent=t+0.12 b.slow=0
        else
            b.slow=(b.slow or 0)+1
        end
        if bone then b.check=b.slow>=3 and t+0.35 or nil end
    end
    b.at=t
    local moved=b.pos and (q~=b.pos or b.ang.p~=a.p or b.ang.y~=a.y or b.ang.r~=a.r)
    if not b.native and not bone and b.fixed and b.sent and t<b.refresh and not b.links and b.ang.p==a.p and b.ang.y==a.y and b.ang.r==a.r then
        local c=e:WorldSpaceCenter()
        if t>=b.water then
            b.wet=bit.band(util.PointContents(c),CONTENTS_WATER)~=0 and 1 or 0
            b.water=t+0.07
        end
        if send(17,b.id,b.birth,t,c.x,c.y,c.z,b.wet)==1 then
            b.pos,b.ang,b.sent=q,a,moved
            return moved
        end
    end
    local v=bone and vector_origin or e:GetVelocity()
    if bone and b.pos and not moved then return true end
    if v:LengthSqr()>62500 then urgent=t+0.12 end
    local active=moved or v:LengthSqr()>10000
    if not active and not b.sent and b.seen then return bone~=nil or t<b.seen end
    b.pos,b.ang=q,a
    if not active and not b.sent then
        if not b.seen then b.seen=t+0.075 urgent=math.max(urgent,b.seen) return true end
        return false
    end
    if not b.refresh or t>=b.refresh then
        describe(e,b)
        if not b.refresh or b.links then chain(e,b) end
        b.refresh=t+0.25+b.id%13*0.005
    end
    local w=b.phys and IsValid(b.phys) and b.phys:GetAngleVelocity() or vector_origin
    blades(e,b,w,t)
    local c=bone and (b.mid and (bone*b.mid) or q) or e:WorldSpaceCenter()
    if not b.water or t>=b.water then
        b.wet=bit.band(util.PointContents(c),CONTENTS_WATER)~=0 and 1 or 0
        b.water=t+0.07
    end
    local bend=b.links and outline(e,b) or 0
    local native=b.kinematic and not b.links and not bone
        and (b.native or (b.fixed and t<crowded) or (b.slow or 0)>=3)
    local middle=native and e:OBBCenter() or vector_origin
    local anchor=bone and owner:GetPos() or vector_origin
    local result=send(15,b.id,b.birth,t,c.x,c.y,c.z,v.x,v.y,v.z,
        b.wet,
        b.length or b.x,b.y,b.z,a.p,a.y,a.r,w.x,w.y,w.z,b.mat,b.fill,b.blades or 0,b.taper or 0,bend,
        native and 1 or 0,middle.x,middle.y,middle.z,bone and 1 or 0,anchor.x,anchor.y,anchor.z)
    b.native=result==2
    if b.native then b.sent=true b.refresh=t+0.7 return false end
    b.sent=active
    return active
end
hook.Add("Think","Specter.AirMotion",function()
    if send(14,realm)==0 then return end
    local start=SysTime()
    local t=CurTime()
    -- Sample fast motion at simulation rate. Newly created and woken
    -- bodies bypass the quiet scan cadence. Crowds tracked by the client
    -- keep receiving a fresh native transform every rendered frame.
    if not initial and t>=urgent and t<nextQuiet and not next(pending) then
        send(9,SysTime()-start,2)
        return
    end
    nextQuiet=t+0.095
    if initial then
        initial=false
        for _,e in ipairs(ents.GetAll()) do pending[e]=true end
    end
    local births=0
    for e in pairs(pending) do
        register(e) pending[e]=nil
        births=births+1
        if births>=32 then break end
    end
    if #awake>8 then crowded=t+0.5 urgent=t+0.06 end
    for _=1,math.min(22,#awake) do
        hot=hot%#awake+1
        local e=awake[hot]
        local b=live[e]
        if not b or not sample(e,b,t) then
            if b then cold[#cold+1]=e end
            awake[hot]=awake[#awake] awake[#awake]=nil
            hot=hot-1
        end
    end
    for _=1,math.min(2,#cold) do
        cursor=cursor%#cold+1
        local e=cold[cursor]
        local b=live[e]
        if b and (b.at==t or (not b.sent and b.pos and not b.held and IsValid(e) and b.pos==e:GetPos() and b.ang==e:GetAngles())) then
            -- No state change.
        elseif not b or sample(e,b,t) then
            if b then awake[#awake+1]=e end
            cold[cursor]=cold[#cold] cold[#cold]=nil
            cursor=cursor-1
        end
    end
    send(9,SysTime()-start,2)
end)
end
