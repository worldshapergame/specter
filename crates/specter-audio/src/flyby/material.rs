use super::Substance;
#[derive(Clone, Copy)]
pub(super) struct Material {
    pub young: f32,
    pub density: f32,
    pub loss: f32,
}
impl Substance {
    pub(super) fn properties(self) -> Material {
        // Effective bulk constants, not measurements of individual game assets.
        // Modal loss is a dimensionless engineering estimate including support.
        use Substance::*;
        let (gpa, density, loss) = match self {
            Steel => (200., 7850., 0.0025),
            Aluminium => (69., 2700., 0.006),
            Glass => (70., 2500., 0.003),
            Wood => (11., 610., 0.026),
            Concrete => (28., 2250., 0.020),
            Plastic => (2.5, 1050., 0.075),
            Rubber => (0.018, 1100., 0.12),
            Leather => (0.3, 860., 0.070),
            Fabric => (0.1, 350., 0.22),
            Fibre => (0.8, 720., 0.15),
            Flesh => (0.001, 1000., 0.35),
            Unknown => (16., 1800., 0.035),
        };
        Material { young: gpa * 1e9, density, loss }
    }
    /// Effective coupling to the moving air. These are engineering weights,
    /// not material-specific samples. Keep Strouhal frequency independent
    /// of density. Loss suppresses narrow lines and the fine edge texture.
    pub(super) fn couple(self, p: &mut super::shape::Spectrum) {
        let bulk = self.properties();
        let impedance = (bulk.young * bulk.density).sqrt();
        let rigid = impedance / (impedance + 1.25e6);
        let coherent = 1. / (1. + bulk.loss * 13.);
        let pressure = 0.43 + 0.57 * rigid;
        p.area *= pressure * pressure;
        p.rumble *= 0.80 + 0.20 * rigid;
        p.edge *= rigid * coherent.sqrt();
        p.low *= 0.72 + 0.28 * coherent;
        p.high *= 0.3 + 0.7 * coherent;
        p.level = super::mul(p.level, coherent * rigid.sqrt());
    }
    pub(super) fn flexible(self) -> bool {
        matches!(self, Self::Fabric | Self::Fibre | Self::Leather | Self::Flesh | Self::Rubber)
    }
}
