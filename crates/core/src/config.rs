use std::path::PathBuf;

use anyhow::{ensure, Result};
use serde::Deserialize;

use crate::pet::Tuning;

#[derive(Deserialize)]
#[serde(default)]
pub struct Config {
    pub pet_path: PathBuf,
    pub scale: f32,
    pub fps_limit: u32,
    pub floor: bool,
    pub experimental_humanoid: bool,
    pub ignore_window_classes: Vec<String>,
    pub tuning: Tuning,
    pub behaviour: Behaviour,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            pet_path: PathBuf::from("pets/ember"),
            scale: 1.0,
            fps_limit: 60,
            floor: true,
            experimental_humanoid: false,
            ignore_window_classes: Vec::new(),
            tuning: Tuning::default(),
            behaviour: Behaviour::default(),
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(default)]
pub struct Behaviour {
    pub idle_seconds: [f32; 2],
    pub sit_seconds: [f32; 2],
    pub walk_seconds: f32,
    pub run_seconds: f32,
    pub sleep_after_idle: f32,
    pub nap_seconds: f32,
    pub curious_radius: f32,
    pub curious_seconds: f32,
    pub startle_radius: f32,
    pub startle_speed: f32,
    pub startle_height: f32,
    pub startled_seconds: f32,
    pub startle_cooldown: f32,
    pub hard_landing_speed: f32,
    pub landing_seconds: f32,
    pub hop_range: f32,
    pub hop_height: f32,
    pub weights: Weights,
}

impl Default for Behaviour {
    fn default() -> Self {
        Self {
            idle_seconds: [1.5, 4.0],
            sit_seconds: [3.0, 6.0],
            walk_seconds: 2.4,
            run_seconds: 1.4,
            sleep_after_idle: 12.0,
            nap_seconds: 9.0,
            curious_radius: 95.0,
            curious_seconds: 2.0,
            startle_radius: 36.0,
            startle_speed: 800.0,
            startle_height: 22.0,
            startled_seconds: 0.45,
            startle_cooldown: 2.0,
            hard_landing_speed: 300.0,
            landing_seconds: 0.2,
            hop_range: 130.0,
            hop_height: 62.0,
            weights: Weights::default(),
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(default)]
pub struct Weights {
    pub walk: f32,
    pub run: f32,
    pub sit: f32,
    pub play: f32,
    pub groom: f32,
    pub turn: f32,
    pub drop: f32,
    pub hop: f32,
}

impl Default for Weights {
    fn default() -> Self {
        Self {
            walk: 5.0,
            run: 1.0,
            sit: 2.0,
            play: 3.0,
            groom: 2.0,
            turn: 4.0,
            drop: 2.0,
            hop: 3.0,
        }
    }
}

impl Config {
    pub fn from_toml(input: &str) -> Result<Self> {
        let config: Self = toml::from_str(input)?;
        ensure!(
            config.scale.is_finite() && config.scale > 0.0,
            "scale must be positive and finite"
        );
        ensure!(config.fps_limit > 0, "fps_limit must be positive");
        let tuning = config.tuning;
        ensure!(
            [
                tuning.gravity,
                tuning.walk_speed,
                tuning.run_speed,
                tuning.max_fall_speed
            ]
            .into_iter()
            .all(|value| value.is_finite() && value > 0.0),
            "gravity, speeds and max_fall_speed must be positive and finite"
        );
        ensure!(
            (0.0..=1.0).contains(&tuning.wall_bounce),
            "wall_bounce must be between 0 and 1"
        );

        let behaviour = config.behaviour;
        let [idle_min, idle_max] = behaviour.idle_seconds;
        let [sit_min, sit_max] = behaviour.sit_seconds;
        ensure!(
            idle_min <= idle_max && sit_min <= sit_max,
            "idle_seconds and sit_seconds must be ordered"
        );
        let weights = behaviour.weights;
        ensure!(
            [
                tuning.edge_margin,
                tuning.snap_up,
                tuning.snap_down,
                idle_min,
                idle_max,
                sit_min,
                sit_max,
                behaviour.walk_seconds,
                behaviour.run_seconds,
                behaviour.sleep_after_idle,
                behaviour.nap_seconds,
                behaviour.curious_radius,
                behaviour.curious_seconds,
                behaviour.startle_radius,
                behaviour.startle_speed,
                behaviour.startle_height,
                behaviour.startled_seconds,
                behaviour.startle_cooldown,
                behaviour.hard_landing_speed,
                behaviour.landing_seconds,
                behaviour.hop_range,
                behaviour.hop_height,
                weights.walk,
                weights.run,
                weights.sit,
                weights.play,
                weights.groom,
                weights.turn,
                weights.drop,
                weights.hop,
            ]
            .into_iter()
            .all(|value| value.is_finite() && value >= 0.0),
            "margins, timings, behaviour limits and weights must be nonnegative and finite"
        );
        Ok(config)
    }
}
