use std::time::{Duration, Instant};

use glam::Vec2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cue {
    Greet,
    Pat,
    Trick,
    Whee,
    Groom,
    Lookout,
    JumpYes,
    JumpNo,
    Held,
    Toss,
    Shake,
    LostPerch,
    Fall,
    Land,
}

impl Cue {
    pub(crate) fn text(self, turn: usize) -> &'static str {
        let lines: &[&str] = match self {
            Self::Greet => &[
                "What are\nyou doing?",
                "Hooman,\nyou busy?",
                "Hey, what\nis that?",
            ],
            Self::Pat => &["Boing."],
            Self::Trick => &["Watch me.", "Bet I can."],
            Self::Whee | Self::Toss => &["Whee."],
            Self::Groom => &["mlem.", "one sec."],
            Self::Lookout => &["should i\njump?"],
            Self::JumpYes => &["yeah."],
            Self::JumpNo => &["nah."],
            Self::Held => &["Up we go.", "Long pet."],
            Self::Shake => &["WOOAOAOAO\nAOAOAOA"],
            Self::LostPerch | Self::Fall => &["waaaaaaaaa"],
            Self::Land => &["oof.", "im good.", "ow."],
        };
        lines[turn % lines.len()]
    }

    pub(crate) fn seconds(self) -> f32 {
        match self {
            Self::Lookout => 2.1,
            Self::Greet | Self::Shake | Self::LostPerch => 1.8,
            Self::Fall => 0.85,
            _ => 1.2,
        }
    }

    pub(crate) fn variants(self) -> &'static [&'static str] {
        match self {
            Self::Pat | Self::Trick | Self::Whee | Self::Toss | Self::Land => &["happy"],
            Self::Shake | Self::LostPerch | Self::Fall => &["surprised", "open"],
            Self::Greet
            | Self::Held
            | Self::Groom
            | Self::Lookout
            | Self::JumpYes
            | Self::JumpNo => &[],
        }
    }
}

#[derive(Default)]
pub(crate) struct Shake {
    sample: Option<(u64, Vec2, Instant)>,
    delta: Vec2,
    reversed: Option<Instant>,
}

impl Shake {
    pub(crate) fn observe(
        &mut self,
        id: u64,
        position: Vec2,
        baseline: Option<Vec2>,
        now: Instant,
    ) -> bool {
        let (previous, time) = match self.sample {
            Some((window, position, time)) if window == id => (position, time),
            _ => {
                let previous = baseline.unwrap_or(position);
                *self = Self {
                    sample: Some((id, previous, now)),
                    ..Self::default()
                };
                (previous, now)
            }
        };
        let delta = position - previous;
        if delta.length_squared() < 36.0 {
            return false;
        }
        self.sample = Some((id, position, now));
        let direction = std::mem::replace(&mut self.delta, delta.normalize());
        let window = Duration::from_millis(420);
        if now - time > window {
            self.reversed = None;
            return false;
        }
        if direction.dot(self.delta) < -0.5 {
            if self
                .reversed
                .take()
                .is_some_and(|last| now - last <= window)
            {
                return true;
            }
            self.reversed = Some(now);
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_quick_back_and_forth_only() {
        let now = Instant::now();
        for (step, values, expected) in [
            (80, [0.0, 18.0, 0.0, 18.0], true),
            (80, [0.0, 18.0, 36.0, 54.0], false),
            (80, [0.0, 2.0, 0.0, 2.0], false),
            (500, [0.0, 18.0, 0.0, 18.0], false),
        ] {
            let mut shake = Shake::default();
            let triggered = values.into_iter().enumerate().any(|(index, x)| {
                shake.observe(
                    1,
                    Vec2::new(x, 0.0),
                    None,
                    now + Duration::from_millis(step * index as u64),
                )
            });
            assert_eq!(triggered, expected);
        }
    }
}
