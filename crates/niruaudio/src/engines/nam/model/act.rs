//! Activation functions, as NeuralAmpModelerCore names and defines them.
use crate::engines::nam::json::Json;

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Tanh,
    Hardtanh,
    /// NAM's rational approximation of tanh (only when a file asks for it).
    Fasttanh,
    ReLU,
    LeakyReLU(f32),
    /// Per channel slopes (one slope: the same for every channel).
    PReLU(Vec<f32>),
    Sigmoid,
    SiLU,
    Hardswish,
    LeakyHardtanh {
        min: f32,
        max: f32,
        min_slope: f32,
        max_slope: f32,
    },
    Softsign,
}

impl Act {
    /// From a string ("Tanh") or an object ({"type": "LeakyReLU", ...}).
    pub fn from_json(j: &Json) -> Result<Act, String> {
        let (name, obj) = match j {
            Json::Str(s) => (s.as_str(), None),
            Json::Obj(_) => (
                j.get("type")
                    .and_then(Json::as_str)
                    .ok_or("activation without a type")?,
                Some(j),
            ),
            _ => return Err("bad activation".into()),
        };
        let num = |k: &str, d: f32| -> f32 {
            obj.and_then(|o| o.field(k))
                .and_then(Json::as_f64)
                .map(|v| v as f32)
                .unwrap_or(d)
        };
        Ok(match name {
            "Tanh" => Act::Tanh,
            "Hardtanh" => Act::Hardtanh,
            "Fasttanh" => Act::Fasttanh,
            "ReLU" => Act::ReLU,
            "LeakyReLU" => Act::LeakyReLU(num("negative_slope", 0.01)),
            "PReLU" => {
                let slopes = match obj.and_then(|o| o.field("negative_slopes")) {
                    Some(a) => a
                        .as_arr()
                        .ok_or("bad PReLU slopes")?
                        .iter()
                        .map(|v| v.as_f64().map(|x| x as f32).ok_or("bad PReLU slope"))
                        .collect::<Result<Vec<f32>, _>>()?,
                    None => vec![num("negative_slope", 0.01)],
                };
                if slopes.is_empty() {
                    return Err("PReLU without slopes".into());
                }
                Act::PReLU(slopes)
            }
            "Sigmoid" => Act::Sigmoid,
            "SiLU" => Act::SiLU,
            "Hardswish" => Act::Hardswish,
            "LeakyHardtanh" | "LeakyHardTanh" => Act::LeakyHardtanh {
                min: num("min_val", -1.0),
                max: num("max_val", 1.0),
                min_slope: num("min_slope", 0.01),
                max_slope: num("max_slope", 0.01),
            },
            "Softsign" => Act::Softsign,
            other => return Err(format!("unknown activation {other}")),
        })
    }

    /// Apply in place to one channel (`row`) of a block.
    #[inline(always)]
    pub fn apply(&self, x: &mut [f32], row: usize) {
        match self {
            Act::Tanh => x.iter_mut().for_each(|v| *v = tanh(*v)),
            Act::Hardtanh => x.iter_mut().for_each(|v| *v = v.clamp(-1.0, 1.0)),
            Act::Fasttanh => x.iter_mut().for_each(|v| *v = fast_tanh(*v)),
            Act::ReLU => x.iter_mut().for_each(|v| *v = v.max(0.0)),
            Act::LeakyReLU(s) => x.iter_mut().for_each(|v| *v = leaky(*v, *s)),
            Act::PReLU(s) => {
                let s = s[row % s.len()];
                x.iter_mut().for_each(|v| *v = leaky(*v, s));
            }
            Act::Sigmoid => x.iter_mut().for_each(|v| *v = sigmoid(*v)),
            Act::SiLU => x.iter_mut().for_each(|v| *v *= sigmoid(*v)),
            Act::Hardswish => x.iter_mut().for_each(|v| {
                *v = *v * (*v + 3.0).clamp(0.0, 6.0) * (1.0 / 6.0);
            }),
            Act::LeakyHardtanh {
                min,
                max,
                min_slope,
                max_slope,
            } => x.iter_mut().for_each(|v| {
                *v = if *v < *min {
                    (*v - min) * min_slope + min
                } else if *v > *max {
                    (*v - max) * max_slope + max
                } else {
                    *v
                }
            }),
            Act::Softsign => x.iter_mut().for_each(|v| *v /= 1.0 + v.abs()),
        }
    }

    /// One value (for the per-sample LSTM and the tests).
    pub fn one(&self, v: f32, row: usize) -> f32 {
        let mut a = [v];
        self.apply(&mut a, row);
        a[0]
    }
}

#[inline(always)]
fn leaky(v: f32, s: f32) -> f32 {
    if v > 0.0 {
        v
    } else {
        s * v
    }
}

/// tanh to about one part in 10^7, as a rational function that
/// vectorises (the coefficients of Eigen's float tanh).
#[inline(always)]
#[allow(clippy::excessive_precision)]
pub fn tanh(x: f32) -> f32 {
    let x = x.clamp(-9.0, 9.0);
    let x2 = x * x;
    let mut p = -2.760_768_5e-16f32;
    p = p * x2 + 2.000_187_9e-13;
    p = p * x2 - 8.604_671_5e-11;
    p = p * x2 + 5.122_297e-8;
    p = p * x2 + 1.485_722_4e-5;
    p = p * x2 + 6.372_619_3e-4;
    p = p * x2 + 4.893_524_6e-3;
    p *= x;
    let mut q = 1.198_258_4e-6f32;
    q = q * x2 + 1.185_347e-4;
    q = q * x2 + 2.268_434_6e-3;
    q = q * x2 + 4.893_525e-3;
    p / q
}

/// 1 / (1 + e^-x), through tanh (an identity, so as exact as tanh).
#[inline(always)]
pub fn sigmoid(x: f32) -> f32 {
    0.5 + 0.5 * tanh(0.5 * x)
}

/// NeuralAmpModelerCore's `fast_tanh`.
#[inline(always)]
pub fn fast_tanh(x: f32) -> f32 {
    let ax = x.abs();
    let x2 = x * x;
    (x * (2.455_507_5 + 2.455_507_5 * ax + (0.893_229_85 + 0.821_226_7 * ax) * x2))
        / (2.445_066_3 + (2.445_066_3 + x2) * (x + 0.814_642_7 * x * ax).abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tanh_and_sigmoid_are_accurate() {
        let mut worst = 0.0f64;
        let mut worst_s = 0.0f64;
        for i in -200_000..=200_000 {
            let x = i as f64 * 1e-4; // -20 .. 20
            worst = worst.max((tanh(x as f32) as f64 - x.tanh()).abs());
            let s = 1.0 / (1.0 + (-x).exp());
            worst_s = worst_s.max((sigmoid(x as f32) as f64 - s).abs());
        }
        assert!(worst < 6e-7, "tanh error {worst}");
        assert!(worst_s < 6e-7, "sigmoid error {worst_s}");
        assert_eq!(tanh(0.0), 0.0);
        assert!((tanh(1e-6) - 1e-6).abs() < 1e-12);
        // The approximation NAM calls Fasttanh is close, but not exact.
        assert!((fast_tanh(0.5) - 0.5f32.tanh()).abs() < 1e-3);
    }

    #[test]
    fn activations_parse_with_parameters() {
        let j = crate::engines::nam::json::parse(
            r#"[{"type": "LeakyReLU", "negative_slope": 0.2}, "Tanh",
                {"type": "PReLU", "negative_slopes": [0.1, 0.3]},
                {"type": "LeakyHardtanh", "min_val": 0.0, "max_val": 0.9}]"#,
        )
        .unwrap();
        let a: Vec<Act> = j
            .as_arr()
            .unwrap()
            .iter()
            .map(|v| Act::from_json(v).unwrap())
            .collect();
        assert_eq!(a[0].one(-1.0, 0), -0.2);
        assert_eq!(a[2].one(-1.0, 1), -0.3);
        assert_eq!(a[2].one(-1.0, 2), -0.1);
        assert!((a[3].one(2.0, 0) - (0.9 + 1.1 * 0.01)).abs() < 1e-6);
        assert!(Act::from_json(&Json::Str("Gelu".into())).is_err());
    }
}
