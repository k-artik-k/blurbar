use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BlurMode {
    Tint,
    Frost,
    Acrylic,
    Smoked,
    Ice,
    Warm,
}

impl BlurMode {
    pub const ALL: [BlurMode; 6] = [
        BlurMode::Tint,
        BlurMode::Frost,
        BlurMode::Acrylic,
        BlurMode::Smoked,
        BlurMode::Ice,
        BlurMode::Warm,
    ];

    pub fn id(self) -> &'static str {
        match self {
            BlurMode::Tint => "tint",
            BlurMode::Frost => "frost",
            BlurMode::Acrylic => "acrylic",
            BlurMode::Smoked => "smoked",
            BlurMode::Ice => "ice",
            BlurMode::Warm => "warm",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            BlurMode::Tint => "Tint",
            BlurMode::Frost => "Frost",
            BlurMode::Acrylic => "Acrylic",
            BlurMode::Smoked => "Smoked",
            BlurMode::Ice => "Ice",
            BlurMode::Warm => "Warm",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            BlurMode::Tint => "Dark shade",
            BlurMode::Frost => "Soft blur",
            BlurMode::Acrylic => "Glass + grain",
            BlurMode::Smoked => "Deep dark blur",
            BlurMode::Ice => "Light frost",
            BlurMode::Warm => "Amber night",
        }
    }

    pub fn from_index(idx: usize) -> Option<BlurMode> {
        Self::ALL.get(idx).copied()
    }
}

/// DWM accent policy backing each mode.
/// Empirically verified on Windows 11 Build 26300: `accent_flags = 0` preserves
/// clean alpha transparency, whereas `accent_flags = 2` triggers an opaque tint override.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackdropKind {
    None,
    BlurBehind,
    Acrylic { abgr_tint: u32 },
}

pub struct ModeVisualParams {
    pub backdrop: BackdropKind,
    pub blur_alpha: u8,
    pub tint_rgba: (u8, u8, u8, f32),
    pub grain_opacity: f32,
}

impl BlurMode {
    pub fn params(self, intensity: f32) -> ModeVisualParams {
        let t = intensity.clamp(0.0, 1.0);
        let blur_a = (t * 255.0).round() as u8;
        match self {
            BlurMode::Tint => ModeVisualParams {
                backdrop: BackdropKind::None,
                blur_alpha: 0,
                tint_rgba: (0, 0, 0, 0.10 + t * 0.90),
                grain_opacity: 0.0,
            },
            BlurMode::Frost => ModeVisualParams {
                backdrop: BackdropKind::BlurBehind,
                blur_alpha: blur_a,
                tint_rgba: (224, 234, 248, t * 0.24),
                grain_opacity: 0.0,
            },
            BlurMode::Acrylic => ModeVisualParams {
                backdrop: BackdropKind::Acrylic {
                    abgr_tint: 0x0116_1210,
                },
                blur_alpha: blur_a,
                tint_rgba: (16, 18, 24, t * 0.56),
                grain_opacity: t * 0.05,
            },
            BlurMode::Smoked => ModeVisualParams {
                backdrop: BackdropKind::BlurBehind,
                blur_alpha: blur_a,
                tint_rgba: (8, 9, 13, t * 0.86),
                grain_opacity: 0.0,
            },
            BlurMode::Ice => ModeVisualParams {
                backdrop: BackdropKind::BlurBehind,
                blur_alpha: blur_a,
                tint_rgba: (236, 242, 252, t * 0.72),
                grain_opacity: 0.0,
            },
            BlurMode::Warm => ModeVisualParams {
                backdrop: BackdropKind::BlurBehind,
                blur_alpha: blur_a,
                tint_rgba: (68, 34, 6, t * 0.68),
                grain_opacity: 0.0,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_params_clamp_intensity_safely() {
        for mode in BlurMode::ALL {
            let p_low = mode.params(-0.5);
            let p_zero = mode.params(0.0);
            assert_eq!(p_low.tint_rgba, p_zero.tint_rgba);
            assert_eq!(p_low.blur_alpha, p_zero.blur_alpha);
            assert_eq!(p_low.backdrop, p_zero.backdrop);

            let p_high = mode.params(1.8);
            let p_one = mode.params(1.0);
            assert_eq!(p_high.tint_rgba, p_one.tint_rgba);
            assert_eq!(p_high.blur_alpha, p_one.blur_alpha);
            assert!(p_one.tint_rgba.3 >= 0.0 && p_one.tint_rgba.3 <= 1.0);
        }
    }

    #[test]
    fn blur_modes_ramp_from_defrosted_to_frosted() {
        assert_eq!(BlurMode::Tint.params(0.4).backdrop, BackdropKind::None);
        for mode in [
            BlurMode::Frost,
            BlurMode::Acrylic,
            BlurMode::Smoked,
            BlurMode::Ice,
            BlurMode::Warm,
        ] {
            assert_ne!(mode.params(0.4).backdrop, BackdropKind::None);
            assert_eq!(mode.params(0.0).blur_alpha, 0);
            assert!(mode.params(0.5).blur_alpha > 100 && mode.params(0.5).blur_alpha < 155);
            assert_eq!(mode.params(1.0).blur_alpha, 255);
        }
    }
}
