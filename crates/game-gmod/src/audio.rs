//! Versioned GMod binary module entry. The Lua C API is public and the
//! callback runs on the game's Lua thread, never on a mixer thread.
mod assets;
use crate::world::UNITS_PER_METER;
pub(crate) use assets::mount;
use audio::flyby::{self, Motion, Substance};
use specter_audio::{self as audio, Cache, Event, Listener, Obstacle, Pose, Source, Surface};
use specter_core::say;
use std::{
    cell::RefCell,
    ffi::{c_char, c_void},
    sync::{
        OnceLock,
        atomic::{
            AtomicBool,
            Ordering::{Acquire, Release},
        },
    },
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

type L = *mut c_void;
struct Api {
    number: unsafe extern "C" fn(L, i32) -> f64,
    string: unsafe extern "C" fn(L, i32, *mut usize) -> *const c_char,
    push: unsafe extern "C" fn(L, f64),
    function: unsafe extern "C" fn(L, unsafe extern "C" fn(L) -> i32, i32),
    load: unsafe extern "C" fn(L, *const c_char, usize, *const c_char) -> i32,
    call: unsafe extern "C" fn(L, i32, i32, i32) -> i32,
    top: unsafe extern "C" fn(L, i32),
}
static API: OnceLock<Api> = OnceLock::new();
static LISTENING: AtomicBool = AtomicBool::new(false);
static LOCAL_SERVER: AtomicBool = AtomicBool::new(false);
#[derive(Default)]
struct State {
    clips: Cache,
    objects: Vec<Obstacle>,
    cached: Vec<Motion>,
    render: Vec<Moving>,
    hulls: Vec<LocalHull>,
    stamp: f64,
    batch: flyby::Batch,
}
type Vec3 = [f32; 3];
fn basis(angles: Vec3) -> [Vec3; 3] {
    let [pitch, yaw, roll] = angles.map(f32::to_radians);
    let (sp, cp) = pitch.sin_cos();
    let (sy, cy) = yaw.sin_cos();
    let (sr, cr) = roll.sin_cos();
    [
        [cp * cy, cp * sy, -sp],
        [sr * sp * cy - cr * sy, sr * sp * sy + cr * cy, sr * cp],
        [cr * sp * cy + sr * sy, cr * sp * sy - sr * cy, cr * cp],
    ]
}
fn transform(origin: Vec3, axes: [Vec3; 3], offset: Vec3) -> Vec3 {
    std::array::from_fn(|i| {
        (origin[i] + axes[0][i] * offset[0] + axes[1][i] * offset[1] + axes[2][i] * offset[2])
            / UNITS_PER_METER
    })
}
#[derive(Default, Copy, Clone)]
struct LocalHull {
    origin: Vec3,
    angles: Vec3,
    offset: Vec3,
}
struct Moving {
    id: usize,
    local: LocalHull,
    world_offset: Vec3,
    order: [usize; 3],
    sent: bool,
    last: f64,
    observed: f64,
}
impl State {
    fn sample(&mut self, time: f64) {
        if time <= self.stamp && time > self.stamp - 0.5 {
            return;
        }
        let dt = (time - self.stamp) as f32;
        self.stamp = time;
        let mut changed = false;
        for (h, obj) in self.hulls.iter_mut().zip(&mut self.objects) {
            let Some((origin, angles)) = crate::live::audio_transform(obj.id) else { continue };
            if origin != h.origin || angles != h.angles {
                let [f, l, u] = basis(angles);
                let previous = obj.center;
                obj.center = transform(origin, [f, l, u], h.offset);
                // Catch the first throw of an already sleeping prop between
                // Lua membership scans. An authoritative body observation
                // wins over this provisional, geometry-only observation.
                if flyby::enabled()
                    && (0.001..0.15).contains(&dt)
                    && self
                        .cached
                        .get(obj.id as usize)
                        .is_some_and(|m| m.generation == 0 || time - m.time > 0.28)
                {
                    let velocity = std::array::from_fn(|j| (obj.center[j] - previous[j]) / dt);
                    let speed2 = velocity.iter().map(|x| x * x).sum::<f32>();
                    if (64.0..22500.).contains(&speed2) {
                        let mut size = obj.half.map(|x| 2. * x);
                        let mut axes = [f, l, u];
                        for (i, j) in [(0, 1), (1, 2), (0, 1)] {
                            if size[i] < size[j] {
                                size.swap(i, j);
                                axes.swap(i, j);
                            }
                        }
                        let substance = match obj.surface {
                            Surface::Metal => Substance::Steel,
                            Surface::Wood => Substance::Wood,
                            Surface::Glass => Substance::Glass,
                            Surface::Plastic => Substance::Plastic,
                            Surface::Fabric => Substance::Fabric,
                            _ => Substance::Unknown,
                        };
                        self.batch.append(Motion {
                            id: obj.id,
                            time,
                            size,
                            axes,
                            substance,
                            pose: Pose { at: obj.center, velocity, wet: false },
                            ..Default::default()
                        });
                    }
                }
                obj.axes = [f, l.map(|v| -v), u];
                h.origin = origin;
                h.angles = angles;
                changed = true;
            }
        }
        if changed {
            let _ = audio::submit(Event::Objects(self.objects.clone()));
        }
        if !flyby::enabled() {
            self.render.clear();
            return;
        }
        for r in &mut self.render {
            let Some((origin, angles)) = crate::live::audio_transform(r.id as i32) else {
                continue;
            };
            r.observed = time;
            let moved = origin != r.local.origin || angles != r.local.angles;
            if moved || r.sent {
                let m = &mut self.cached[r.id];
                if angles != r.local.angles {
                    let axes = basis(angles);
                    r.world_offset = transform([0.; 3], axes, r.local.offset);
                    m.axes = r.order.map(|i| axes[i]);
                }
                m.pose.at =
                    std::array::from_fn(|i| origin[i] / UNITS_PER_METER + r.world_offset[i]);
                m.time = time;
                m.angular = [0.; 3];
                m.pose.velocity = [0.; 3];
                self.batch.append(*m);
                r.local.origin = origin;
                r.local.angles = angles;
                r.sent = moved;
                r.last = time;
            }
        }
        self.batch.flush();
    }
}
thread_local! { static STATE:RefCell<State>=RefCell::new(State::default()); }
fn api() -> Option<Api> {
    // SAFETY: resolve only the public Lua 5.1 C ABI, all or nothing.
    unsafe {
        let dll = GetModuleHandleA(c"lua_shared.dll".as_ptr().cast());
        if dll.is_null() {
            return None;
        }
        macro_rules! get {
            ($name:expr) => {
                std::mem::transmute(GetProcAddress(dll, $name.as_ptr().cast())?)
            };
        }
        Some(Api {
            number: get!(c"lua_tonumber"),
            string: get!(c"lua_tolstring"),
            push: get!(c"lua_pushnumber"),
            function: get!(c"lua_pushcclosure"),
            load: get!(c"luaL_loadbuffer"),
            call: get!(c"lua_pcall"),
            top: get!(c"lua_settop"),
        })
    }
}
/// # Safety
/// Called only at module load with a live client or singleplayer server state.
pub unsafe fn open(l: L) -> i32 {
    let Some(api) = api() else {
        say!("audio: no Lua API");
        return 0;
    };
    let _ = API.set(api);
    let api = API.get().unwrap();
    let code =
        concat!(include_str!("audio/motion.lua"), "\n", include_str!("audio.lua")).as_bytes();
    audio::start();
    // SAFETY: load a fixed local script as a protected chunk with one argument.
    unsafe {
        let mut err =
            (api.load)(l, code.as_ptr().cast(), code.len(), c"@specter/audio.lua".as_ptr());
        if err == 0 {
            (api.function)(l, receive, 0);
            err = (api.call)(l, 1, 0, 0);
        }
        if err != 0 {
            let mut size = 0;
            let ptr = (api.string)(l, -1, &mut size);
            if !ptr.is_null() {
                say!(
                    "audio: adapter script {}",
                    String::from_utf8_lossy(std::slice::from_raw_parts(ptr.cast(), size))
                )
            }
            (api.top)(l, -2);
        }
    }
    0
}

unsafe extern "C" fn receive(l: L) -> i32 {
    let api = API.get().unwrap();
    let result = std::panic::catch_unwind(|| {
        // SAFETY: Lua owns arguments until the call returns. No Lua object
        // or string pointer leaves the call.
        let num = |i| {
            let x = unsafe { (api.number)(l, i) } as f32;
            if x.is_finite() { x.clamp(-1e7, 1e7) } else { 0. }
        };
        let triple = |i| [num(i), num(i + 1), num(i + 2)];
        let pos = |i| triple(i).map(|v| v / UNITS_PER_METER);
        let pose = |i| Pose {
            at: pos(i),
            velocity: pos(i + 3).map(|v| v.clamp(-165., 165.)),
            wet: num(i + 6) > 0.,
        };
        let bytes = |i| {
            let mut n = 0;
            let p = unsafe { (api.string)(l, i, &mut n) };
            if p.is_null() {
                &[][..]
            } else {
                unsafe { std::slice::from_raw_parts(p.cast::<u8>(), n) }
            }
        };
        let cmd = num(1) as i32;
        let send = |e| i32::from(audio::submit(e));
        match cmd {
            0 => i32::from(audio::ready()),
            1 => {
                let accepted = send(Event::Ears(Listener {
                    id: num(18) as i32,
                    pose: pose(2),
                    right: triple(9),
                    forward: triple(12),
                    volume: num(15).clamp(0., 1.),
                    paused: num(16) > 0.,
                }));
                LISTENING.store(accepted == 1 && num(16) == 0., Release);
                if accepted == 1 && num(16) == 0. {
                    STATE.with(|st| st.borrow_mut().sample(unsafe { (api.number)(l, 17) }));
                }
                accepted
            }
            2 => {
                if !audio::ready() {
                    return 0;
                }
                let name = bytes(2);
                if name.len() > 512 {
                    return 0;
                }
                let asset = name.iter().fold(0xcbf29ce484222325u64, |h, &v| {
                    (h ^ v as u64).wrapping_mul(0x100000001b3)
                });
                let (id, channel, flags) = (num(3) as i32, num(4) as i32, num(5) as u32);
                let volume = num(6).clamp(0., 1.);
                let pitch = if num(7) > 0. { (num(7) * 0.01).clamp(0.01, 2.55) } else { 1. };
                if flags & 39 != 0 {
                    send(Event::Change {
                        id,
                        channel: if flags & 32 != 0 { 0 } else { channel },
                        asset: if flags & 544 != 0 || name.is_empty() { 0 } else { asset },
                        stop: flags & 36 != 0,
                        loops_only: flags & 32 != 0,
                        volume: (flags & 1 != 0).then_some(volume),
                        pitch: (flags & 2 != 0).then_some(pitch),
                    });
                    return 0; // Other native voices on this channel can still need it.
                }
                STATE.with(|st| {
                    let mut st = st.borrow_mut();
                    let Some(clip) = assets::find(&mut st.clips, asset, name) else {
                        return 0;
                    };
                    // A world loop has no entity removal or reliable stop
                    // notification. Its owner keeps transport on the render path.
                    if clip.repeats() && id <= 0 {
                        return 0;
                    }
                    send(Event::Play(Source {
                        id,
                        channel,
                        asset,
                        volume,
                        pitch,
                        offset: num(8),
                        follows: num(9) != 0.,
                        submerged_ambience: num(10) != 0. && clip.repeats(),
                        pose: pose(11),
                        clip,
                    }))
                })
            }
            3 => send(Event::Move { id: num(2) as i32, independent: num(3) != 0., pose: pose(4) }),
            4 => STATE.with(|st| {
                let mut st = st.borrow_mut();
                let slot = (num(19) as usize).wrapping_sub(1);
                if slot > st.objects.len() || slot >= 128 {
                    return 0;
                }
                let surface = std::str::from_utf8(bytes(18))
                    .ok()
                    .and_then(Surface::from_property)
                    .unwrap_or(Surface::Stone);
                let hull = Obstacle {
                    id: num(2) as i32,
                    center: pos(3),
                    half: pos(6),
                    axes: [triple(9), triple(12), triple(15)],
                    surface,
                };
                let local =
                    LocalHull { offset: triple(20), origin: triple(23), angles: triple(26) };
                if slot == st.hulls.len() {
                    st.hulls.push(local);
                } else {
                    st.hulls[slot] = local;
                }
                if slot == st.objects.len() {
                    st.objects.push(hull);
                } else {
                    st.objects[slot] = hull;
                }
                1
            }),
            5 => STATE.with(|st| {
                let mut st = st.borrow_mut();
                st.objects.truncate(num(2) as usize);
                st.hulls.truncate(num(2) as usize);
                send(Event::Objects(st.objects.clone()))
            }),
            6 => {
                LISTENING.store(false, Release);
                send(Event::Reset)
            }
            12 => i32::from(audio::ready() && LISTENING.load(Acquire)),
            13 => {
                if num(2) > 0. {
                    LOCAL_SERVER.store(true, Release);
                    say!("audio: local server adapter installed");
                } else {
                    LISTENING.store(false, Release);
                    send(Event::Reset);
                    STATE.with(|s| {
                        *s.borrow_mut() = State {
                            cached: vec![Motion::default(); 4096],
                            batch: flyby::Batch::new(),
                            render: Vec::with_capacity(flyby::LIMIT),
                            hulls: Vec::with_capacity(128),
                            objects: Vec::with_capacity(128),
                            ..State::default()
                        }
                    });
                    say!("audio: client adapter installed");
                }
                1
            }
            14 => i32::from(
                flyby::enabled()
                    && LISTENING.load(Acquire)
                    && (num(2) == 0. || !LOCAL_SERVER.load(Acquire)),
            ),
            15 => {
                let mut size = pos(12);
                let mut axes = basis(triple(15));
                let mut angular = [0.; 3];
                for (axis, w) in axes.iter().zip(triple(18)) {
                    for j in 0..3 {
                        angular[j] += axis[j] * w.to_radians();
                    }
                }
                let mut order = [0, 1, 2];
                for (i, j) in [(0, 1), (1, 2), (0, 1)] {
                    if size[i] < size[j] {
                        size.swap(i, j);
                        order.swap(i, j);
                        axes.swap(i, j);
                    }
                }
                let substance = match num(21) as u8 {
                    1 => Substance::Steel,
                    2 => Substance::Wood,
                    3 => Substance::Glass,
                    4 => Substance::Fabric,
                    5 => Substance::Plastic,
                    6 => Substance::Aluminium,
                    7 => Substance::Concrete,
                    8 => Substance::Rubber,
                    9 => Substance::Leather,
                    10 => Substance::Fibre,
                    11 => Substance::Flesh,
                    _ => Substance::Unknown,
                };
                let m = Motion {
                    id: num(2) as i32,
                    generation: (num(3) as u32).max(1),
                    time: unsafe { (api.number)(l, 4) },
                    pose: Pose { at: pos(5), velocity: pos(8), wet: num(11) > 0. },
                    size,
                    axes,
                    angular,
                    substance,
                    fill: num(22),
                    blades: num(23) as u8,
                    taper: num(24),
                    bend: num(25),
                    carrier: (num(30) != 0.).then(|| pos(31)),
                };
                let native = STATE.with(|s| {
                    let mut state = s.borrow_mut();
                    let id = m.id as usize;
                    let Some(slot) = state.cached.get_mut(id) else {
                        return false;
                    };
                    let was_native = slot.generation == m.generation && slot.id == m.id;
                    *slot = m;
                    if num(26) == 0. {
                        if was_native {
                            state.render.retain(|r| r.id != id);
                        }
                        return false;
                    }
                    let now = state.stamp;
                    let angles = triple(15);
                    let offset = triple(27);
                    let world_offset = transform([0.; 3], basis(angles), offset);
                    if let Some(r) = state.render.iter_mut().find(|r| r.id == id) {
                        if was_native && now - r.observed < 0.24 && now - r.last < 0.65 {
                            r.order = order;
                            r.local.angles = angles;
                            r.local.offset = offset;
                            r.world_offset = world_offset;
                            return true;
                        }
                        state.render.retain(|r| r.id != id);
                        return false;
                    }
                    if state.render.len() >= flyby::LIMIT || now <= 0. {
                        return false;
                    }
                    state.render.push(Moving {
                        id,
                        local: LocalHull { offset, angles, ..Default::default() },
                        world_offset,
                        order,
                        sent: true,
                        last: now,
                        observed: now,
                    });
                    true
                });
                if native {
                    2
                } else {
                    flyby::observe(m);
                    1
                }
            }
            16 => {
                let id = num(2) as i32;
                STATE.with(|st| st.borrow_mut().render.retain(|r| r.id != id as usize));
                send(Event::Gone(id))
            }
            // A pure translation can reuse the previous local basis,
            // collision dimensions and surface until the next refresh.
            17 => STATE.with(|s| {
                let id = num(2) as usize;
                if let Some(mut m) = s.borrow().cached.get(id).copied()
                    && m.generation == (num(3) as u32).max(1)
                    && m.id as usize == id
                {
                    m.time = unsafe { (api.number)(l, 4) };
                    m.pose.at = pos(5);
                    m.pose.velocity = [0.; 3];
                    m.pose.wet = num(8) > 0.;
                    m.angular = [0.; 3];
                    flyby::observe(m);
                    1
                } else {
                    0
                }
            }),
            8 => i32::from(audio::active(num(2) as i32)),
            9 => {
                audio::listener_cost(num(2).clamp(0., 1.) as f64, num(3) == 0., num(3) == 2.);
                1
            }
            11 => {
                audio::event_cost(num(2).clamp(0., 1.) as f64, num(3) > 0.);
                1
            }
            7 => send(Event::Change {
                id: num(2) as i32,
                channel: 0,
                asset: 0,
                volume: None,
                pitch: None,
                stop: true,
                loops_only: false,
            }),
            _ => 0,
        }
    })
    .unwrap_or(0);
    // SAFETY: one numeric result for the fixed local callback.
    unsafe { (api.push)(l, result as f64) };
    1
}
