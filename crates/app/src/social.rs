use std::time::{SystemTime, UNIX_EPOCH};

use crate::peers::Peer;

const LEAD: u64 = 900;
const REST: u64 = 12_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Activity {
    Sit,
    Flower,
    Dance,
}

impl Activity {
    pub(crate) const ALL: [Self; 3] = [Self::Sit, Self::Flower, Self::Dance];

    fn length(self) -> u64 {
cc        match self {
            Self::Sit => 5200,
            Self::Flower => 4200,
            Self::Dance => 4600,
        }
    }

    pub(crate) fn line(self, leading: bool, elapsed: u64) -> Option<&'static str> {
        match (self, leading, elapsed) {
            (Self::Sit, true, 0..=1199) => Some("sit with me?"),
            (Self::Sit, false, 1400..=2599) => Some("scoot over."),
            (Self::Flower, true, 0..=1299) => Some("for you."),
            (Self::Flower, false, 2350..=3749) => Some("keeping it."),
            (Self::Dance, true, 0..=1199) => Some("do this."),
            (Self::Dance, false, 1400..=2599) => Some("look at us."),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    pub partner: u32,
    pub start: u64,
    pub activity: Activity,
}

#[derive(Default)]
pub(crate) struct Social {
    pub plan: Option<Plan>,
    pub started: bool,
    retry_at: u64,
    nearby_since: Option<(u32, u64)>,
    next: usize,
}

pub(crate) fn clock() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as u64)
}

impl Social {
    pub(crate) fn update(&mut self, now: u64, id: u32, peer: Option<Peer>) {
        if let Some(plan) = self.plan {
            let reply = peer
                .filter(|peer| peer.id == plan.partner)
                .and_then(|peer| peer.plan);
            let agreed = reply
                == Some(Plan {
                    partner: id,
                    ..plan
                });
            if peer.is_none_or(|peer| peer.id != plan.partner)
                || reply.is_some() && !agreed
                || now >= plan.start && !agreed
                || now >= plan.start + plan.activity.length()
            {
                self.retry_at = now + if self.started { REST } else { 2500 };
                self.plan = None;
                self.started = false;
                self.nearby_since = None;
            } else if !self.started && now >= plan.start {
                self.started = true;
                if id < plan.partner {
                    self.next = (self.next + 1) % Activity::ALL.len();
                }
                log::debug!("together {:?}", plan.activity);
            }
            return;
        }

        let Some(peer) = peer else {
            self.nearby_since = None;
            return;
        };
        let (nearby, since) = self.nearby_since.get_or_insert((peer.id, now));
        if *nearby != peer.id {
            (*nearby, *since) = (peer.id, now);
        }
        if now < self.retry_at {
            return;
        }

        if id < peer.id && peer.plan.is_none() && now.saturating_sub(*since) >= 450 {
            self.plan = Some(Plan {
                partner: peer.id,
                start: now + LEAD,
                activity: Activity::ALL[self.next],
            });
        } else if id > peer.id {
            self.plan = peer
                .plan
                .filter(|offer| {
                    offer.partner == id && offer.start > now && offer.start - now <= LEAD
                })
                .map(|offer| Plan {
                    partner: peer.id,
                    ..offer
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec2;

    #[test]
    fn a_pair_waits_for_agreement_then_takes_a_break_and_changes_activity() {
        let mut left = Social::default();
        let mut right = Social::default();
        let peer = |id, plan| {
            Some(Peer {
                id,
                plan,
                pos: Vec2::ZERO,
                reach: Vec2::ONE,
                perch: Some(1),
            })
        };
        left.update(0, 1, peer(2, None));
        left.update(450, 1, peer(2, None));
        let first = left.plan.expect("invitation");
        assert_eq!(first.activity, Activity::Sit);
        left.update(first.start, 1, peer(2, None));
        assert!(left.plan.is_none());

        left.update(4000, 1, peer(2, None));
        left.update(4450, 1, peer(2, None));
        let first = left.plan.expect("second invitation");
        right.update(4550, 2, peer(1, left.plan));
        left.update(first.start, 1, peer(2, right.plan));
        right.update(first.start, 2, peer(1, left.plan));
        assert!(left.started && right.started);

        let finished = first.start + first.activity.length();
        left.update(finished, 1, peer(2, right.plan));
        right.update(finished, 2, peer(1, left.plan));
        left.update(finished + 4000, 1, peer(2, None));
        assert!(left.plan.is_none());
        left.update(finished + REST, 1, peer(2, None));
        assert_eq!(
            left.plan.expect("next invitation").activity,
            Activity::Flower
        );
        left.update(finished + REST + 10, 1, None);
        assert!(left.plan.is_none());
    }
}
ccc