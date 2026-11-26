//! Causal inter-organism control buses. Measurements use the previous
//! 32 sounding samples; synthesis never reads another voice's future output.
use serde::{Deserialize, Serialize};
use crate::ecology::OrganismState;

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Feature { Brightness, Transient, Resource }
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeatureRoute {
    pub from:usize, pub to:usize, pub feature:Feature, pub depth:f32, pub response_ms:f32,
}

#[derive(Default,Clone,Copy)]
struct Window { last:f32, level:f32, difference:f32, previous_level:f32 }

struct Link { route:FeatureRoute, alpha:f32, smooth:f32 }
pub(crate) struct FeatureBus { links:Vec<Link>, windows:[Window;4], frames:u8, pub offsets:[f32;4] }

impl FeatureBus {
    pub fn prepare(routes:&[FeatureRoute], population:usize, rate:u32)->Option<Self>{
        if routes.len()>16 {return None;}
        let mut links=Vec::with_capacity(routes.len());
        for &r in routes {
            if r.from>=population || r.to>=population || !(-1.0..=1.0).contains(&r.depth)
                || !(1.0..=2000.0).contains(&r.response_ms) {return None;}
            links.push(Link {route:r, alpha: -(-32000.0/(rate as f32*r.response_ms)).exp_m1(), smooth:0.0});
        }
        Some(Self {links, windows:[Window::default();4],frames:0,offsets:[0.0;4]})
    }
    pub fn reset(&mut self) {
        self.windows.fill(Window::default()); self.frames=0; self.offsets.fill(0.0);
        for link in &mut self.links {link.smooth=0.;}
    }
    pub fn observe(&mut self, signals:[f32;4], states:&[OrganismState]){
        if self.links.is_empty(){return;}
        for (w,s) in self.windows.iter_mut().zip(signals) {
            w.level += s.abs(); w.difference+=(s-w.last).abs(); w.last=s;
        }
        self.frames+=1;
        if self.frames!=32 {return;}
        self.frames=0; self.offsets.fill(0.0);
        for link in &mut self.links {
            let r=link.route;
            let w=&self.windows[r.from];
            let feature=match r.feature {
                // Normalized first-difference activity, not a frequency estimate.
                Feature::Brightness => if w.level>1e-5 {(w.difference/w.level).min(1.0)}else{0.},
                Feature::Transient => ((w.level-w.previous_level)/(0.001+w.level.max(w.previous_level))).max(0.),
                Feature::Resource => 2.*states[r.from].energy-1.,
            };
            link.smooth+=link.alpha*(r.depth*feature-link.smooth);
            self.offsets[r.to]+=link.smooth;
        }
        for x in &mut self.offsets {*x=x.clamp(-1.,1.);}
        for w in &mut self.windows {w.previous_level=w.level; w.level=0.; w.difference=0.;}
    }
}
