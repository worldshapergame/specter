//! How light goes through clear things and comes back from metals, by what was measured of real ones at the eight
//! wavelengths: how much each slows light (its index), how much it takes on the way, and what a smooth face between two
//! of them gives back (Fresnel). Nothing here is shaped to look nice; every number is a measurement, or follows from one.
//! Air is taken to slow light not at all (it does by 3 parts in 10 000, which no eye sees).

use crate::spectral::{self, Bands, brightness, color};

/// Something light goes through.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clear {
    /// How many times slower than in empty space light goes in it.
    pub n: Bands,
    /// How much of the light it takes over a metre, as e to the power of minus this.
    pub takes: Bands,
}

/// A metal: light gets into it hardly at all, and how much comes back follows from these two.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metal {
    pub n: Bands,
    /// How quickly light dies in it.
    pub k: Bands,
}

// From tools/spectral/optics.py: what was measured, at the eight wavelengths. Where each comes from is written there.
// As measured, not as in handbooks: Daimon's water is 3.5 parts in 10 000 above IAPWS's 1.33299 at 589.3 nm, Peter's
// diamond 2.4 below the usual 2.4175 (tests::indices_are_those_measured).
pub const WATER: Clear = Clear {
    n: [1.34201, 1.34050, 1.33876, 1.33677, 1.33497, 1.33344, 1.33245, 1.33142],
    takes: [0.0390, 0.0281, 0.0204, 0.0236, 0.0509, 0.1191, 0.2849, 0.3657],
};
pub const ICE: Clear = Clear {
    n: [1.31790, 1.31651, 1.31489, 1.31298, 1.31130, 1.30981, 1.30880, 1.30780],
    takes: [9.0640e-04, 0.0016, 0.0041, 0.0150, 0.0445, 0.0995, 0.1739, 0.3161],
};
pub const WINDOW: Clear = Clear {
    n: [1.53518, 1.53314, 1.53076, 1.52802, 1.52553, 1.52343, 1.52209, 1.52072],
    takes: [6.7854, 6.7817, 4.5542, 3.7469, 4.7231, 8.2343, 12.1043, 17.3416],
};
pub const CROWN: Clear = Clear {
    n: [1.52867, 1.52657, 1.52414, 1.52138, 1.51891, 1.51684, 1.51554, 1.51421],
    takes: [0.2810, 0.3195, 0.2771, 0.2397, 0.1653, 0.2065, 0.2407, 0.2407],
};
pub const SILICA: Clear = Clear {
    n: [1.46833, 1.46660, 1.46459, 1.46230, 1.46023, 1.45850, 1.45740, 1.45627],
    takes: [0.0; 8],
};
pub const ACRYLIC: Clear = Clear {
    n: [1.50464, 1.50211, 1.49920, 1.49593, 1.49303, 1.49067, 1.48921, 1.48775],
    takes: [0.0; 8],
};
pub const POLYCARBONATE: Clear = Clear {
    n: [1.61730, 1.61130, 1.60447, 1.59688, 1.59024, 1.58488, 1.58158, 1.57833],
    takes: [0.0; 8],
};
pub const QUARTZ: Clear = Clear {
    n: [1.55567, 1.55367, 1.55135, 1.54871, 1.54632, 1.54432, 1.54305, 1.54174],
    takes: [0.0; 8],
};
pub const SAPPHIRE: Clear = Clear {
    n: [1.78371, 1.78097, 1.77781, 1.77420, 1.77095, 1.76823, 1.76650, 1.76473],
    takes: [0.0; 8],
};
pub const DIAMOND: Clear = Clear {
    n: [2.45671, 2.44957, 2.44140, 2.43225, 2.42419, 2.41763, 2.41358, 2.40956],
    takes: [0.0; 8],
};
/// Titania laid down as a thin film (Siefke and others 2016), as in coatings. What it takes counts only over metres; over
/// the fraction of a micrometre a coat is, it takes less than a thousandth even of the bluest.
pub const TITANIA: Clear = Clear {
    n: [2.62453, 2.57695, 2.52855, 2.48016, 2.44150, 2.41226, 2.39507, 2.37857],
    takes: [4577.627, 998.4312, 154.3738, 15.8978, 1.7584, 0.2447, 0.0653, 0.0150],
};
pub const SILVER: Metal = Metal {
    n: [0.0476, 0.0400, 0.0461, 0.0500, 0.0578, 0.0513, 0.0593, 0.0499],
    k: [2.3193, 2.5225, 2.7854, 3.1343, 3.5266, 3.8941, 4.1759, 4.4868],
};
pub const GOLD: Metal = Metal {
    n: [1.4576, 1.4277, 1.3370, 0.9627, 0.4718, 0.2799, 0.2048, 0.1399],
    k: [1.9556, 1.9371, 1.8738, 1.8763, 2.3673, 2.9119, 3.3021, 3.7013],
};
pub const COPPER: Metal = Metal {
    n: [1.2727, 1.2468, 1.2461, 1.2126, 1.0552, 0.6493, 0.2940, 0.2199],
    k: [2.2305, 2.3339, 2.4495, 2.5720, 2.5838, 2.7629, 3.2427, 3.7518],
};
pub const ALUMINIUM: Metal = Metal {
    n: [0.5337, 0.5909, 0.6807, 0.8144, 0.9834, 1.1921, 1.3664, 1.6270],
    k: [5.0517, 5.2935, 5.6134, 6.0496, 6.5351, 7.0301, 7.4059, 7.8031],
};
pub const IRON: Metal = Metal {
    n: [2.3825, 2.5130, 2.6400, 2.7616, 2.9291, 2.9323, 2.8829, 2.9187],
    k: [2.6649, 2.7279, 2.8011, 2.8854, 2.9253, 2.9976, 3.0535, 3.1020],
};
pub const CHROME: Metal = Metal {
    n: [2.1075, 2.2320, 2.4425, 2.7842, 3.1243, 3.2136, 3.1643, 3.0891],
    k: [2.9571, 3.0697, 3.2021, 3.3054, 3.3300, 3.3000, 3.3028, 3.3411],
};
pub const TITANIUM: Metal = Metal {
    n: [2.1575, 2.2280, 2.3013, 2.3744, 2.5168, 2.6090, 2.6764, 2.7622],
    k: [2.9875, 3.0190, 3.0774, 3.2095, 3.3994, 3.5977, 3.7284, 3.8426],
};
pub const BRASS: Metal = Metal {
    n: [1.3638, 1.2171, 0.9611, 0.6837, 0.5435, 0.4628, 0.4490, 0.4450],
    k: [1.7880, 1.7931, 1.9086, 2.2553, 2.6919, 3.1236, 3.4340, 3.7780],
};

/// What a smooth face between two clear things gives back of light that comes to it at `upright`, the cosine of its angle
/// to the face's normal; `eta` is how many times slower light is on the far side than on its own. Light swinging along
/// the face and across it come back differently: both are given, then the cosine of the way on beyond the face. Light
/// that cannot get out comes back whole, and the way on is 0 (total reflection).
pub fn faces(upright: f32, eta: f32) -> ([f32; 2], f32) {
    let c = upright.clamp(0.0, 1.0);
    let sideways = (1.0 - c * c) / (eta * eta);
    if sideways >= 1.0 {
        return ([1.0; 2], 0.0);
    }
    let on = (1.0 - sideways).sqrt();
    let along = (c - eta * on) / (c + eta * on);
    let across = (eta * c - on) / (eta * c + on);
    ([along * along, across * across], on)
}

/// What a smooth face between two clear things gives back of light that swings every way, as sunlight and lamplight do.
pub fn dielectric(upright: f32, eta: f32) -> f32 {
    let ([along, across], _) = faces(upright, eta);
    0.5 * (along + across)
}

/// What a smooth metal gives back of light that swings every way, coming from air at `upright` (the cosine of its angle
/// to the normal), with that wavelength's n and k. With k 0 it is the same as `dielectric`.
pub fn conductor(upright: f32, n: f32, k: f32) -> f32 {
    let c = upright.clamp(0.0, 1.0);
    let (c2, s2) = (c * c, 1.0 - c * c);
    let first = n * n - k * k - s2;
    let both = (first * first + 4.0 * n * n * k * k).sqrt();
    let a = (0.5 * (both + first)).max(0.0).sqrt();
    let (top, side) = (both + c2, 2.0 * a * c);
    let along = (top - side) / (top + side);
    let (top, side) = (c2 * both + s2 * s2, side * s2);
    let across = along * (top - side) / (top + side);
    0.5 * (along + across)
}

/// One layer of a coat thinner than light's waves: how many times slower light is in it, and how thick it is in
/// nanometres. What each face of the coat gives back meets the rest again and adds to it or cancels it, by how far behind
/// it is in its wave, and so by wavelength: the colours of soap bubbles, of oil on water, of anodised titanium and of
/// dichroic glass. A layer is taken to take nothing on the way (see [`TITANIA`]).
pub type Layer = (f32, f32);

/// What a smooth face under a coat of `layers` (from the air down) gives back of light that swings every way, coming from
/// air at `upright` (the cosine of its angle to the normal), at `wavelength` nanometres. `under`: the n and k of what the
/// coat lies on, k 0 for a clear thing. By Abeles's matrices (Born and Wolf, Principles of Optics, 1.6; Macleod,
/// Thin-Film Optical Filters, 2.2), for light swinging along the faces and across them. With no layers it is
/// [`dielectric`] or [`conductor`].
pub fn coated(upright: f32, layers: &[Layer], under: (f32, f32), wavelength: f32) -> f32 {
    let c = f64::from(upright.clamp(1e-6, 1.0));
    let sine2 = Wave(1.0 - c * c, 0.0);
    // (how a layer of index `n` leans light coming from air at this angle: the cosine of its way in it)
    let leaning = |n: Wave| (Wave(1.0, 0.0) - sine2 / (n * n)).root();
    let below = Wave(f64::from(under.0), -f64::from(under.1));
    let below_cos = leaning(below);
    let mut given = 0.0;
    for along in [true, false] {
        // (each medium's admittance: how much of a wave's push goes on as its pull, for each way of swinging)
        let admits = |n: Wave, cos: Wave| if along { n * cos } else { n / cos };
        let mut matrix = [[Wave(1.0, 0.0), Wave(0.0, 0.0)], [Wave(0.0, 0.0), Wave(1.0, 0.0)]];
        for &(n, thick) in layers {
            let n = Wave(f64::from(n), 0.0);
            let cos = leaning(n);
            let admit = admits(n, cos);
            let phase = n
                * cos
                * Wave(std::f64::consts::TAU * f64::from(thick) / f64::from(wavelength), 0.0);
            let (on, side) = (phase.cos(), phase.sin());
            let layer = [[on, Wave(0.0, 1.0) * side / admit], [Wave(0.0, 1.0) * admit * side, on]];
            matrix = std::array::from_fn(|i| {
                std::array::from_fn(|j| matrix[i][0] * layer[0][j] + matrix[i][1] * layer[1][j])
            });
        }
        let last = admits(below, below_cos);
        let b = matrix[0][0] + matrix[0][1] * last;
        let d = matrix[1][0] + matrix[1][1] * last;
        let first = admits(Wave(1.0, 0.0), Wave(c, 0.0));
        let back = (first * b - d) / (first * b + d);
        given += 0.5 * (back.0 * back.0 + back.1 * back.1);
    }
    given as f32
}

/// A complex number, for waves: how far along and how far behind.
#[derive(Debug, Clone, Copy)]
struct Wave(f64, f64);

impl std::ops::Add for Wave {
    type Output = Wave;
    fn add(self, other: Wave) -> Wave {
        Wave(self.0 + other.0, self.1 + other.1)
    }
}

impl std::ops::Sub for Wave {
    type Output = Wave;
    fn sub(self, other: Wave) -> Wave {
        Wave(self.0 - other.0, self.1 - other.1)
    }
}

impl std::ops::Mul for Wave {
    type Output = Wave;
    fn mul(self, other: Wave) -> Wave {
        Wave(self.0 * other.0 - self.1 * other.1, self.0 * other.1 + self.1 * other.0)
    }
}

impl std::ops::Div for Wave {
    type Output = Wave;
    fn div(self, other: Wave) -> Wave {
        let size = other.0 * other.0 + other.1 * other.1;
        Wave(
            (self.0 * other.0 + self.1 * other.1) / size,
            (self.1 * other.0 - self.0 * other.1) / size,
        )
    }
}

impl Wave {
    /// The root whose real part is not below 0 (in a metal, the wave dies on the way in).
    fn root(self) -> Wave {
        let size = self.0.hypot(self.1);
        let real = (0.5 * (size + self.0)).max(0.0).sqrt();
        let imaginary = (0.5 * (size - self.0)).max(0.0).sqrt();
        Wave(real, if self.1 < 0.0 { -imaginary } else { imaginary })
    }

    fn cos(self) -> Wave {
        Wave(self.0.cos() * self.1.cosh(), -self.0.sin() * self.1.sinh())
    }

    fn sin(self) -> Wave {
        Wave(self.0.sin() * self.1.cosh(), self.0.cos() * self.1.sinh())
    }
}

/// The way light goes on beyond a face: `way` comes in towards it, `normal` faces where it comes from, and `eta` is as for
/// `faces`. None when it cannot get out and all of it comes back.
pub fn bend(way: [f32; 3], normal: [f32; 3], eta: f32) -> Option<[f32; 3]> {
    let upright = -(way[0] * normal[0] + way[1] * normal[1] + way[2] * normal[2]);
    let sideways = (1.0 - upright * upright) / (eta * eta);
    if sideways >= 1.0 {
        return None;
    }
    let toward = upright / eta - (1.0 - sideways).sqrt();
    Some(std::array::from_fn(|i| way[i] / eta + toward * normal[i]))
}

/// How much more than pure water some water takes of light over each unit of length, of every wavelength alike, where
/// half of daylight's brightness gets `half` units deep in it and a metre is so many units. Nothing in it makes it
/// clearer than pure water: where that alone lets less than half get so deep, nothing more is in it. `half` 0: pure
/// water.
pub fn dissolved(half: f32, units_per_meter: f32) -> f32 {
    if half <= 0.0 {
        return 0.0;
    }
    let per = 1.0 / units_per_meter.max(1e-6);
    let left = brightness(color(&WATER.takes.map(|takes| (-takes * per * half).exp())));
    ((2.0 * left).max(1e-30).ln() / half).max(0.0)
}

/// Of what the particles in natural waters scatter, how much goes back the way it came: the mean of Petzold's measurements
/// (1972), as Mobley gives it (Light and Water, 1994, table 3.10). The rest goes on nearly the way it went.
pub const WATER_BACKSCATTERS: f32 = 0.0183;

/// Of light falling evenly on deep water, how much comes back up out of its depths, at each wavelength. What is dissolved
/// in it takes `more` of every wavelength over each unit of length (as [`dissolved`] says), and of that scatters as much
/// as `deep` says: the colour the water fogs to, read as what is left of white light where only scattering is. Pure water
/// only takes, as measured; of what is scattered, [`WATER_BACKSCATTERS`] goes back. Light going down and light going up,
/// each taking from the other what goes back (Kubelka and Munk, 1931): where nothing is taken all comes back, and where
/// far more is taken than goes back, about half of what goes back for what is taken.
pub fn gives_back(more: f32, deep: [f32; 3], units_per_meter: f32) -> Bands {
    let per = 1.0 / units_per_meter.max(1e-6);
    let scatters = spectral::surface(deep);
    std::array::from_fn(|band| {
        let back = WATER_BACKSCATTERS * more * scatters[band];
        let takes = WATER.takes[band] * per + more * (1.0 - scatters[band]).max(0.0);
        back / (back + takes + (takes * (takes + 2.0 * back)).sqrt()).max(1e-30)
    })
}

/// What a clear solid takes of light of each wavelength over each unit of length, where what the game shows of it is
/// `through` (as light) and a straight line crossing it goes `chord` units inside it on the whole: enough that that is
/// what gets through so far, and never less than crown glass takes, which is what it is taken to be where nothing says
/// more. (Not window glass: the iron in that turns a hand's breadth of it deep green, where the game shows it clear)
pub fn solid_takes(through: [f32; 3], chord: f32, units_per_meter: f32) -> Bands {
    let kept = spectral::surface(through);
    let per = 1.0 / units_per_meter.max(1e-6);
    std::array::from_fn(|band| {
        (-kept[band].max(1e-4).ln() / chord.max(1e-6)).max(CROWN.takes[band] * per)
    })
}

/// How many times slower light is at each wavelength in a clear solid that slows it `eta` times at 542.5 nm (the
/// wavelength the eye finds most): where nothing says more, its colours part as window glass's do, as much more or less
/// as it slows light more or less. (shaders/optics.slang's solidIndex)
pub fn dispersed(eta: f32) -> Bands {
    let middle = WINDOW.n[4] - 1.0;
    WINDOW.n.map(|n| 1.0 + (eta - 1.0) * ((n - 1.0) / middle))
}

/// From how steep inside something light must leave it for none to be held back (as the angle from its face's normal):
/// beyond, all of it comes back in.
pub fn critical(n: f32) -> f32 {
    (1.0 / n).asin()
}

/// How many times slower light is in a clear thing that gives back `straight` of light falling straight on it from air.
pub fn index_of(straight: f32) -> f32 {
    let root = straight.clamp(0.0, 1.0).sqrt().min(0.9999);
    (1.0 + root) / (1.0 - root)
}

/// What gives back `straight` of light falling straight on it gives back at `upright`, by Schlick's curve (1994).
pub fn schlick(upright: f32, straight: f32) -> f32 {
    straight + (1.0 - straight) * (1.0 - upright.clamp(0.0, 1.0)).powi(5)
}

/// The cosine at which Hoffman's term is most: about 82 degrees from straight.
pub const BENT: f32 = 1.0 / 7.0;

/// Hoffman's term ("Generalization of Adobe's Fresnel model", 2023) at `upright`: 1 where it is most, at [`BENT`].
pub fn hoffman_term(upright: f32) -> f32 {
    let c = upright.clamp(0.0, 1.0);
    c * (1.0 - c).powi(6) / (BENT * (1.0 - BENT).powi(6))
}

/// Schlick's curve less Hoffman's term, where it gives back `drop` times `straight` less than Schlick's curve at
/// [`BENT`]. Close to what metals do: within 3 parts in 100 for those measured.
pub fn hoffman(upright: f32, straight: f32, drop: f32) -> f32 {
    let c = upright.clamp(0.0, 1.0);
    (schlick(c, straight) - drop * straight * hoffman_term(c)).clamp(0.0, 1.0)
}

/// The other curve that [`fitted`] adds to Schlick's, at `upright`.
pub fn besides(upright: f32) -> f32 {
    let c = upright.clamp(0.0, 1.0);
    c * (1.0 - c).powi(3)
}

/// For [`fitted`], made by tools/spectral/fresnel.py: how much of Hoffman's term and of [`besides`] a clear thing adds
/// to Schlick's curve, each as a cubic of the square root of what it gives back straight (highest power first), fitted
/// between these two roots.
pub const FIT_HOFFMAN: [f32; 4] = [1.2604402, -2.4040767, 0.90295152, -0.16723004];
pub const FIT_BESIDES: [f32; 4] = [13.162666, -18.852907, 7.9199964, -0.45414694];
pub const FIT_FROM: f32 = 0.132_287_57;
pub const FIT_TO: f32 = 0.5;

/// What the clear thing gives back of light falling straight on it that gives back least of all solids and fluids: ice.
/// What is said to give back less is taken for many small things with gaps in between, as grass, which hide the
/// flattest light among them.
pub const LEAST: f32 = 0.0175;

/// How much of Hoffman's term and of [`besides`] [`fitted`] adds for a clear thing that gives back `straight` of light
/// falling straight on it. Beyond what was fitted, as at its ends; and from there less and less towards a perfect
/// mirror, which gives back all at every angle.
pub fn fitted_parts(straight: f32) -> [f32; 2] {
    let root = straight.clamp(0.0, 1.0).sqrt();
    let at = root.clamp(FIT_FROM, FIT_TO);
    let fade = ((1.0 - root) / (1.0 - FIT_TO)).min(1.0);
    [FIT_HOFFMAN, FIT_BESIDES].map(|k| fade * (((k[0] * at + k[1]) * at + k[2]) * at + k[3]))
}

/// What a clear thing that gives back `straight` of light falling straight on it gives back at `upright`, as the card
/// has it: Schlick's curve, Hoffman's term and [`besides`], each so much, which the card can sum over the tiny mirrors
/// of a rough surface once for all clear things. Exact straight on and grazing; at any angle within 2 parts in 100 of
/// [`dielectric`] for water, glasses, acrylic, sapphire and diamond, and 2.1 for ice. What gives back less than any
/// solid or fluid (ice, 1.75%) gives back less of the flattest light too, as the card has it.
pub fn fitted(upright: f32, straight: f32) -> f32 {
    let c = upright.clamp(0.0, 1.0);
    let [h, o] = fitted_parts(straight);
    let more = (1.0 - c).powi(5);
    let flattest = (straight / LEAST).min(1.0);
    straight * (1.0 - more) + flattest * (more + h * hoffman_term(c) + o * besides(c))
}

impl Clear {
    /// What gets through `metres` of it.
    pub fn through(&self, metres: f32) -> Bands {
        self.takes.map(|takes| (-takes * metres).exp())
    }

    /// What a pane of it `metres` thick, with air on both sides and faces that are flat and smooth and parallel, gives
    /// back and lets through of light falling at `upright`. Light goes back and forth between the faces any number of times;
    /// each swing of light is followed on its own, as their parts at the faces differ.
    pub fn pane(&self, upright: f32, metres: f32) -> (Bands, Bands) {
        let mut back = [0.0; 8];
        let mut through = [0.0; 8];
        for band in 0..8 {
            let (parts, on) = faces(upright, self.n[band]);
            let kept = (-self.takes[band] * metres / on.max(1e-6)).exp();
            for part in parts {
                // (grazing, the first face gives all back)
                let between = (1.0 - part * part * kept * kept).max(1e-12);
                back[band] += 0.5 * (part + (1.0 - part).powi(2) * part * kept * kept / between);
                through[band] += 0.5 * (1.0 - part).powi(2) * kept / between;
            }
        }
        (back, through)
    }
}

impl Metal {
    /// What it gives back of light coming at `upright`.
    pub fn back(&self, upright: f32) -> Bands {
        std::array::from_fn(|band| conductor(upright, self.n[band], self.k[band]))
    }

    /// For [`hoffman`]: how much less than Schlick's curve it gives back at [`BENT`], for each part it gives back
    /// straight.
    pub fn drop(&self) -> Bands {
        let (straight, bent) = (self.back(1.0), self.back(BENT));
        std::array::from_fn(|band| (schlick(BENT, straight[band]) - bent[band]) / straight[band])
    }

    /// The metal that gives back `straight` of light falling straight on it, with the tint of its edges `edge`, each of each
    /// band between 0 and 1: n is between the least and the most it can be for that (Gulbrandsen, "Artist friendly metallic
    /// Fresnel", 2014). For metals no one measured.
    pub fn looking(straight: Bands, edge: Bands) -> Metal {
        let mut metal = Metal { n: [0.0; 8], k: [0.0; 8] };
        for band in 0..8 {
            let r = straight[band].clamp(0.0, 0.9999);
            let g = edge[band].clamp(0.0, 1.0);
            let root = r.sqrt();
            let n = g * (1.0 - r) / (1.0 + r) + (1.0 - g) * (1.0 + root) / (1.0 - root);
            let k2 = (r * (n + 1.0).powi(2) - (n - 1.0).powi(2)) / (1.0 - r);
            metal.n[band] = n;
            metal.k[band] = k2.max(0.0).sqrt();
        }
        metal
    }

    /// The other way: what it gives back of light falling straight on it, and the tint of its edges.
    pub fn look(&self) -> (Bands, Bands) {
        let straight = self.back(1.0);
        let edge = std::array::from_fn(|band| {
            let (r, n) = (straight[band], self.n[band]);
            let root = r.sqrt();
            let (least, most) = ((1.0 - r) / (1.0 + r), (1.0 + root) / (1.0 - root));
            (most - n) / (most - least)
        });
        (straight, edge)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spectral::WAVELENGTHS;

    const CLEAR: [(&str, Clear); 10] = [
        ("water", WATER),
        ("ice", ICE),
        ("window", WINDOW),
        ("crown", CROWN),
        ("silica", SILICA),
        ("acrylic", ACRYLIC),
        ("polycarbonate", POLYCARBONATE),
        ("quartz", QUARTZ),
        ("sapphire", SAPPHIRE),
        ("diamond", DIAMOND),
    ];

    /// n = a + b / l^2 + c / l^4 through the eight bands, least squares (Cauchy, 1836): to tell n between them.
    fn cauchy(clear: &Clear) -> impl Fn(f64) -> f64 {
        let mut sums = [[0.0f64; 4]; 3];
        for (n, nm) in clear.n.iter().zip(WAVELENGTHS) {
            let x = 1.0 / (nm as f64 / 1000.0).powi(2);
            let row = [1.0, x, x * x];
            for i in 0..3 {
                for j in 0..3 {
                    sums[i][j] += row[i] * row[j];
                }
                sums[i][3] += row[i] * *n as f64;
            }
        }
        for i in 0..3 {
            for j in 0..3 {
                if i != j {
                    let (pivot, times) = (sums[i], sums[j][i] / sums[i][i]);
                    for (cell, by) in sums[j].iter_mut().zip(pivot) {
                        *cell -= times * by;
                    }
                }
            }
        }
        let [a, b, c] = std::array::from_fn(|i| sums[i][3] / sums[i][i]);
        move |nm| {
            let x = 1.0 / (nm / 1000.0).powi(2);
            a + b * x + c * x * x
        }
    }

    #[test]
    fn bare_faces_are_fresnel() {
        // (a coat of nothing, or of layers no thicker than nothing, is no coat)
        for upright in [1.0, 0.8, 0.5, 0.2] {
            for nm in [417.5, 542.5, 660.0] {
                let glass = dielectric(upright, 1.52);
                for layers in [&[][..], &[(2.4, 0.0), (1.46, 0.0)][..]] {
                    let coat = coated(upright, layers, (1.52, 0.0), nm);
                    assert!((coat - glass).abs() < 1e-5, "{coat} against {glass} at {upright}");
                }
                let metal = conductor(upright, 3.12, 3.33);
                let coat = coated(upright, &[], (3.12, 3.33), nm);
                assert!((coat - metal).abs() < 1e-4, "{coat} against {metal} at {upright}");
            }
        }
    }

    #[test]
    fn quarter_and_half_waves() {
        // A layer a quarter of a wave thick (in it) gives back ((n0 ns - n1^2) / (n0 ns + n1^2))^2 straight on: the
        // textbook antireflection coat. One half a wave thick is as if it were not there.
        let (n1, ns, nm) = (1.38, 1.52, 550.0);
        let quarter = coated(1.0, &[(n1, nm / (4.0 * n1))], (ns, 0.0), nm);
        let want = ((ns - n1 * n1) / (ns + n1 * n1)).powi(2);
        assert!((quarter - want).abs() < 1e-6, "{quarter} against {want}");
        let half = coated(1.0, &[(TITANIA.n[4], nm / (2.0 * TITANIA.n[4]))], (ns, 0.0), nm);
        assert!((half - dielectric(1.0, ns)).abs() < 1e-6, "{half}");
        // Pairs of quarter waves of titania and silica give back nearly all of their wavelength: a dichroic mirror
        let pairs: Vec<Layer> = (0..4)
            .flat_map(|_| {
                [
                    (TITANIA.n[4], 542.5 / (4.0 * TITANIA.n[4])),
                    (SILICA.n[4], 542.5 / (4.0 * SILICA.n[4])),
                ]
            })
            .collect();
        let mirror = coated(1.0, &pairs, (WINDOW.n[4], 0.0), 542.5);
        assert!(mirror > 0.9 && mirror <= 1.0, "{mirror}");
        let away = coated(1.0, &pairs, (WINDOW.n[0], 0.0), 417.5);
        assert!(away < mirror * 0.5, "{away} at 417.5 nm against {mirror}");
    }

    #[test]
    fn bands_lie_on_a_smooth_curve() {
        // (a wrong digit in a table would stand out)
        for (name, clear) in CLEAR {
            let n = cauchy(&clear);
            for (band, nm) in clear.n.iter().zip(WAVELENGTHS) {
                let off = (n(nm as f64) - *band as f64).abs();
                assert!(off < 2e-4, "{name} at {nm} nm is {off} off its curve");
            }
        }
    }

    #[test]
    fn indices_are_those_measured() {
        // Each against its own source, worked out at the sodium and helium lines by tools/spectral/optics.py's formula,
        // then against figures in handbooks. Daimon's water is 3.5 parts in 10 000 above IAPWS's 1.33299 at 20 C, Peter's
        // diamond 2.5 below the usual 2.4175: as measured, and no eye can tell.
        for (name, clear, nm, source, handbook) in [
            ("water", WATER, 589.3, 1.333349, 1.33299),
            ("crown", CROWN, 587.6, 1.516798, 1.5168),
            ("diamond", DIAMOND, 589.3, 2.417259, 2.4175),
        ] {
            let n = cauchy(&clear)(nm);
            assert!((n - source).abs() < 5e-5, "{name}: {n} against its source's {source}");
            assert!((n - handbook).abs() < 5e-4, "{name}: {n} against the handbook's {handbook}");
        }
    }

    #[test]
    fn colours_part_as_measured() {
        // Abbe numbers: (n at 587.6 nm - 1) / (n at 486.1 - n at 656.3). N-BK7 from SCHOTT's sheet, fused silica from
        // Malitson, water at 20 C from IAPWS, sapphire's ordinary ray from Malitson.
        for (name, clear, published) in [
            ("crown", CROWN, 64.17),
            ("silica", SILICA, 67.82),
            ("water", WATER, 55.7),
            ("sapphire", SAPPHIRE, 72.2),
        ] {
            let n = cauchy(&clear);
            let abbe = (n(587.6) - 1.0) / (n(486.1) - n(656.3));
            assert!(
                (abbe / published - 1.0).abs() < 0.01,
                "{name}: Abbe number {abbe}, published {published}"
            );
        }
    }

    #[test]
    fn clear_things_give_back_what_fresnel_says() {
        let straight = |n: f32| dielectric(1.0, n);
        assert!((straight(WATER.n[5]) - 0.0204).abs() < 1e-4);
        // (Rubin's soda-lime glass is 1.5234 at 586.5 nm, so 0.0430; the 0.0426 often quoted is for 1.52)
        assert!((straight(WINDOW.n[5]) - 0.0430).abs() < 1e-4);
        for clear in CLEAR.map(|(_, clear)| clear) {
            for n in clear.n {
                assert!((straight(n) - ((n - 1.0) / (n + 1.0)).powi(2)).abs() < 1e-6);
                // At Brewster's angle light swinging across the face does not come back at all
                let brewster = n.atan().cos();
                let ([along, across], _) = faces(brewster, n);
                assert!(across < 1e-6 && along > 0.0);
                // Grazing, all comes back; and the same comes back from the far side
                assert!(dielectric(0.0, n) > 0.999);
                for step in 1..=10 {
                    let upright = step as f32 / 10.0;
                    let (_, on) = faces(upright, n);
                    assert!((dielectric(upright, n) - dielectric(on, 1.0 / n)).abs() < 1e-5);
                }
            }
        }
    }

    #[test]
    fn water_lets_half_of_daylight_as_deep_as_the_game_says() {
        let units = 40.0;
        let kept = |more: f32, deep: f32| {
            let takes = WATER.takes.map(|takes| takes / units + more);
            brightness(color(&takes.map(|takes| (-takes * deep).exp())))
        };
        for half in [10.0, 40.0, 100.0] {
            let more = dissolved(half, units);
            assert!(
                more > 0.0 && (kept(more, half) - 0.5).abs() < 1e-4,
                "{half}: {}",
                kept(more, half)
            );
        }
        // Not clearer than pure water, which lets less than half of it get 10 m deep
        assert!(kept(0.0, 400.0) < 0.5);
        assert_eq!(dissolved(400.0, units), 0.0);
        assert_eq!(dissolved(0.0, units), 0.0);
    }

    #[test]
    fn deep_water_gives_back_what_its_particles_send_back() {
        // Pure water only takes: nothing comes back. Nor where what is dissolved scatters nothing
        let units = 40.0;
        assert!(gives_back(0.0, [1.0; 3], units).iter().all(|back| *back == 0.0));
        assert!(
            gives_back(dissolved(80.0, units), [0.0; 3], units).iter().all(|back| *back == 0.0)
        );
        // What only scatters, with nothing taking light away, gives all of it back in the end
        for back in gives_back(0.01, [1.0; 3], f32::INFINITY) {
            assert!((back - 1.0).abs() < 1e-5, "{back}");
        }
        // Where far more is taken than goes back, about half of what goes back for what is taken; never more than that,
        // and the more is taken, the closer
        let more = dissolved(80.0, units);
        let deep = [0.05, 0.35, 0.45];
        let scatters = spectral::surface(deep);
        let found = gives_back(more, deep, units);
        for band in 0..8 {
            let back = WATER_BACKSCATTERS * more * scatters[band];
            let takes = WATER.takes[band] / units + more * (1.0 - scatters[band]);
            let half = back / (2.0 * takes);
            assert!(
                found[band] <= half && found[band] >= 0.97 * half,
                "{band}: {} {half}",
                found[band]
            );
        }
        // Water that fogs to the colour of a swimming pool's, half of daylight 2 m deep, gives back less than a hundredth,
        // as clear water does that is measured (Morel and Prieur 1977), and of red least
        let found = gives_back(more, deep, units);
        assert!(found.iter().all(|back| *back < 0.01), "{found:?}");
        assert!(found[7] < found[2] / 5.0, "{found:?}");
    }

    #[test]
    fn light_inside_water_is_held_beyond_48_6_degrees() {
        let degrees = critical(WATER.n[5]).to_degrees();
        assert!((degrees - 48.6).abs() < 0.05, "{degrees}");
        let just = |more: f32| (critical(WATER.n[5]) + more).cos();
        assert!(dielectric(just(1e-3), 1.0 / WATER.n[5]) == 1.0);
        assert!(dielectric(just(-1e-3), 1.0 / WATER.n[5]) < 1.0);
        // Red and blue part there by a few tenths of a degree
        let apart = (critical(WATER.n[7]) - critical(WATER.n[0])).to_degrees();
        assert!(apart > 0.2 && apart < 0.6, "{apart}");
    }

    #[test]
    fn light_bends_as_snell_says() {
        let normal = [0.0, 0.0, 1.0];
        for degrees in [0.0f32, 10.0, 30.0, 45.0, 60.0, 80.0, 89.0] {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let way = [sin, 0.0, -cos];
            let on = bend(way, normal, WATER.n[5]).unwrap();
            let length = on.iter().map(|x| x * x).sum::<f32>().sqrt();
            assert!((length - 1.0).abs() < 1e-5);
            assert!((on[0] * WATER.n[5] - sin).abs() < 1e-5 && on[2] < 0.0);
            // and back out the same way
            let back = bend(on, normal, 1.0 / WATER.n[5]).unwrap();
            assert!((back[0] - way[0]).abs() < 1e-4 && (back[2] - way[2]).abs() < 1e-4);
        }
        let held = (critical(WATER.n[5]) + 0.01).sin_cos();
        assert!(bend([held.0, 0.0, -held.1], normal, 1.0 / WATER.n[5]).is_none());
    }

    #[test]
    fn metals_give_back_what_was_measured() {
        // tools/spectral/metals.py worked out crate::metals::MEASURED from the same measurements. It goes between them by
        // what comes back, optics.py by n and k: those part by up to 0.006 where gold turns, measured 20 nm apart.
        use crate::metals::MEASURED;
        for (metal, measured) in [IRON, COPPER, GOLD, ALUMINIUM, BRASS, CHROME].iter().zip(MEASURED)
        {
            for (back, measured) in metal.back(1.0).iter().zip(measured) {
                assert!((back - measured).abs() < 0.01, "{back} against {measured}");
            }
        }
        for metal in [SILVER, GOLD, COPPER, ALUMINIUM, IRON, CHROME, TITANIUM, BRASS] {
            for band in 0..8 {
                let (n, k) = (metal.n[band], metal.k[band]);
                let straight = ((n - 1.0).powi(2) + k * k) / ((n + 1.0).powi(2) + k * k);
                assert!((conductor(1.0, n, k) - straight).abs() < 1e-5);
                assert!(conductor(0.0, n, k) > 0.999);
            }
        }
        // Gold whitens towards grazing
        let gold = |upright| {
            let back = GOLD.back(upright);
            back[0] / back[7]
        };
        assert!(gold(1.0) < 0.5 && gold(0.1) > 0.7, "{} {}", gold(1.0), gold(0.1));
    }

    #[test]
    fn hoffman_follows_metals() {
        for metal in [SILVER, GOLD, COPPER, ALUMINIUM, IRON, CHROME, TITANIUM, BRASS] {
            let (straight, drop) = (metal.back(1.0), metal.drop());
            for step in 0..=100 {
                let upright = step as f32 / 100.0;
                let exact = metal.back(upright);
                for band in 0..8 {
                    let near = hoffman(upright, straight[band], drop[band]);
                    assert!(
                        (near - exact[band]).abs() < 0.025,
                        "{metal:?} {band} at {upright}: {near}, {}",
                        exact[band]
                    );
                }
            }
        }
        for clear in CLEAR.map(|(_, clear)| clear) {
            for n in clear.n {
                assert!((index_of(dielectric(1.0, n)) - n).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn a_metal_without_k_is_a_clear_thing() {
        for n in [1.33f32, 1.5, 2.4, 0.75] {
            for step in 0..=20 {
                let upright = step as f32 / 20.0;
                assert!(
                    (conductor(upright, n, 0.0) - dielectric(upright, n)).abs() < 1e-5,
                    "{n} at {upright}"
                );
            }
        }
    }

    #[test]
    fn a_metal_looked_for_is_found_again() {
        for metal in [SILVER, GOLD, COPPER, ALUMINIUM, IRON, CHROME, TITANIUM, BRASS] {
            let (straight, edge) = metal.look();
            let again = Metal::looking(straight, edge);
            for band in 0..8 {
                assert!((again.n[band] - metal.n[band]).abs() < 2e-3 * metal.n[band].max(1.0));
                assert!((again.k[band] - metal.k[band]).abs() < 2e-3 * metal.k[band].max(1.0));
            }
        }
        for r in [0.05f32, 0.3, 0.6, 0.9] {
            for g in [0.0f32, 0.5, 1.0] {
                let found = Metal::looking([r; 8], [g; 8]);
                assert!((found.back(1.0)[0] - r).abs() < 1e-4, "{r} {g}");
            }
        }
    }

    #[test]
    fn panes_lose_nothing_but_what_they_take() {
        for clear in CLEAR.map(|(_, clear)| clear) {
            let still = Clear { takes: [0.0; 8], ..clear };
            for step in 0..=10 {
                let (back, through) = still.pane(step as f32 / 10.0, 0.004);
                for band in 0..8 {
                    assert!((back[band] + through[band] - 1.0).abs() < 1e-5);
                }
            }
        }
        // A 4 mm window lets through about nine tenths at 0, less towards grazing
        let (back, through) = WINDOW.pane(1.0, 0.004);
        assert!(
            (through[4] - 0.900).abs() < 0.005 && (back[4] - 0.083).abs() < 0.005,
            "{through:?} {back:?}"
        );
        assert!(WINDOW.pane(0.3, 0.004).1[4] < through[4]);
    }

    /// shaders/optics.slang keeps some of these numbers for the card: they must be the same.
    #[test]
    fn the_cards_numbers_are_these() {
        let file = include_str!("../../../shaders/optics.slang");
        let four = |name: &str| -> [f32; 4] {
            let at = file.find(&format!("{name} = float4(")).unwrap_or_else(|| panic!("{name}"));
            let rest = &file[at + name.len() + 10..];
            let numbers = &rest[..rest.find(')').unwrap()];
            let numbers: Vec<f32> =
                numbers.split(',').map(|one| one.trim().parse().unwrap()).collect();
            numbers.try_into().unwrap()
        };
        let eight = |name: &str| -> [f32; 8] {
            let [a, b, c, d] = four(&format!("{name}_LOW"));
            let [e, f, g, h] = four(&format!("{name}_HIGH"));
            [a, b, c, d, e, f, g, h]
        };
        assert_eq!(eight("WATER_N"), WATER.n);
        assert_eq!(eight("WATER_TAKES"), WATER.takes);
        assert_eq!(eight("WINDOW_TAKES"), WINDOW.takes);
        assert_eq!(eight("WINDOW_N"), WINDOW.n);
        assert_eq!(eight("TITANIA_N"), TITANIA.n);
        assert_eq!(eight("SILICA_N"), SILICA.n);
        assert_eq!(eight("TITANIUM_N"), TITANIUM.n);
        assert_eq!(eight("TITANIUM_K"), TITANIUM.k);
        assert_eq!(eight("WAVELENGTHS"), WAVELENGTHS);
        assert_eq!(four("FIT_HOFFMAN"), FIT_HOFFMAN);
        assert_eq!(four("FIT_BESIDES"), FIT_BESIDES);
        let one = |name: &str| -> f32 {
            let at = file.find(&format!("float {name} = ")).unwrap_or_else(|| panic!("{name}"));
            let rest = &file[at + name.len() + 9..];
            rest[..rest.find(';').unwrap()].trim().parse().unwrap()
        };
        assert_eq!(one("WATER_BACKSCATTERS"), WATER_BACKSCATTERS);
    }

    #[test]
    fn clear_things_as_the_card_has_them() {
        // Within 2 parts in 100 of Fresnel at every angle, for those measured (ice, which gives back least, 2.1)
        for clear in
            [WATER, ICE, WINDOW, CROWN, SILICA, ACRYLIC, POLYCARBONATE, QUARTZ, SAPPHIRE, DIAMOND]
        {
            let n = clear.n[4];
            let straight = ((n - 1.0) / (n + 1.0)).powi(2);
            for at in 0..=1000 {
                let upright = (at as f32 / 1000.0).max(1e-4);
                let (fit, exact) = (fitted(upright, straight), dielectric(upright, n));
                assert!((fit / exact - 1.0).abs() < 0.021, "{n} {upright}: {fit} {exact}");
            }
        }
        // Exact straight on and grazing; and never less than nothing or more than all, nor less of evenly bright
        // surroundings for more straight on
        let mut was = 0.0;
        for at in 0..=1000 {
            let straight = at as f32 / 1000.0;
            assert!((fitted(1.0, straight) - straight).abs() < 1e-6);
            assert!((fitted(0.0, straight) - (straight / LEAST).min(1.0)).abs() < 1e-6);
            let all: f32 = (0..200)
                .map(|i| {
                    let c = (i as f32 + 0.5) / 200.0;
                    let one = fitted(c, straight);
                    assert!((0.0..=1.0).contains(&one), "{straight} {c}: {one}");
                    2.0 * one * c / 200.0
                })
                .sum();
            assert!(all >= was - 1e-6, "{straight}: {all} after {was}");
            was = all;
        }
    }

    #[test]
    fn solids_take_what_their_colour_says_and_never_less_than_crown_glass() {
        // Clear glass is crown glass; glass that lets half through 10 cm, at 40 units a metre, takes that where crown
        // glass would take less
        let clear = solid_takes([1.0; 3], 4.0, 40.0);
        let grey = solid_takes([0.5; 3], 4.0, 40.0);
        let half = spectral::surface([0.5; 3]);
        for band in 0..8 {
            assert!((clear[band] - CROWN.takes[band] / 40.0).abs() < 1e-7, "{band}");
            let wanted = (-half[band].ln() / 4.0).max(CROWN.takes[band] / 40.0);
            assert!((grey[band] - wanted).abs() < 1e-6, "{band}");
        }
        assert!(grey[3] > clear[3], "half through 10 cm takes more of green than crown glass does");
        assert!(solid_takes([0.0; 3], 4.0, 40.0).iter().all(|takes| takes.is_finite()));
    }

    /// A clear solid that is not known to be any one: its colours part as window glass's, in proportion. For the
    /// glasses measured, that is within 4 parts in 10 000 at every wavelength of what each truly is, where its index at
    /// 542.5 nm is known. Plastics part more than glass that slows light as much (acrylic by up to 26 in 10 000, and
    /// polycarbonate by 160): must be made universal, by the recogniser's kind on the card.
    #[test]
    fn solids_part_their_colours_as_glass() {
        for clear in [WINDOW, CROWN, SILICA] {
            let found = dispersed(clear.n[4]);
            for band in 0..8 {
                let off = (found[band] - clear.n[band]).abs();
                assert!(off < 4e-4, "{band}: {found:?} {:?}", clear.n);
            }
        }
    }
}
