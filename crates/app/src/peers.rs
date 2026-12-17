use std::{
    env, fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use glam::Vec2;

use crate::social::{Activity, Plan};

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Peer {
    pub id: u32,
    pub pos: Vec2,
    pub reach: Vec2,
    pub perch: Option<u64>,
    pub plan: Option<Plan>,
}

pub(crate) struct Peers {
    path: PathBuf,
    next: Instant,
    published: Option<(Peer, Instant)>,
}

impl Peers {
    pub(crate) fn new() -> Option<Self> {
        let runtime = env::var_os("XDG_RUNTIME_DIR")?;
        let display = env::var_os("WAYLAND_DISPLAY").unwrap_or_else(|| "wayland-0".into());
        let dir = PathBuf::from(runtime)
            .join("tokotoko")
            .join(Path::new(&display).file_name()?);
        fs::create_dir_all(&dir).ok()?;
        Some(Self {
            path: dir.join(format!("{}.pet", std::process::id())),
            next: Instant::now(),
            published: None,
        })
    }

    pub(crate) fn sample(
        &mut self,
        now: Instant,
        pet: Peer,
        visible: bool,
    ) -> Option<Option<Peer>> {
        if now < self.next {
            return None;
        }
        self.next = now + Duration::from_millis(240);
        if visible
            && self
                .published
                .is_none_or(|(last, time)| last != pet || now - time >= Duration::from_secs(1))
        {
            let mut data = format!(
                "{} {} {} {} {}",
                pet.pos.x,
                pet.pos.y,
                pet.reach.x,
                pet.reach.y,
                pet.perch
                    .map_or_else(|| "-".into(), |perch| perch.to_string())
            );
            if let Some(plan) = pet.plan {
                data += &format!(
                    " {} {} {}",
                    plan.partner, plan.start, plan.activity as usize
                );
            }
            let temp = self.path.with_extension("tmp");
            if fs::write(&temp, data)
                .and_then(|()| fs::rename(&temp, &self.path))
                .is_ok()
            {
                self.published = Some((pet, now));
            }
        } else if !visible && self.published.take().is_some() {
            let _ = fs::remove_file(&self.path);
        }
        let nearest = self.path.parent().and_then(|dir| {
            fs::read_dir(dir)
                .ok()?
                .filter_map(Result::ok)
                .filter_map(|entry| {
                    let path = entry.path();
                    if path == self.path || !path.extension().is_some_and(|ext| ext == "pet") {
                        return None;
                    }
                    let meta = entry.metadata().ok()?;
                    if !meta.is_file()
                        || meta.len() > 128
                        || meta.modified().ok()?.elapsed().ok()? > Duration::from_secs(3)
                    {
                        return None;
                    }
                    let id = path.file_stem()?.to_str()?.parse().ok()?;
                    let data = fs::read_to_string(path).ok()?;
                    let mut fields = data.split_whitespace();
                    let pos = Vec2::new(fields.next()?.parse().ok()?, fields.next()?.parse().ok()?);
                    let reach =
                        Vec2::new(fields.next()?.parse().ok()?, fields.next()?.parse().ok()?);
                    let perch = fields.next()?.parse().ok();
                    let plan = match fields.next() {
                        Some(partner) => Some(Plan {
                            partner: partner.parse().ok()?,
                            start: fields.next()?.parse().ok()?,
                            activity: *Activity::ALL.get(fields.next()?.parse::<usize>().ok()?)?,
                        }),
                        None => None,
                    };
                    (pos.is_finite()
                        && reach.is_finite()
                        && pet.perch.is_none_or(|ours| perch == Some(ours)))
                    .then_some(Peer {
                        id,
                        pos,
                        reach,
                        perch,
                        plan,
                    })
                })
                .min_by(|a, b| {
                    let priority = |peer: &Peer| match pet.plan {
                        Some(plan) => peer.id == plan.partner,
                        None => peer.plan.is_some_and(|plan| plan.partner == pet.id),
                    };
                    priority(b)
                        .cmp(&priority(a))
                        .then_with(|| {
                            pet.pos
                                .distance_squared(a.pos)
                                .total_cmp(&pet.pos.distance_squared(b.pos))
                        })
                        .then_with(|| a.id.cmp(&b.id))
                })
        });
        Some(nearest)
    }
}

impl Drop for Peers {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_file(self.path.with_extension("tmp"));
    }
}
cccc