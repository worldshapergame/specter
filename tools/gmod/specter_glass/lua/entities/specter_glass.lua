-- Specter glass: shapes of glass, crystal and ice to pick up and carry into the light.
--
-- Each has its kind (how much it bends light, the colour it takes on and over how much of it), its shape and its size.
-- All of them can be changed in the game: hold C, right-click it, Edit Properties. Every shape and kind is in the spawn
-- menu (Q), under Entities, "Specter glass: ...". The physics gun and the gravity gun carry them; they weigh what glass
-- of their size weighs.
--
-- What it does with light is told the usual way, so any renderer can read it: how much its faces mirror at a straight
-- look ($envmaptint, the Fresnel reflectance of glass of that index), how much of each colour gets through it ($alpha
-- and $color2), and its shape as a closed, smooth mesh. How much it parts the colours follows from its index.
AddCSLuaFile()

ENT.Type = "anim"
ENT.Base = "base_anim"
ENT.PrintName = "Specter glass"
ENT.Author = "Specter"
ENT.Spawnable = false
ENT.Editable = true
ENT.RenderGroup = RENDERGROUP_TRANSLUCENT

-- ---------------------------------------------------------------------------------------------------------------------
-- Kinds: index at 589 nm (the sodium d line), density (g/cm3), and the colour light takes on over `depth` units of it

local KINDS = {
    { id = "crown", name = "Crown glass", n = 1.5168, density = 2.51, tint = { 0.96, 0.99, 0.97 }, depth = 400 },
    { id = "flint", name = "Flint glass", n = 1.6200, density = 3.61, tint = { 0.98, 0.98, 0.95 }, depth = 400 },
    { id = "denseflint", name = "Dense flint glass", n = 1.7847, density = 4.74, tint = { 0.98, 0.97, 0.90 }, depth = 300 },
    { id = "acrylic", name = "Acrylic", n = 1.4914, density = 1.18, tint = { 0.99, 0.99, 0.99 }, depth = 800 },
    { id = "quartz", name = "Fused quartz", n = 1.4585, density = 2.20, tint = { 1, 1, 1 }, depth = 2000 },
    { id = "sapphire", name = "Sapphire", n = 1.7682, density = 3.98, tint = { 1, 1, 1 }, depth = 2000 },
    { id = "diamond", name = "Diamond", n = 2.4175, density = 3.52, tint = { 1, 1, 1 }, depth = 2000 },
    { id = "ice", name = "Ice", n = 1.3098, density = 0.92, tint = { 0.93, 0.98, 1.0 }, depth = 600 },
    { id = "blue", name = "Cobalt blue glass", n = 1.5168, density = 2.60, tint = { 0.10, 0.25, 0.90 }, depth = 6 },
    { id = "amber", name = "Amber glass", n = 1.5168, density = 2.60, tint = { 0.90, 0.50, 0.10 }, depth = 6 },
    { id = "ruby", name = "Ruby glass", n = 1.5168, density = 2.60, tint = { 0.90, 0.06, 0.08 }, depth = 6 },
    { id = "green", name = "Green glass", n = 1.5168, density = 2.60, tint = { 0.20, 0.75, 0.25 }, depth = 6 },
}

-- ---------------------------------------------------------------------------------------------------------------------
-- Shapes, about the origin, which is inside each. A triangle is { a, b, c, na, nb, nc }: its corners, anticlockwise
-- seen from outside, and the surface's way out at each

local function face(out, a, b, c, na, nb, nc)
    local n = (b - a):Cross(c - a)
    if n:Dot(a + b + c) < 0 then
        b, c, nb, nc = c, b, nc, nb
        n = -n
    end
    if not na then
        n:Normalize()
        na, nb, nc = n, n, n
    end
    out[#out + 1] = { a, b, c, na, nb, nc }
end

-- A polygon in (y, z) drawn out along x from -half to half; `round`: the sides are one smooth surface about the x axis
local function drawn(out, poly, half, round)
    local count = #poly
    local at = function(x, p) return Vector(x, p[1], p[2]) end
    for i = 2, count - 1 do
        face(out, at(-half, poly[1]), at(-half, poly[i]), at(-half, poly[i + 1]))
        face(out, at(half, poly[1]), at(half, poly[i]), at(half, poly[i + 1]))
    end
    for i = 1, count do
        local p, q = poly[i], poly[i % count + 1]
        local a, b, c, d = at(-half, p), at(-half, q), at(half, q), at(half, p)
        if round then
            local np, nq = Vector(0, p[1], p[2]):GetNormalized(), Vector(0, q[1], q[2]):GetNormalized()
            face(out, a, b, c, np, nq, nq)
            face(out, a, c, d, np, nq, np)
        else
            face(out, a, b, c)
            face(out, a, c, d)
        end
    end
end

local function circle(r, count)
    local poly = {}
    for i = 1, count do
        local t = 2 * math.pi * (i - 1) / count
        poly[i] = { r * math.cos(t), r * math.sin(t) }
    end
    return poly
end

local function ball(out, r, steps)
    local t = (1 + math.sqrt(5)) / 2
    local points = {
        Vector(-1, t, 0), Vector(1, t, 0), Vector(-1, -t, 0), Vector(1, -t, 0),
        Vector(0, -1, t), Vector(0, 1, t), Vector(0, -1, -t), Vector(0, 1, -t),
        Vector(t, 0, -1), Vector(t, 0, 1), Vector(-t, 0, -1), Vector(-t, 0, 1),
    }
    for _, p in ipairs(points) do p:Normalize() end
    local tris = {
        { 1, 12, 6 }, { 1, 6, 2 }, { 1, 2, 8 }, { 1, 8, 11 }, { 1, 11, 12 },
        { 2, 6, 10 }, { 6, 12, 5 }, { 12, 11, 3 }, { 11, 8, 7 }, { 8, 2, 9 },
        { 4, 10, 5 }, { 4, 5, 3 }, { 4, 3, 7 }, { 4, 7, 9 }, { 4, 9, 10 },
        { 5, 10, 6 }, { 3, 5, 12 }, { 7, 3, 11 }, { 9, 7, 8 }, { 10, 9, 2 },
    }
    for _ = 1, steps do
        local middles, finer = {}, {}
        local function middle(i, j)
            local key = math.min(i, j) * 100000 + math.max(i, j)
            if not middles[key] then
                points[#points + 1] = (points[i] + points[j]):GetNormalized()
                middles[key] = #points
            end
            return middles[key]
        end
        for _, f in ipairs(tris) do
            local ab, bc, ca = middle(f[1], f[2]), middle(f[2], f[3]), middle(f[3], f[1])
            finer[#finer + 1] = { f[1], ab, ca }
            finer[#finer + 1] = { f[2], bc, ab }
            finer[#finer + 1] = { f[3], ca, bc }
            finer[#finer + 1] = { ab, bc, ca }
        end
        tris = finer
    end
    for _, f in ipairs(tris) do
        local a, b, c = points[f[1]], points[f[2]], points[f[3]]
        face(out, a * r, b * r, c * r, a, b, c)
    end
end

-- Both faces parts of one sphere each, about the x axis, with a thin rim between them
local function lens(out, radius, sag, rim, rings, count)
    local R = (radius * radius + sag * sag) / (2 * sag)
    local edge = math.sqrt(R * R - radius * radius)
    for _, side in ipairs({ 1, -1 }) do
        local centre = Vector(side * (rim / 2 + sag - R), 0, 0)
        local function at(rho, t)
            local x = side * (rim / 2 + math.sqrt(R * R - rho * rho) - edge)
            local p = Vector(x, rho * math.cos(t), rho * math.sin(t))
            return p, (p - centre):GetNormalized()
        end
        for i = 1, rings do
            local r0, r1 = radius * (i - 1) / rings, radius * i / rings
            for j = 1, count do
                local t0, t1 = 2 * math.pi * (j - 1) / count, 2 * math.pi * j / count
                local a, na = at(r0, t0)
                local b, nb = at(r1, t0)
                local c, nc = at(r1, t1)
                local d, nd = at(r0, t1)
                face(out, a, b, c, na, nb, nc)
                -- (the first ring meets in the middle, in one triangle a piece)
                if i > 1 then face(out, a, c, d, na, nc, nd) end
            end
        end
    end
    local ring = circle(radius, count)
    for i = 1, count do
        local p, q = ring[i], ring[i % count + 1]
        local a, b = Vector(-rim / 2, p[1], p[2]), Vector(-rim / 2, q[1], q[2])
        local c, d = Vector(rim / 2, q[1], q[2]), Vector(rim / 2, p[1], p[2])
        local np, nq = Vector(0, p[1], p[2]):GetNormalized(), Vector(0, q[1], q[2]):GetNormalized()
        face(out, a, b, c, np, nq, nq)
        face(out, a, c, d, np, nq, np)
    end
end

-- `make(out, fine)`: fine for drawing (curves in pieces too small to see, and smooth between, as the light goes), coarse
-- for the body physics sees. `rest`: how far it reaches out of the ground
local SHAPES = {
    {
        id = "prism", noun = "prism", plural = "prisms", rest = 8,
        make = function(out)
            local h = 16 * math.sqrt(3) / 2
            drawn(out, { { -8, -h / 3 }, { 8, -h / 3 }, { 0, 2 * h / 3 } }, 16)
        end,
    },
    {
        id = "rightprism", noun = "right-angle prism", plural = "right-angle prisms", rest = 8,
        make = function(out)
            local a, b = -16 / 3, 32 / 3
            drawn(out, { { a, a }, { b, a }, { a, b } }, 12)
        end,
    },
    {
        id = "slab", noun = "slab", plural = "slabs", rest = 16,
        make = function(out) drawn(out, { { -2, -16 }, { 2, -16 }, { 2, 16 }, { -2, 16 } }, 16) end,
    },
    {
        id = "cube", noun = "cube", plural = "cubes", rest = 8,
        make = function(out) drawn(out, { { -8, -8 }, { 8, -8 }, { 8, 8 }, { -8, 8 } }, 8) end,
    },
    {
        id = "ball", noun = "ball", plural = "balls", rest = 8,
        make = function(out, fine) ball(out, 8, fine and 4 or 2) end,
    },
    {
        id = "lens", noun = "lens", plural = "lenses", rest = 16,
        make = function(out, fine) lens(out, 16, 3, 0.5, fine and 24 or 4, fine and 96 or 24) end,
    },
    {
        id = "rod", noun = "rod", plural = "rods", rest = 3,
        make = function(out, fine) drawn(out, circle(3, fine and 96 or 16), 16, true) end,
    },
}

-- What each shape is at a size: its triangles, the points of its body, its volume (cubic units), its mean chord
-- (4 V / A: how far light goes through it on average) and its bounds
local made = {}
local function shaped(which, size)
    local key = which .. ":" .. size
    if made[key] then return made[key] end
    local shape = SHAPES[which] or SHAPES[1]
    local tris, coarse = {}, {}
    shape.make(tris, true)
    shape.make(coarse, false)
    local volume, area = 0, 0
    local mins, maxs = Vector(1e9, 1e9, 1e9), Vector(-1e9, -1e9, -1e9)
    for _, t in ipairs(tris) do
        for i = 1, 3 do t[i] = t[i] * size end
        volume = volume + t[1]:Dot(t[2]:Cross(t[3])) / 6
        area = area + (t[2] - t[1]):Cross(t[3] - t[1]):Length() / 2
        for i = 1, 3 do
            mins = Vector(math.min(mins.x, t[i].x), math.min(mins.y, t[i].y), math.min(mins.z, t[i].z))
            maxs = Vector(math.max(maxs.x, t[i].x), math.max(maxs.y, t[i].y), math.max(maxs.z, t[i].z))
        end
    end
    local hull, seen = {}, {}
    for _, t in ipairs(coarse) do
        for i = 1, 3 do
            local p = t[i] * size
            local key2 = string.format("%.3f %.3f %.3f", p.x, p.y, p.z)
            if not seen[key2] then
                seen[key2] = true
                hull[#hull + 1] = p
            end
        end
    end
    made[key] = { tris = tris, hull = hull, volume = volume, chord = 4 * volume / area, mins = mins, maxs = maxs }
    return made[key]
end

-- ---------------------------------------------------------------------------------------------------------------------
-- What can be changed

local KIND_VALUES, SHAPE_VALUES = {}, {}
for i, kind in ipairs(KINDS) do KIND_VALUES[kind.name] = i end
for i, shape in ipairs(SHAPES) do SHAPE_VALUES[shape.noun:sub(1, 1):upper() .. shape.noun:sub(2)] = i end

function ENT:SetupDataTables()
    self:NetworkVar("Int", 0, "Kind", { KeyName = "kind", Edit = { type = "Combo", order = 1, category = "Glass", title = "Kind (sets all below)", values = KIND_VALUES } })
    self:NetworkVar("Float", 0, "IOR", { KeyName = "ior", Edit = { type = "Float", order = 2, category = "Glass", title = "Index of refraction (589 nm)", min = 1, max = 3 } })
    self:NetworkVar("Vector", 0, "Tint", { KeyName = "tint", Edit = { type = "VectorColor", order = 3, category = "Glass", title = "Colour seen through it" } })
    self:NetworkVar("Float", 1, "Depth", { KeyName = "depth", Edit = { type = "Float", order = 4, category = "Glass", title = "... over this many units of it", min = 1, max = 2000 } })
    self:NetworkVar("Int", 1, "Shape", { KeyName = "shape", Edit = { type = "Combo", order = 10, category = "Shape", title = "Shape", values = SHAPE_VALUES } })
    self:NetworkVar("Float", 2, "Size", { KeyName = "size", Edit = { type = "Float", order = 11, category = "Shape", title = "Size", min = 0.25, max = 4 } })
    self:NetworkVar("Float", 3, "Density")
    if SERVER then
        self:NetworkVarNotify("Kind", self.KindChosen)
        self:NetworkVarNotify("Tint", self.Tinted)
        self:NetworkVarNotify("Shape", self.Reshaped)
        self:NetworkVarNotify("Size", self.Reshaped)
        self:NetworkVarNotify("Density", self.Reshaped)
    end
end

function ENT:KeyValue(key, value)
    -- (a map may have one held still where it stands, until the physics gun frees it)
    if key == "frozen" then
        self.frozen = tobool(value)
        return
    end
    self:SetNetworkKeyValue(key, value)
end

function ENT:Takes(which)
    local kind = KINDS[which] or KINDS[1]
    self.taking = true
    self:SetIOR(kind.n)
    self:SetTint(Vector(kind.tint[1], kind.tint[2], kind.tint[3]))
    self:SetDepth(kind.depth)
    self:SetDensity(kind.density)
    self.taking = false
end

-- ---------------------------------------------------------------------------------------------------------------------
-- The body

if SERVER then
    function ENT:Initialize()
        -- (a kind chosen before it is made sets all its values only if nothing set them, as a saved one has them)
        if self:GetIOR() <= 0 then self:Takes(self:GetKind() > 0 and self:GetKind() or 1) end
        if self:GetKind() <= 0 then self:SetKind(1) end
        if self:GetShape() <= 0 then self:SetShape(1) end
        if self:GetSize() <= 0 then self:SetSize(1) end
        self:SetModel("models/hunter/blocks/cube025x025x025.mdl")
        self:DrawShadow(false)
        self:Build()
        local body = self:GetPhysicsObject()
        if self.frozen and IsValid(body) then body:EnableMotion(false) end
        self.ready = true
    end

    function ENT:KindChosen(_, old, new)
        if self.ready and old ~= new then self:Takes(new) end
    end

    -- A colour chosen for it is the one seen through it: light takes it on over as much of it as a line goes through
    -- on the whole (its mean chord), not over the depth its kind had
    function ENT:Tinted(_, old, new)
        if not self.ready or self.taking or old == new then return end
        local it = shaped(self:GetShape(), math.Clamp(self:GetSize(), 0.25, 4))
        self:SetDepth(math.Clamp(it.chord, 1, 2000))
    end

    function ENT:Reshaped(_, old, new)
        if not self.ready or old == new then return end
        -- (told before the value changes)
        timer.Simple(0, function() if IsValid(self) then self:Build() end end)
    end

    function ENT:Build()
        local it = shaped(self:GetShape(), math.Clamp(self:GetSize(), 0.25, 4))
        local old = self:GetPhysicsObject()
        local still = IsValid(old) and not old:IsMotionEnabled()
        local going = IsValid(old) and old:GetVelocity() or Vector()
        self:PhysicsInitConvex(it.hull, "glass")
        self:SetMoveType(MOVETYPE_VPHYSICS)
        self:SetSolid(SOLID_VPHYSICS)
        self:EnableCustomCollisions(true)
        local body = self:GetPhysicsObject()
        if IsValid(body) then
            body:SetMaterial("glass")
            -- (a unit is an inch: 16.387 cm3)
            body:SetMass(math.Clamp(it.volume * 16.387 * self:GetDensity() / 1000, 0.1, 50000))
            if still then
                body:EnableMotion(false)
            else
                body:Wake()
                body:SetVelocity(going)
            end
        end
    end
end

-- ---------------------------------------------------------------------------------------------------------------------
-- How it looks in the game without Specter, and what it tells a renderer

if CLIENT then
    local DIRECTIONS = { Vector(1, 0, 0), Vector(-1, 0, 0), Vector(0, 1, 0), Vector(0, -1, 0), Vector(0, 0, 1), Vector(0, 0, -1) }
    local made_count = 0

    -- One mesh for all of one shape and size, and how many use it
    local meshes = {}

    local function took(key, it, material)
        local had = meshes[key]
        if had then
            had.users = had.users + 1
            return had.mesh
        end
        local verts = {}
        for _, t in ipairs(it.tris) do
            -- (the engine shows a triangle whose corners go clockwise to the eye)
            for _, i in ipairs({ 1, 3, 2 }) do
                local p = t[i]
                verts[#verts + 1] = { pos = p, normal = t[i + 3], u = (p.x + p.z) / 32, v = (p.y - p.z) / 32,
                    color = color_white }
            end
        end
        -- (made for a material of the kind all of them have, so that it has what that needs of each corner)
        local mesh = Mesh(material)
        mesh:BuildFromTriangles(verts)
        meshes[key] = { mesh = mesh, users = 1 }
        return mesh
    end

    local function gave(key)
        local had = meshes[key]
        if not had then return end
        had.users = had.users - 1
        if had.users <= 0 then
            had.mesh:Destroy()
            meshes[key] = nil
        end
    end

    function ENT:Initialize()
        self:Refresh()
    end

    function ENT:Refresh()
        local shape, size = self:GetShape(), math.Clamp(self:GetSize(), 0.25, 4)
        if shape <= 0 then return false end
        if not self.material then
            made_count = made_count + 1
            -- (lit as a model is, by the light about it)
            self.material = CreateMaterial("specter_glass_" .. made_count, "VertexLitGeneric", {
                ["$basetexture"] = "vgui/white",
                ["$model"] = "1",
                ["$translucent"] = "1",
                ["$envmap"] = "env_cubemap",
                ["$surfaceprop"] = "glass",
            })
        end
        local key = shape .. ":" .. size
        if key ~= self.built or not self.mesh then
            local it = shaped(shape, size)
            self:GiveBack()
            self.mesh = took(key, it, self.material)
            self.it, self.built = it, key
            self:SetRenderBounds(it.mins, it.maxs)
            -- (what the eye points at, for the context menu and the tools)
            self:PhysicsInitConvex(it.hull)
            self:EnableCustomCollisions(true)
        end
        local n, tint, depth = self:GetIOR(), self:GetTint(), math.max(self:GetDepth(), 1)
        local looks = string.format("%s %.4f %.3f %.3f %.3f %.1f", key, n, tint.x, tint.y, tint.z, depth)
        if looks ~= self.looks then
            self.looks = looks
            -- (the engine takes both colours below as on the screen's curve, and makes them light before it draws: so
            -- they are given on that curve, and are what is said here once drawn)
            local on = function(x) return math.max(x, 0) ^ (1 / 2.2) end
            local curve = function(v) return Vector(on(v.x), on(v.y), on(v.z)) end
            -- How much its faces mirror at a straight look, as the Fresnel equations give it for this index
            local f0 = ((n - 1) / (n + 1)) ^ 2
            self.material:SetVector("$envmaptint", curve(Vector(f0, f0, f0)))
            -- What light keeps of each colour through it, on its average way through
            local through = self.it.chord / depth
            local kept = Vector(tint.x ^ through, tint.y ^ through, tint.z ^ through)
            -- Drawn over what is behind as `alpha` of `color`, that keeps 1 - alpha + alpha * color of each colour of
            -- it: as much as gets through. (at least a little of it, so it can be seen where nothing else shows it)
            local alpha = math.Clamp(1 - math.min(kept.x, kept.y, kept.z), 0.12, 1)
            local color = Vector(1 - (1 - kept.x) / alpha, 1 - (1 - kept.y) / alpha, 1 - (1 - kept.z) / alpha)
            self.material:SetVector("$color2", curve(color))
            self.material:SetFloat("$alpha", alpha)
        end
        return true
    end

    function ENT:GiveBack()
        if self.built then gave(self.built) end
        self.mesh, self.built = nil, nil
    end

    function ENT:Think()
        -- (the body here only follows the one the server moves)
        local body = self:GetPhysicsObject()
        if IsValid(body) then
            body:SetPos(self:GetPos())
            body:SetAngles(self:GetAngles())
            body:EnableMotion(false)
            body:Sleep()
        end
    end

    function ENT:DrawTranslucent()
        if not self:Refresh() then return end
        local pos = self:GetPos()
        render.SuppressEngineLighting(true)
        render.SetLightingOrigin(pos)
        for i, way in ipairs(DIRECTIONS) do
            local light = render.ComputeLighting(pos, way)
            render.SetModelLighting(i - 1, light.x, light.y, light.z)
        end
        render.SetMaterial(self.material)
        local place = Matrix()
        place:SetTranslation(pos)
        place:SetAngles(self:GetAngles())
        cam.PushModelMatrix(place)
        self.mesh:Draw()
        cam.PopModelMatrix()
        render.SuppressEngineLighting(false)
    end

    function ENT:Draw()
        self:DrawTranslucent()
    end

    function ENT:OnRemove()
        self:GiveBack()
    end
end

-- ---------------------------------------------------------------------------------------------------------------------
-- In the spawn menu: every shape of every kind

for s, shape in ipairs(SHAPES) do
    for k, kind in ipairs(KINDS) do
        list.Set("SpawnableEntities", "specter_glass_" .. shape.id .. "_" .. kind.id, {
            PrintName = kind.name .. " " .. shape.noun,
            ClassName = "specter_glass",
            Category = "Specter glass: " .. shape.plural,
            KeyValues = { kind = tostring(k), shape = tostring(s) },
            NormalOffset = math.max(shape.rest - 12, 0),
        })
    end
end
